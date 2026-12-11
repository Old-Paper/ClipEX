// 职责：打开 SQLite 连接并在事务外设定连接级 PRAGMA，读回核对。
// 输入：库文件路径；写连接或只读连接的角色。
// 输出：已配置的 rusqlite::Connection；不执行迁移、不开启事务。
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use super::DbError;

pub const BUSY_TIMEOUT_MS: u32 = 3000;
/// 每条连接的 SQLite 页缓存上限（负数表示 KiB，-16000 ≈ 16 MiB）。
pub const CACHE_SIZE_KIB: i64 = -16_000;

/// 打开唯一写连接：foreign_keys=ON → busy_timeout=3000 → journal_mode=WAL（核对 wal）→ synchronous=NORMAL。
/// busy_timeout 先于 journal_mode 设置，使切换 WAL 时遇锁也会等待。
pub fn open_writer(path: &Path) -> Result<Connection, DbError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    apply_common(&conn)?;
    let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    expect_eq("journal_mode", "wal", &mode.to_ascii_lowercase())?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    let sync: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
    expect_eq("synchronous", "1", &sync.to_string())?;
    Ok(conn)
}

/// 打开只读连接：重新设定连接级参数并附加 query_only=ON。库必须已由写连接创建并切换 WAL。
pub fn open_reader(path: &Path) -> Result<Connection, DbError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    apply_common(&conn)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "query_only", "ON")?;
    let qo: i64 = conn.pragma_query_value(None, "query_only", |r| r.get(0))?;
    expect_eq("query_only", "1", &qo.to_string())?;
    Ok(conn)
}

pub(super) fn register_functions(conn: &Connection) -> rusqlite::Result<()> {
    use crate::{models::LicenseStatus, rights_rules::RuleInput};
    use rusqlite::functions::FunctionFlags;
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function("clipex_contains_ci", 2, flags, |ctx| {
        let haystack = ctx.get::<String>(0)?.to_lowercase();
        let needle = ctx.get::<String>(1)?.to_lowercase();
        Ok(haystack.contains(&needle))
    })?;
    conn.create_scalar_function("clipex_nonblank", 1, flags, |ctx| {
        Ok(!ctx.get::<String>(0)?.trim().is_empty())
    })?;
    conn.create_scalar_function("clipex_rights_weight", 4, flags, |ctx| {
        let status: Option<String> = ctx.get(0)?;
        let platform: Option<String> = ctx.get(1)?;
        let label: Option<String> = ctx.get(2)?;
        Ok(RuleInput {
            status: status
                .as_deref()
                .and_then(LicenseStatus::from_token)
                .unwrap_or_default(),
            platform: platform.as_deref().unwrap_or_default(),
            license_label: label.as_deref().unwrap_or_default(),
            has_certificate: ctx.get::<bool>(3)?,
        }
        .badge()
        .safety_weight())
    })?;
    conn.create_scalar_function("clipex_automatic_copyright", 7, flags, |ctx| {
        use super::copyright_evidence::Evidence;
        let text = |index| {
            ctx.get::<Option<String>>(index)
                .map(Option::unwrap_or_default)
        };
        Ok(Evidence {
            status: LicenseStatus::from_token(&text(0)?).unwrap_or_default(),
            platform: &text(1)?,
            url: &text(2)?,
            source_id: &text(3)?,
            license_label: &text(4)?,
            downloaded: ctx.get(5)?,
            certificate: ctx.get(6)?,
        }
        .badge()
        .map(|status| status.as_str()))
    })?;
    Ok(())
}

fn apply_common(conn: &Connection) -> Result<(), DbError> {
    register_functions(conn)?;
    conn.create_collation("NATURAL_NOCASE", super::natural_sort::compare)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    let fk: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
    expect_eq("foreign_keys", "1", &fk.to_string())?;
    conn.pragma_update(None, "busy_timeout", BUSY_TIMEOUT_MS)?;
    let bt: i64 = conn.pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
    expect_eq(
        "busy_timeout",
        &BUSY_TIMEOUT_MS.to_string(),
        &bt.to_string(),
    )?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    let ts: i64 = conn.pragma_query_value(None, "temp_store", |r| r.get(0))?;
    expect_eq("temp_store", "2", &ts.to_string())?;
    conn.pragma_update(None, "cache_size", CACHE_SIZE_KIB)?;
    let cs: i64 = conn.pragma_query_value(None, "cache_size", |r| r.get(0))?;
    expect_eq("cache_size", &CACHE_SIZE_KIB.to_string(), &cs.to_string())?;
    Ok(())
}

fn expect_eq(name: &'static str, expected: &str, actual: &str) -> Result<(), DbError> {
    if expected == actual {
        Ok(())
    } else {
        Err(DbError::PragmaMismatch {
            name,
            expected: expected.to_owned(),
            actual: actual.to_owned(),
        })
    }
}
