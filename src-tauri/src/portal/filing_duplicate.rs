// 职责：在归档串行边界内识别已落盘的站点快存素材。
// 输入：实际目标目录、净化后的来源页、暂存文件与活跃索引。
// 输出：经真实库文件复核的同一素材 ID，或继续新建归档。
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use rusqlite::params;

use super::{io_error, ready};
use crate::{
    cancel::CancelToken,
    folders::paths::name,
    media::{
        fingerprint::{current_version, file_version, fingerprint, open_original},
        paths::path_key,
    },
    models::IpcError,
    state::AppState,
};

pub(super) struct Scope<'a> {
    pub root_id: &'a str,
    pub dir: &'a Path,
    pub source_url: &'a str,
}

pub(super) fn find(
    s: &AppState,
    scope: Scope<'_>,
    source: &Path,
    input: &mut File,
    cancel: &CancelToken,
) -> Result<Option<String>, IpcError> {
    ready(cancel)?;
    let version = file_version(input).map_err(io_error)?;
    let (digest, sampled) = fingerprint(source, version.stamp).map_err(io_error)?;
    if sampled != version {
        return Err(io_error(io::ErrorKind::InvalidData.into()));
    }
    let dir = path_key(scope.dir)?;
    let prefix = format!("{}/", dir.trim_end_matches('/'));
    let end = format!("{}0", dir.trim_end_matches('/'));
    // The live-path bounds select this directory and its descendants without LIKE wildcards.
    // Only a direct child from the existing rights record can be considered; no file name heuristic.
    let candidates = s.db.read(|conn| {
        let mut stmt = conn.prepare(
            "SELECT a.asset_id, l.file_name, l.path_key
             FROM assets a JOIN locations l USING(asset_id) JOIN asset_rights r USING(asset_id)
             WHERE a.size_bytes=?1 AND a.fingerprint=?2 AND l.root_id=?3 AND l.missing=0
               AND l.path_key>=?4 AND l.path_key<?5 AND r.source_url=?6
               AND instr(substr(l.path_key, length(?4)+1), '/')=0
             ORDER BY l.path_key",
        )?;
        let args = params![
            version.stamp.size,
            digest,
            scope.root_id,
            prefix,
            end,
            scope.source_url
        ];
        let rows = stmt.query_map(args, |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    for (id, leaf, key) in candidates {
        ready(cancel)?;
        if name(&leaf).is_err() {
            continue;
        }
        let path = scope.dir.join(leaf);
        if !path_key(&path).is_ok_and(|derived| derived == key) {
            continue;
        }
        let Ok(mut existing) = open_original(&path) else {
            continue;
        };
        let Ok(before) = file_version(&existing) else {
            continue;
        };
        if before.stamp.size != version.stamp.size {
            continue;
        }
        // fp1 samples large files, so it can only narrow candidates, not establish equality.
        input.seek(SeekFrom::Start(0)).map_err(io_error)?;
        if same_bytes(input, &mut existing, version.stamp.size as u64, cancel)?
            && file_version(&existing).is_ok_and(|after| after == before)
            && current_version(&path).is_ok_and(|after| after == before)
        {
            if file_version(input).map_err(io_error)? != version {
                return Err(io_error(io::ErrorKind::InvalidData.into()));
            }
            ready(cancel)?;
            return Ok(Some(id));
        }
    }
    input.seek(SeekFrom::Start(0)).map_err(io_error)?;
    ready(cancel)?;
    Ok(None)
}

fn same_bytes(
    staged: &mut File,
    existing: &mut File,
    mut left: u64,
    cancel: &CancelToken,
) -> Result<bool, IpcError> {
    let mut a = vec![0; 128 * 1024];
    let mut b = vec![0; a.len()];
    while left != 0 {
        ready(cancel)?;
        let n = left.min(a.len() as u64) as usize;
        if existing.read_exact(&mut b[..n]).is_err() {
            return Ok(false);
        }
        staged.read_exact(&mut a[..n]).map_err(io_error)?;
        if a[..n] != b[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}
