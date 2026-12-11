// 职责：验证版权标识扩展并定义独立的同步排序。
// 输入：资产便携扩展中的 JSON 对象及记录时钟。
// 输出：经验证的标识值或清除标记，以及可供旧端转发的原始对象。
use serde_json::{Map, Value};

use crate::{
    db::sync_meta::{Kind, COPYRIGHT_STATUS_CLOCK_MAX},
    models::CopyrightStatus,
};

use super::{portable, valid_id};

pub(super) const KEY: &str = "x-clipex-copyright-status";
const MAX_BADGE_BYTES: usize = 4096;

pub(super) struct Badge {
    pub status: Option<CopyrightStatus>,
    pub updated_at: i64,
    device_id: String,
    pub raw: Value,
}

pub(super) fn take(kind: Kind, extra: &mut Map<String, Value>) -> Option<Badge> {
    // Keep this independent marker out of the core LWW hash and conflict archive.
    (kind == Kind::Asset)
        .then(|| extra.remove(KEY).and_then(Badge::decode))
        .flatten()
}

impl Badge {
    fn decode(raw: Value) -> Option<Self> {
        let status = match raw.get("status")? {
            Value::Null => None,
            Value::String(token) => Some(CopyrightStatus::from_token(token)?),
            _ => return None,
        };
        let updated_at = raw.get("updated_at")?.as_i64()?;
        if !(0..=COPYRIGHT_STATUS_CLOCK_MAX).contains(&updated_at) {
            return None;
        }
        let device_id = raw.get("device_id")?.as_str()?;
        if !portable::value_is_safe(&raw, 1) || raw.to_string().len() > MAX_BADGE_BYTES {
            return None;
        }
        valid_id(device_id).ok()?;
        Some(Self {
            status,
            updated_at,
            device_id: device_id.to_owned(),
            raw,
        })
    }

    fn key(&self) -> (i64, &str, Option<&str>) {
        (
            self.updated_at,
            &self.device_id,
            self.status.map(CopyrightStatus::as_str),
        )
    }

    pub(super) fn wins(&self, local: Option<&Self>) -> bool {
        let Some(local) = local else {
            return true;
        };
        // A forked same-device version still has a deterministic winner, including
        // for an opaque field written by a future client.
        self.key()
            .cmp(&local.key())
            .then_with(|| {
                if self.raw == local.raw {
                    std::cmp::Ordering::Equal
                } else {
                    self.raw.to_string().cmp(&local.raw.to_string())
                }
            })
            .is_gt()
    }
}
