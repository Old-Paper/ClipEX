// 职责：在 SQLite 提交或失败后完成磁盘操作的后处理。
// 输入：已应用的目录或素材操作及固定句柄。
// 输出：提交时清理补偿资源，失败时尽量恢复原状态。
use crate::models::IpcError;

use super::super::{tools_files, tools_folders};

pub(in crate::mcp) enum Applied {
    Files(tools_files::AppliedFiles),
    Folders(tools_folders::Applied),
}

impl Applied {
    pub(in crate::mcp) fn rollback(self) -> Result<(), IpcError> {
        match self {
            Self::Files(files) => files.rollback(),
            Self::Folders(folders) => folders.rollback(),
        }
    }

    pub(in crate::mcp) fn commit(self) {
        match self {
            Self::Files(files) => files.commit(),
            Self::Folders(folders) => folders.commit(),
        }
    }
}
