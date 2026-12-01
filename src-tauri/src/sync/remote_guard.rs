// 职责：在启动 Rclone 前核对 Google Drive 备份目录的身份、类型与回收站状态。
// 输入：现有 Drive 客户端、files API 基址、已解析目录 ID、绑定来源、Bearer 凭据和取消信号。
// 输出：校验通过，或不包含目录名、ID、响应正文及凭据的 IPC 错误。
use std::time::Duration;

use reqwest::Client;

use crate::{cancel::CancelToken, models::IpcError};

use super::drive::{self, DriveError, DriveStep};

const DEADLINE: Duration = Duration::from_secs(30);

pub(super) async fn verify(
    client: &Client,
    files: &str,
    folder: &str,
    used_saved_id: bool,
    token: &str,
    cancel: &CancelToken,
) -> Result<(), IpcError> {
    tokio::time::timeout(
        DEADLINE,
        drive::inspect_folder(client, files, folder, token, cancel),
    )
    .await
    .unwrap_or(Err(DriveError::Timeout))
    .map_err(|error| inspection_error(error, used_saved_id))
}

fn inspection_error(error: DriveError, used_saved_id: bool) -> IpcError {
    if error != DriveError::NotFound {
        return error.ipc(DriveStep::Inspect);
    }
    // syncText.ts recognizes only these exact messages, never any Drive response text.
    let message = if used_saved_id {
        "无法访问云端备份目录（使用了已保存的目录绑定）。"
    } else {
        "无法访问云端备份目录（本次按名称查找或创建）。"
    };
    IpcError::new("remote_root_missing", message)
}

#[cfg(test)]
#[path = "remote_guard_tests.rs"]
mod tests;
