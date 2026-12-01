// 职责：解码 Windows 目录通知并过滤不安全的相对路径。
// 输入：已完成的 ReadDirectoryChangesW 缓冲区。
// 输出：通过纯词法检查的新增、写入及重命名目的路径。
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_RENAMED_NEW_NAME,
};

pub(super) fn for_each_path(mut events: &[u8], mut emit: impl FnMut(PathBuf)) {
    // FILE_NOTIFY_INFORMATION starts with next offset, action and filename byte length.
    while events.len() >= 12 {
        let word = |start| u32::from_le_bytes(events[start..start + 4].try_into().unwrap());
        let next = word(0) as usize;
        let action = word(4);
        let name_bytes = word(8) as usize;
        if name_bytes == 0 || name_bytes % 2 != 0 || name_bytes > events.len() - 12 {
            break;
        }
        let end = 12 + name_bytes;
        if next != 0 && (next < end || next > events.len() || next % 4 != 0) {
            break;
        }
        if matches!(
            action,
            FILE_ACTION_ADDED | FILE_ACTION_MODIFIED | FILE_ACTION_RENAMED_NEW_NAME
        ) {
            let units: Vec<_> = events[12..end]
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            if let Ok(name) = String::from_utf16(&units) {
                if safe_relative(&name) {
                    emit(PathBuf::from(name));
                }
            }
        }
        if next == 0 {
            break;
        }
        events = &events[next..];
    }
}

fn safe_relative(name: &str) -> bool {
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
    // The index consumer applies the current sidecar setting and validates that the path
    // is still a plain file under the same mount; the notification itself proves neither.
    !super::super::ignore_rules::ignored_path_for_scan(Path::new(name), false, false)
}
