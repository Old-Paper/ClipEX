// 职责：按“迁移成功后才开放读写”的顺序装配应用数据库句柄。
// 输入：本地应用数据目录下的库文件路径。
// 输出：AppDb（单写者 + 轻量只读连接池）与健康快照；不负责互斥锁与升级前备份。
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

use rusqlite::Connection;

use super::connection::{open_reader, open_writer};
use super::migrate::{run_migrations, user_version, MigrationReport};
use super::writer::{DbWriter, WRITER_QUEUE_CAPACITY};
use super::DbError;

const READ_POOL_SIZE: usize = 4;

struct ReadPool {
    conns: Mutex<Vec<Connection>>,
    available: Condvar,
}

struct ReadGuard<'a> {
    pool: &'a ReadPool,
    conn: Option<Connection>,
}

impl Deref for ReadGuard<'_> {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("borrowed reader missing")
    }
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            if let Ok(mut guard) = self.pool.conns.lock() {
                guard.push(conn);
                self.pool.available.notify_one();
            }
        }
    }
}

impl ReadPool {
    fn open(path: &Path, size: usize) -> Result<Self, DbError> {
        let mut conns = Vec::with_capacity(size);
        for _ in 0..size {
            conns.push(open_reader(path)?);
        }
        Ok(Self {
            conns: Mutex::new(conns),
            available: Condvar::new(),
        })
    }

    fn checkout(&self) -> Result<ReadGuard<'_>, DbError> {
        let mut guard = self.conns.lock().map_err(|_| DbError::ReaderPoisoned)?;
        while guard.is_empty() {
            guard = self
                .available
                .wait(guard)
                .map_err(|_| DbError::ReaderPoisoned)?;
        }
        let conn = guard.pop().ok_or(DbError::ReaderPoisoned)?;
        Ok(ReadGuard {
            pool: self,
            conn: Some(conn),
        })
    }
}

/// 应用数据库：唯一写者 + 4 连接只读借还池。
pub struct AppDb {
    path: PathBuf,
    writer: DbWriter,
    readers: ReadPool,
    migration: MigrationReport,
}

/// 只读连接读回的连接与库状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbHealth {
    pub sqlite_version: String,
    pub user_version: u32,
    pub journal_mode: String,
    pub foreign_keys: bool,
}

impl AppDb {
    /// 打开写连接 → 迁移（失败即返回，不开放任何连接）→ 启动写者 → 打开只读连接池。
    pub fn open(path: &Path) -> Result<Self, DbError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut conn = open_writer(path)?;
        let migration = run_migrations(&mut conn)?;
        let writer = DbWriter::spawn(conn, WRITER_QUEUE_CAPACITY)?;
        let readers = ReadPool::open(path, READ_POOL_SIZE)?;
        Ok(Self {
            path: path.to_path_buf(),
            writer,
            readers,
            migration,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn writer(&self) -> &DbWriter {
        &self.writer
    }

    pub fn migration(&self) -> &MigrationReport {
        &self.migration
    }

    pub(crate) fn read<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, DbError>,
    ) -> Result<T, DbError> {
        let conn = self.readers.checkout()?;
        f(&conn)
    }

    pub fn health(&self) -> Result<DbHealth, DbError> {
        self.read(|conn| {
            let sqlite_version: String =
                conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
            let journal_mode: String =
                conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
            let fk: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
            Ok(DbHealth {
                sqlite_version,
                user_version: user_version(conn)?,
                journal_mode: journal_mode.to_ascii_lowercase(),
                foreign_keys: fk == 1,
            })
        })
    }
}
