// 职责：核对索引记录的磁盘身份，拒绝导入后被替换的原件。
// 输入：SQLite 记录的大小、mtime、指纹，以及已打开的普通文件句柄。
// 输出：身份一致时为真；指纹尚未生成时退回大小与 mtime 复核。
use std::{fs::File, path::Path};

use crate::media::fingerprint::{fingerprint_pinned, Stamp};

pub(super) struct Ident {
    size: i64,
    mtime: i64,
    fingerprint: Option<String>,
}

impl Ident {
    pub(super) fn new(size: i64, mtime: i64, fingerprint: String) -> Self {
        // 只有已落地的 fp1 摘要才能比对；扫描后尚未补齐的 "pending" 只核对大小与 mtime。
        let fingerprint = fingerprint.starts_with("fp1:").then_some(fingerprint);
        Self {
            size,
            mtime,
            fingerprint,
        }
    }

    pub(super) fn matches(&self, path: &Path, file: &File) -> bool {
        let stamp = match file.metadata().and_then(|meta| Stamp::from_metadata(&meta)) {
            Ok(stamp) => stamp,
            Err(_) => return false,
        };
        if stamp.size != self.size || stamp.mtime != self.mtime {
            return false;
        }
        let Some(expected) = self.fingerprint.as_deref() else {
            return true;
        };
        fingerprint_pinned(path, file, stamp).is_ok_and(|(digest, _)| digest == expected)
    }
}
