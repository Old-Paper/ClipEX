// 职责：解码 Windows 目录通知，确定相邻改名两侧并过滤不安全的路径。
// 输入：已完成的 ReadDirectoryChangesW 缓冲区。
// 输出：安全的相对路径及可配对的旧侧；发现通知丢失时返回错误。
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_ACTION_RENAMED_OLD_NAME,
};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Name,
    Modified,
    UnpairedDestination,
}

pub(super) fn for_each_path(
    mut events: &[u8],
    mut emit: impl FnMut(PathBuf, Option<PathBuf>, Kind),
) -> Result<(), ()> {
    // Do not carry a pair across buffers: a move out and an unrelated move in are unpaired.
    let mut old = None;
    loop {
        let record = decode(events);
        // Pair against the previous raw record, not the previous accepted record.
        if !matches!(&record, Ok((FILE_ACTION_RENAMED_NEW_NAME, Some(_), _))) {
            if let Some(old) = old.take() {
                emit(old, None, Kind::Name);
            }
        }
        let (action, path, next) = record?;
        if action == FILE_ACTION_RENAMED_OLD_NAME {
            old = path;
        } else if let Some(path) = path {
            let old = old.take();
            let kind = match action {
                FILE_ACTION_MODIFIED => Kind::Modified,
                FILE_ACTION_RENAMED_NEW_NAME if old.is_none() => Kind::UnpairedDestination,
                _ => Kind::Name,
            };
            emit(path, old, kind);
        }
        if next == 0 {
            if let Some(old) = old.take() {
                emit(old, None, Kind::Name);
            }
            return Ok(());
        }
        events = &events[next..];
    }
}

fn decode(events: &[u8]) -> Result<(u32, Option<PathBuf>, usize), ()> {
    // FILE_NOTIFY_INFORMATION starts with next offset, action and filename byte length.
    if events.len() < 12 {
        return Err(());
    }
    let word = |start| u32::from_le_bytes(events[start..start + 4].try_into().unwrap());
    let next = word(0) as usize;
    let action = word(4);
    let name_bytes = word(8) as usize;
    if name_bytes == 0 || name_bytes % 2 != 0 || name_bytes > events.len() - 12 {
        return Err(());
    }
    let end = 12 + name_bytes;
    if (next == 0 && events.len() > end.next_multiple_of(4))
        || (next != 0 && (next < end || next >= events.len() || next % 4 != 0))
        || !matches!(
            action,
            FILE_ACTION_ADDED
                | FILE_ACTION_REMOVED
                | FILE_ACTION_MODIFIED
                | FILE_ACTION_RENAMED_OLD_NAME
                | FILE_ACTION_RENAMED_NEW_NAME
        )
    {
        return Err(());
    }
    let units: Vec<_> = events[12..end]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    // The index does not represent names with unpaired UTF-16 surrogates.
    let path = String::from_utf16(&units)
        .ok()
        .filter(|name| safe_relative(name, action))
        .map(PathBuf::from);
    Ok((action, path, next))
}

fn safe_relative(name: &str, action: u32) -> bool {
    if name.contains(['\0', ':', '/']) {
        return false;
    }
    for part in name.split('\\') {
        if part.is_empty()
            || part.ends_with(['.', ' '])
            || [
                ".bf",
                "$Recycle.Bin",
                "System Volume Information",
                crate::folders::TRASH_DIR,
            ]
            .iter()
            .any(|ignored| part.eq_ignore_ascii_case(ignored))
        {
            return false;
        }
    }
    use super::super::ignore_rules::ignored_path_for_scan;
    // Name events can describe directories; do not filter a directory just because its
    // name has a temporary-file suffix. The worker rechecks type and sidecar settings.
    let path = Path::new(name);
    !ignored_path_for_scan(path, false, false)
        || (action != FILE_ACTION_MODIFIED && !ignored_path_for_scan(path, true, false))
}
