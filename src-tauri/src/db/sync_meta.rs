// 职责：在一致读事务内导出便携行，并在写者事务中维护对应 SQLite 表。
// 输入：AppDb、便携行的查询键及已验证的素材、备注、标签组数据。
// 输出：不含本机观察值的行；保留 FTS 行号及不可携带的本机扩展。
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::models::CopyrightStatus;

// Not an x-* extension: this metadata is private to the replica and never exported.
pub(crate) const NOTE_LWW_CLOCK_PATH: &str = "$.clipex_note_lww_clock";
pub(crate) const NOTE_LWW_CLOCK_KEY: &str = "clipex_note_lww_clock";
pub(crate) const COPYRIGHT_STATUS_PATH: &str = r#"$."x-clipex-copyright-status""#;
pub(crate) const COPYRIGHT_STATUS_CLOCK_MAX: i64 = (1 << 53) - 1;

pub(crate) fn apply_copyright_status(
    conn: &Connection,
    asset_id: &str,
    status: Option<CopyrightStatus>,
    marker: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE assets SET copyright_status=?2,extra_json=json_set(extra_json,?3,json(?4))
         WHERE asset_id=?1",
        params![asset_id, status, COPYRIGHT_STATUS_PATH, marker],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    Asset,
    Note,
    Labels,
}

impl Kind {
    pub(crate) const ALL: [Self; 3] = [Self::Asset, Self::Note, Self::Labels];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Note => "note",
            Self::Labels => "labels",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SyncRow {
    pub asset_id: String,
    pub updated_at: i64,
    pub device_id: String,
    pub extra_json: String,
    pub data: Data,
}

#[derive(Debug, Clone)]
pub(crate) enum Data {
    Asset {
        size_bytes: i64,
        fingerprint: String,
        rating: u8,
    },
    Note(String),
    Labels(Vec<String>, Vec<Color>),
}

impl Data {
    pub(crate) fn kind(&self) -> Kind {
        match self {
            Self::Asset { .. } => Kind::Asset,
            Self::Note(_) => Kind::Note,
            Self::Labels(..) => Kind::Labels,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Color {
    pub slot: u8,
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

pub(crate) fn visit_records_in<E: From<rusqlite::Error>>(
    conn: &Connection,
    mut visit: impl FnMut(SyncRow) -> Result<(), E>,
) -> Result<(), E> {
    for kind in Kind::ALL {
        let table = match kind {
            Kind::Asset => "assets",
            Kind::Note => "notes",
            Kind::Labels => "label_sets",
        };
        let mut stmt = conn.prepare(&format!(
            "{} WHERE EXISTS (SELECT 1 FROM assets verified WHERE verified.asset_id={table}.asset_id
                              AND verified.fingerprint!=?1) ORDER BY asset_id", select(kind)
        ))?;
        let mut rows = stmt.query([super::enrichment::PENDING_FINGERPRINT])?;
        while let Some(row) = rows.next()? {
            visit(read_row(conn, kind, row)?)?;
        }
    }
    Ok(())
}

pub(crate) fn check_references<'a>(
    conn: &Connection,
    ids: impl IntoIterator<Item = &'a str>,
) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare("SELECT EXISTS(SELECT 1 FROM assets WHERE asset_id=?1)")?;
    for id in ids {
        if !stmt.query_row([id], |row| row.get::<_, bool>(0))? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn read_record(
    conn: &Connection,
    kind: Kind,
    asset_id: &str,
) -> rusqlite::Result<Option<SyncRow>> {
    conn.prepare_cached(&format!("{} WHERE asset_id=?1", select(kind)))?
        .query_row([asset_id], |row| read_row(conn, kind, row))
        .optional()
}

fn select(kind: Kind) -> &'static str {
    match kind {
        Kind::Asset => "SELECT asset_id,updated_at,device_id,extra_json,size_bytes,fingerprint,rating FROM assets",
        Kind::Note => "SELECT asset_id,updated_at,device_id,extra_json,body FROM notes",
        Kind::Labels => "SELECT asset_id,updated_at,device_id,extra_json FROM label_sets",
    }
}

fn read_row(conn: &Connection, kind: Kind, row: &Row<'_>) -> rusqlite::Result<SyncRow> {
    let asset_id: String = row.get(0)?;
    let data = match kind {
        Kind::Asset => Data::Asset {
            size_bytes: row.get(4)?,
            fingerprint: row.get(5)?,
            rating: row.get(6)?,
        },
        Kind::Note => Data::Note(row.get(4)?),
        Kind::Labels => {
            let tags = super::tags::read_tags(conn, &asset_id)?;
            let mut stmt = conn.prepare_cached(
                "SELECT slot,l,a,b FROM asset_colors WHERE asset_id=?1 ORDER BY slot",
            )?;
            let colors = stmt
                .query_map([&asset_id], |r| {
                    Ok(Color {
                        slot: r.get(0)?,
                        l: r.get(1)?,
                        a: r.get(2)?,
                        b: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Data::Labels(tags, colors)
        }
    };
    Ok(SyncRow {
        asset_id,
        updated_at: row.get(1)?,
        device_id: row.get(2)?,
        extra_json: row.get(3)?,
        data,
    })
}

pub(crate) fn write_record(conn: &Connection, row: &SyncRow) -> rusqlite::Result<()> {
    let SyncRow {
        asset_id,
        updated_at,
        device_id,
        extra_json,
        data,
    } = row;
    match data {
        Data::Asset {
            size_bytes,
            fingerprint,
            rating,
        } => {
            conn.execute(
                "INSERT INTO assets(asset_id,updated_at,device_id,extra_json,size_bytes,fingerprint,rating)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(asset_id) DO UPDATE SET updated_at=excluded.updated_at,
                   device_id=excluded.device_id,extra_json=excluded.extra_json,size_bytes=excluded.size_bytes,
                   fingerprint=excluded.fingerprint,rating=excluded.rating",
                params![asset_id, updated_at, device_id, extra_json, size_bytes, fingerprint, rating],
            )?;
        }
        Data::Note(body) => {
            conn.execute(
                "INSERT INTO notes(asset_id,updated_at,device_id,extra_json,body) VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(asset_id) DO UPDATE SET updated_at=excluded.updated_at,
                   device_id=excluded.device_id,extra_json=excluded.extra_json,body=excluded.body",
                params![asset_id, updated_at, device_id, extra_json, body],
            )?;
        }
        Data::Labels(tags, colors) => {
            conn.execute(
                "INSERT INTO label_sets(asset_id,updated_at,device_id,extra_json) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(asset_id) DO UPDATE SET updated_at=excluded.updated_at,
                   device_id=excluded.device_id,extra_json=excluded.extra_json",
                params![asset_id, updated_at, device_id, extra_json],
            )?;
            conn.execute("DELETE FROM asset_tags WHERE asset_id=?1", [asset_id])?;
            conn.execute("DELETE FROM asset_colors WHERE asset_id=?1", [asset_id])?;
            let mut insert_tag = conn.prepare_cached("INSERT INTO asset_tags VALUES (?1,?2)")?;
            for tag in tags {
                insert_tag.execute(params![asset_id, tag])?;
            }
            let mut insert_color =
                conn.prepare_cached("INSERT INTO asset_colors VALUES (?1,?2,?3,?4,?5)")?;
            for c in colors {
                insert_color.execute(params![asset_id, c.slot, c.l, c.a, c.b])?;
            }
        }
    }
    Ok(())
}
