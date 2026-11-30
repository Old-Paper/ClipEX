// 职责：在启动 Rclone 前确认 Google Drive 备份根及其祖先不在回收站。
// 输入：现有 Drive 客户端、files API 基址、已解析目录 ID、Bearer 凭据和取消信号。
// 输出：校验通过，或不包含目录名、ID、响应正文及凭据的 IPC 错误。
use std::{collections::HashSet, time::Duration};

use reqwest::Client;
use serde::Deserialize;

use crate::{cancel::CancelToken, models::IpcError};

use super::drive::{json, valid_id, DriveError, DriveStep};

const FIELDS: &str = "id,name,trashed,parents";
const MAX_ANCESTORS: usize = 16;
const DEADLINE: Duration = Duration::from_secs(30);

#[derive(Default, Deserialize)]
#[serde(default)]
struct Directory {
    id: String,
    trashed: Option<bool>,
    parents: Vec<String>,
}

pub(super) async fn verify(
    client: &Client,
    files: &str,
    folder: &str,
    token: &str,
    cancel: &CancelToken,
) -> Result<(), IpcError> {
    tokio::time::timeout(DEADLINE, walk(client, files, folder, token, cancel))
        .await
        .unwrap_or(Err(DriveError::Timeout))
        .map_err(|error| error.ipc(DriveStep::Inspect))
}

async fn walk(
    client: &Client,
    files: &str,
    folder: &str,
    token: &str,
    cancel: &CancelToken,
) -> Result<(), DriveError> {
    let mut seen = HashSet::new();
    let mut id = folder.to_owned();
    for _ in 0..=MAX_ANCESTORS {
        if !valid_id(&id) || !seen.insert(id.clone()) {
            return Err(DriveError::InvalidResponse);
        }
        let directory: Directory = json(
            client
                .get(format!("{files}/{id}"))
                .bearer_auth(token)
                .query(&[("fields", FIELDS), ("supportsAllDrives", "true")]),
            cancel,
        )
        .await?;
        if directory.id != id {
            return Err(DriveError::InvalidResponse);
        }
        match directory.trashed {
            Some(true) => return Err(DriveError::RootTrashed),
            Some(false) => {}
            None => return Err(DriveError::InvalidResponse),
        }
        // Drive v3 folders have at most one parent. Reject contradictory metadata.
        match directory.parents.as_slice() {
            [] => return Ok(()),
            [parent] => id = parent.clone(),
            _ => return Err(DriveError::InvalidResponse),
        }
    }
    Err(DriveError::InvalidResponse)
}

#[cfg(test)]
#[path = "remote_guard_tests.rs"]
mod tests;
