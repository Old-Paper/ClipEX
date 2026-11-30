// 职责：将内部运行错误转为稳定的 IPC 错误码。
// 输入：数据库、文件系统或后台任务错误。
// 输出：面向 IPC 的具名错误，不附带本机内部数据库路径。
use crate::{db::DbError, models::IpcError};

impl From<DbError> for IpcError {
    fn from(error: DbError) -> Self {
        if let DbError::Sqlite(err) = &error {
            eprintln!("[database] {err}");
        }
        match error {
            DbError::Io(err) => err.into(),
            DbError::QueueFull => Self::new("database_busy", "Database write queue is full"),
            DbError::Sqlite(err) if DbError::is_busy(&err) => {
                Self::new("database_busy", "Database is locked; please retry")
            }
            _ => Self::new("database_error", "Local database operation failed"),
        }
    }
}

impl From<rusqlite::Error> for IpcError {
    fn from(error: rusqlite::Error) -> Self {
        DbError::from(error).into()
    }
}

impl From<std::io::Error> for IpcError {
    fn from(error: std::io::Error) -> Self {
        Self::new("io_error", error.to_string())
    }
}
