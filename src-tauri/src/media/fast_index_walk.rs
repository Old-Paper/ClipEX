// 职责：固定普通目录链并枚举快速索引观测。
// 输入：受管挂载根、忽略规则和取消令牌。
// 输出：安全的文件位置观测并记录未完成项，不读取媒体内容。
use std::fs;

use crate::{
    cancel::CancelToken,
    db::index::{check_cancel, Location},
    folders::paths::{join, PinnedDir},
    models::IpcError,
};

use super::super::{
    fingerprint::{created_at, Stamp},
    ignore_rules::ignored_entry,
    paths::{is_reparse_point, path_key},
    walk::ignore,
};
use super::FastScan;

// An entry can reappear behind the walker (e.g. during a replace). Confirm the
// miss without walking through a junction or treating denied access as absence.
pub(super) fn confirm_unseen(
    root: &PinnedDir,
    rel: &str,
    sidecars: bool,
) -> Result<Option<bool>, IpcError> {
    if crate::folders::paths::relative(rel).is_err() || rel.is_empty() {
        return Ok(Some(true));
    }
    let mut parent = root.clone();
    let mut parts = rel.split('/').peekable();
    while let Some(name) = parts.next() {
        let path = parent.path.join(name);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Some(false)),
            Err(err) => return Err(err.into()),
        };
        if is_reparse_point(&meta)
            || ignore(name, &meta, sidecars)
            || ignored_entry(&path, meta.is_dir(), sidecars, &root.path)
        {
            return Ok(Some(true));
        }
        if parts.peek().is_some() != meta.is_dir() {
            return Ok(Some(false));
        }
        if meta.is_dir() {
            parent.child(name, false)?;
        }
    }
    Ok(None)
}

pub(super) fn walk(
    root: &PinnedDir,
    sidecars: bool,
    cancel: &CancelToken,
    scan: &mut FastScan<'_>,
) -> Result<(), IpcError> {
    let mut stack = vec![(root.clone(), fs::read_dir(&root.path)?)];
    while let Some((dir, entries)) = stack.last_mut() {
        check_cancel(cancel)?;
        let Some(item) = entries.next() else {
            stack.pop();
            continue;
        };
        let Ok(item) = item else {
            scan.summary.deferred += 1;
            continue;
        };
        // On Windows the metadata is from FindFirst/NextFileW, not a child
        // file handle; an exclusive editor lock therefore does not hide the entry.
        let Ok(meta) = item.metadata() else {
            scan.summary.deferred += 1;
            continue;
        };
        let name = item.file_name();
        let Some(name) = name.to_str() else {
            scan.summary.deferred += 1;
            continue;
        };
        let path = dir.path.join(name);
        if is_reparse_point(&meta)
            || ignore(name, &meta, sidecars)
            || ignored_entry(&path, meta.is_dir(), sidecars, &root.path)
        {
            continue;
        }
        let Ok(key) = path_key(&path) else {
            scan.summary.deferred += 1;
            continue;
        };
        if meta.is_dir() {
            let mut child = dir.clone();
            match child
                .child(name, false)
                .and_then(|()| Ok(fs::read_dir(&child.path)?))
            {
                Ok(items) => stack.push((child, items)),
                Err(_) => scan.summary.deferred += 1,
            }
        } else if meta.is_file() {
            let Ok(stamp) = Stamp::from_metadata(&meta) else {
                scan.summary.deferred += 1;
                continue;
            };
            scan.observe(Location {
                path_key: key,
                rel_path: join(&dir.rel, name),
                file_name: name.to_owned(),
                stamp,
                file_created: created_at(&meta),
            })?;
        }
    }
    Ok(())
}
