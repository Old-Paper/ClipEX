// 职责：定义数据库层统一错误类型。
// 输入：rusqlite 错误、迁移校验失败、写者队列状态。
// 输出：可读的 DbError；不负责重试或 UI 提示文案。
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("pragma {name} expected {expected}, got {actual}")]
    PragmaMismatch {
        name: &'static str,
        expected: String,
        actual: String,
    },
    #[error("database user_version {found} is newer than supported {supported}; writes refused")]
    FutureVersion { found: u32, supported: u32 },
    #[error("database has user_version 0 but already contains schema objects; refusing to migrate")]
    UnversionedNonEmpty,
    #[error("migration list invalid: {0}")]
    InvalidMigrations(String),
    #[error("migration {version} ({name}) failed: {source}")]
    MigrationFailed {
        version: u32,
        name: &'static str,
        #[source]
        source: rusqlite::Error,
    },
    #[error("writer queue full")]
    QueueFull,
    #[error("writer thread stopped")]
    WriterClosed,
    #[error("reader lock poisoned")]
    ReaderPoisoned,
}

impl DbError {
    /// SQLITE_BUSY / SQLITE_LOCKED：可按退避策略重试整个幂等事务。
    pub fn is_busy(err: &rusqlite::Error) -> bool {
        matches!(
            err.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy) | Some(rusqlite::ErrorCode::DatabaseLocked)
        )
    }
}
