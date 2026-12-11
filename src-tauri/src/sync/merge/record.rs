// 职责：验证便携记录及计算其 RFC 8785 排序摘要。
// 输入：v1 JSON 记录、SQLite 便携列或本机逻辑时间。
// 输出：规范化的记录数据和稳定的 SHA-256 比较键。
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::db::sync_meta::{Color, Data, Kind, SyncRow, NOTE_LWW_CLOCK_KEY};

use super::{copyright_badge, portable, valid_id, MergeError};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct WireRecord {
    kind: String,
    asset_id: String,
    updated_at: Option<i64>,
    device_id: String,
    data: Option<Value>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct AssetData {
    size_bytes: String,
    fingerprint: String,
    rating: Option<u8>,
    extra_json: Map<String, Value>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct NoteData {
    body: Option<String>,
    extra_json: Map<String, Value>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct LabelsData {
    tags: Option<Vec<String>>,
    colors: Option<Vec<ColorData>>,
    extra_json: Map<String, Value>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct ColorData {
    slot: Option<u8>,
    l: Option<f64>,
    a: Option<f64>,
    b: Option<f64>,
}

#[derive(Serialize)]
struct OutputRecord<'a, T> {
    kind: &'static str,
    asset_id: &'a str,
    updated_at: i64,
    device_id: &'a str,
    data: T,
}

pub(super) struct Record {
    pub row: SyncRow,
    pub hash: String,
    pub data: Value,
    pub note_revision: Option<i64>,
    pub badge: Option<copyright_badge::Badge>,
}

impl Record {
    pub(super) fn decode(wire: WireRecord) -> Result<Self, MergeError> {
        let data = required(wire.data)?;
        if !data.is_object() {
            return Err(MergeError::Invalid("record data must be an object"));
        }
        let (data, extra) = match wire.kind.as_str() {
            "asset" => {
                let input: AssetData = serde_json::from_value(data)?;
                let size_bytes = input
                    .size_bytes
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n >= 0 && n.to_string() == input.size_bytes)
                    .ok_or(MergeError::Invalid("invalid decimal size_bytes"))?;
                (
                    Data::Asset {
                        size_bytes,
                        fingerprint: input.fingerprint,
                        rating: required(input.rating)?,
                    },
                    input.extra_json,
                )
            }
            "note" => {
                let input: NoteData = serde_json::from_value(data)?;
                (Data::Note(required(input.body)?), input.extra_json)
            }
            "labels" => {
                let input: LabelsData = serde_json::from_value(data)?;
                let mut tags = required(input.tags)?;
                if tags.len() > 1024 {
                    return Err(MergeError::Invalid("too many tags"));
                }
                for tag in &mut tags {
                    *tag = normalize_tag(tag)?;
                }
                tags.sort_unstable();
                tags.dedup();
                let mut colors = required(input.colors)?
                    .into_iter()
                    .map(|c| {
                        Ok(Color {
                            slot: required(c.slot)?,
                            l: required(c.l)?,
                            a: required(c.a)?,
                            b: required(c.b)?,
                        })
                    })
                    .collect::<Result<Vec<_>, MergeError>>()?;
                colors.sort_unstable_by_key(|c| c.slot);
                (Data::Labels(tags, colors), input.extra_json)
            }
            _ => return Err(MergeError::Invalid("unknown record kind")),
        };
        let row = SyncRow {
            asset_id: wire.asset_id,
            updated_at: required(wire.updated_at)?,
            device_id: wire.device_id,
            extra_json: String::new(),
            data,
        };
        let mut record = Self::new(row, extra)?;
        record.row.extra_json = serde_json::to_string(&record.data["extra_json"])?;
        Ok(record)
    }

    pub(super) fn from_local(mut row: SyncRow) -> Result<Self, MergeError> {
        let extra = portable::parse(&row.extra_json)?;
        let note_revision = (row.data.kind() == Kind::Note).then_some(row.updated_at);
        if let (Some(revision), Some(clock)) = (note_revision, extra.get(NOTE_LWW_CLOCK_KEY)) {
            row.updated_at = clock
                .as_i64()
                .filter(|value| *value <= revision)
                .ok_or(MergeError::Invalid("invalid stored note sync clock"))?;
        }
        let mut record = Self::new(row, portable::from_local(extra))?;
        record.note_revision = note_revision;
        Ok(record)
    }

    fn new(row: SyncRow, mut extra_json: Map<String, Value>) -> Result<Self, MergeError> {
        valid_id(&row.asset_id)?;
        valid_id(&row.device_id)?;
        if !(0..=portable::MAX_SAFE_INT).contains(&row.updated_at) {
            return Err(MergeError::Invalid("invalid record timestamp"));
        }
        let badge = copyright_badge::take(row.data.kind(), &mut extra_json);
        portable::validate(&extra_json)?;
        let data = match &row.data {
            Data::Asset {
                size_bytes,
                fingerprint,
                rating,
            } => {
                if *size_bytes < 0 || *rating > 5 || !valid_fingerprint(fingerprint) {
                    return Err(MergeError::Invalid("invalid size, rating or fingerprint"));
                }
                serde_json::to_value(AssetData {
                    size_bytes: size_bytes.to_string(),
                    fingerprint: fingerprint.clone(),
                    rating: Some(*rating),
                    extra_json,
                })?
            }
            Data::Note(body) => {
                if body.len() > 256 * 1024 || body.contains('\0') {
                    return Err(MergeError::Invalid("invalid note text"));
                }
                serde_json::to_value(NoteData {
                    body: Some(body.clone()),
                    extra_json,
                })?
            }
            Data::Labels(tags, colors) => {
                validate_labels(tags, colors)?;
                let colors = colors
                    .iter()
                    .map(|c| ColorData {
                        slot: Some(c.slot),
                        l: Some(c.l),
                        a: Some(c.a),
                        b: Some(c.b),
                    })
                    .collect();
                serde_json::to_value(LabelsData {
                    tags: Some(tags.clone()),
                    colors: Some(colors),
                    extra_json,
                })?
            }
        };
        let hash = format!(
            "{:x}",
            Sha256::digest(serde_json_canonicalizer::to_vec(&data)?)
        );
        Ok(Self {
            row,
            hash,
            data,
            note_revision: None,
            badge,
        })
    }

    pub(super) fn kind(&self) -> Kind {
        self.row.data.kind()
    }

    pub(super) fn key(&self) -> (i64, &str, &str) {
        (self.row.updated_at, &self.row.device_id, &self.hash)
    }

    pub(super) fn value<'a>(&'a self, data: &'a Value) -> impl Serialize + 'a {
        OutputRecord {
            kind: self.kind().name(),
            asset_id: &self.row.asset_id,
            updated_at: self.row.updated_at,
            device_id: &self.row.device_id,
            data,
        }
    }
}

fn required<T>(value: Option<T>) -> Result<T, MergeError> {
    value.ok_or(MergeError::Invalid("missing required record field"))
}

fn valid_fingerprint(value: &str) -> bool {
    value.strip_prefix("fp1:").is_some_and(valid_hash)
}

pub(super) fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn normalize_tag(tag: &str) -> Result<String, MergeError> {
    if tag.len() > 1024 || tag.chars().any(char::is_control) {
        return Err(MergeError::Invalid("invalid tag"));
    }
    let tag: String = tag
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
        .nfc()
        .collect();
    if tag.is_empty() || tag.len() > 1024 {
        return Err(MergeError::Invalid("invalid normalized tag"));
    }
    Ok(tag)
}

fn validate_labels(tags: &[String], colors: &[Color]) -> Result<(), MergeError> {
    if tags.len() > 1024 || tags.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(MergeError::Invalid("invalid label tag set"));
    }
    for tag in tags {
        if normalize_tag(tag)? != *tag {
            return Err(MergeError::Invalid("non-canonical local tag"));
        }
    }
    // The local extractor stops once there are no distinct clusters left.
    if colors.len() > 5 {
        return Err(MergeError::Invalid("expected at most five colors"));
    }
    for (slot, c) in colors.iter().enumerate() {
        if usize::from(c.slot) != slot
            || !(0.0..=100.0).contains(&c.l)
            || !(-128.0..=127.0).contains(&c.a)
            || !(-128.0..=127.0).contains(&c.b)
        {
            return Err(MergeError::Invalid("invalid color range or slot"));
        }
    }
    Ok(())
}
