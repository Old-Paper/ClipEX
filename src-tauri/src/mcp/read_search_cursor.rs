// 职责：通过排名和 UUID 生成、校验 MCP 搜索分页游标。
// 输入：已反序列化的查询筛选条件及末条结果的排序键。
// 输出：与筛选条件关联的 URL 安全游标及下一页的排序边界。
use std::cmp::Reverse;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{invalid_args, SearchArgs};
use crate::{ai::search_local::Rank, identity::validate_uuid, models::IpcError};

pub(in crate::mcp) const CURSOR_LIMIT: usize = 512;

pub(super) type Key = (Reverse<Rank>, String);

#[derive(Deserialize, Serialize)]
struct Token {
    version: u8,
    filters: String,
    rank: Rank,
    asset_id: String,
}

pub(super) struct Cursor {
    filters: String,
    pub(super) after: Option<Key>,
}

impl Cursor {
    pub(super) fn new(args: &SearchArgs) -> Result<Self, IpcError> {
        let serialized = serde_json::to_vec(args).map_err(|_| invalid_args())?;
        let filters = format!("{:x}", Sha256::digest(serialized));
        let after = args
            .cursor
            .as_deref()
            .map(|value| {
                if value.is_empty() || value.len() > CURSOR_LIMIT || args.offset != 0 {
                    return Err(invalid_args());
                }
                let payload = URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid_args())?;
                let token: Token = serde_json::from_slice(&payload).map_err(|_| invalid_args())?;
                if token.version != 1
                    || token.filters != filters
                    || validate_uuid(&token.asset_id).is_err()
                {
                    return Err(invalid_args());
                }
                Ok((Reverse(token.rank), token.asset_id))
            })
            .transpose()?;
        Ok(Self { filters, after })
    }

    pub(super) fn next(&self, (Reverse(rank), asset_id): Key) -> Result<String, serde_json::Error> {
        serde_json::to_vec(&Token {
            version: 1,
            filters: self.filters.clone(),
            rank,
            asset_id,
        })
        .map(|payload| URL_SAFE_NO_PAD.encode(payload))
    }
}
