// 职责：按 PRAGMA user_version 在单一 BEGIN IMMEDIATE 事务内执行待运行迁移。
// 输入：已配置 PRAGMA 的写连接；include_str! 嵌入的有序纯 DDL 迁移列表。
// 输出：迁移报告或错误（失败整体回滚、版本不变）；不负责备份与互斥锁。
use rusqlite::{Connection, TransactionBehavior};

use super::DbError;

/// 一条已发布迁移。已发布内容不可改写，只能按序追加。
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// 内置迁移，version 必须从 1 起连续递增。
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "001_init",
        sql: include_str!("../../../migrations/001_init.sql"),
    },
    Migration {
        version: 2,
        name: "002_asset_rights",
        sql: include_str!("../../../migrations/002_asset_rights.sql"),
    },
    Migration {
        version: 3,
        name: "003_asset_ai",
        sql: include_str!("../../../migrations/003_asset_ai.sql"),
    },
    Migration {
        version: 4,
        name: "004_rights_paid_commercial",
        sql: include_str!("../../../migrations/004_rights_paid_commercial.sql"),
    },
    Migration {
        version: 5,
        name: "005_card_timestamps",
        sql: include_str!("../../../migrations/005_card_timestamps.sql"),
    },
    Migration {
        version: 6,
        name: "006_fast_rebind",
        sql: include_str!("../../../migrations/006_fast_rebind.sql"),
    },
    Migration {
        version: 7,
        name: "007_copyright_status",
        sql: include_str!("../../../migrations/007_copyright_status.sql"),
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub from_version: u32,
    pub to_version: u32,
    pub applied: Vec<u32>,
}

pub fn user_version(conn: &Connection) -> Result<u32, DbError> {
    let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    u32::try_from(v).map_err(|_| DbError::InvalidMigrations(format!("bad user_version {v}")))
}

/// 运行内置迁移。
pub fn run_migrations(conn: &mut Connection) -> Result<MigrationReport, DbError> {
    run_with(conn, MIGRATIONS)
}

/// 运行指定迁移列表（测试可注入故障迁移）。
pub fn run_with(
    conn: &mut Connection,
    migrations: &[Migration],
) -> Result<MigrationReport, DbError> {
    validate_sequence(migrations)?;
    let target = migrations.last().map_or(0, |m| m.version);
    let current = user_version(conn)?;
    if current > target {
        return Err(DbError::FutureVersion {
            found: current,
            supported: target,
        });
    }
    if current == target {
        return Ok(MigrationReport {
            from_version: current,
            to_version: current,
            applied: vec![],
        });
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if current == 0 {
        let objects: i64 = tx.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )?;
        if objects > 0 {
            return Err(DbError::UnversionedNonEmpty); // tx 在 drop 时回滚
        }
    }
    let mut applied = Vec::new();
    for m in migrations.iter().filter(|m| m.version > current) {
        tx.execute_batch(m.sql)
            .map_err(|source| DbError::MigrationFailed {
                version: m.version,
                name: m.name,
                source,
            })?;
        applied.push(m.version);
    }
    tx.pragma_update(None, "user_version", target)?;
    tx.commit()?;
    Ok(MigrationReport {
        from_version: current,
        to_version: target,
        applied,
    })
}

fn validate_sequence(migrations: &[Migration]) -> Result<(), DbError> {
    for (i, m) in migrations.iter().enumerate() {
        let expected = u32::try_from(i + 1).unwrap_or(u32::MAX);
        if m.version != expected {
            return Err(DbError::InvalidMigrations(format!(
                "position {i} has version {}, expected {expected}",
                m.version
            )));
        }
        let upper = m.sql.to_ascii_uppercase();
        if upper.contains("BEGIN TRANSACTION") || upper.contains("COMMIT;") {
            return Err(DbError::InvalidMigrations(format!(
                "{} must be pure DDL without its own transaction control",
                m.name
            )));
        }
    }
    Ok(())
}
