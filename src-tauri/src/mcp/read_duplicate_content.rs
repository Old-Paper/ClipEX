// 职责：在固定的在线挂载路径内验证查重候选的文件内容。
// 输入：已校验的相对路径、索引大小和请求级读取预算。
// 输出：完整 SHA-256 或 fp1 采样指纹，拒绝变化或无法读取的原件。
use std::{
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

use super::super::open_root;
use crate::{
    db::MediaRoot,
    media::fingerprint::{current_version, file_version, fingerprint, open_original, Stamp},
    models::IpcError,
};

pub(super) struct Budget {
    start: Instant,
    bytes_left: u64,
    files_left: u32,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            start: Instant::now(),
            bytes_left: 4 * 1024 * 1024 * 1024,
            files_left: 4096,
        }
    }

    fn check(&self) -> Result<(), IpcError> {
        if self.start.elapsed() >= Duration::from_secs(8) {
            return Err(exhausted());
        }
        Ok(())
    }

    fn begin(&mut self, size: u64) -> Result<(), IpcError> {
        self.check()?;
        self.bytes_left = self.bytes_left.checked_sub(size).ok_or_else(exhausted)?;
        self.files_left = self.files_left.checked_sub(1).ok_or_else(exhausted)?;
        Ok(())
    }
}

fn exhausted() -> IpcError {
    IpcError::new(
        "mcp_duplicate_scan_budget",
        "候选文件超过单次内容校验预算。请缩小到单个素材库后重试。",
    )
}

pub(super) fn digest(
    budget: &mut Budget,
    root: &MediaRoot,
    data: &Path,
    rel: &str,
    size: u64,
    full: bool,
) -> Result<Option<String>, IpcError> {
    budget.begin(if full { size } else { size.min(128 * 1024) })?;
    let Some(mut dir) = open_root(root, data) else {
        return Ok(None);
    };
    let (parent, leaf) = rel.rsplit_once('/').unwrap_or(("", rel));
    if dir.descend(parent).is_err() {
        return Ok(None);
    }
    let path = dir.path.join(leaf);
    if !full {
        let sampled = std::fs::symlink_metadata(&path)
            .ok()
            .and_then(|meta| Stamp::from_metadata(&meta).ok())
            .filter(|stamp| u64::try_from(stamp.size).ok() == Some(size))
            .and_then(|stamp| fingerprint(&path, stamp).ok())
            .map(|(digest, _)| digest);
        return Ok(sampled);
    }
    let Ok(mut file) = open_original(&path) else {
        return Ok(None);
    };
    let Ok(version) = file_version(&file) else {
        return Ok(None);
    };
    if u64::try_from(version.stamp.size).ok() != Some(size) {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    let mut remaining = size;
    while remaining > 0 {
        budget.check()?;
        let block = remaining.min(buffer.len() as u64) as usize;
        if file.read_exact(&mut buffer[..block]).is_err() {
            return Ok(None);
        }
        hash.update(&buffer[..block]);
        remaining -= block as u64;
    }
    if file_version(&file).ok().as_ref() != Some(&version)
        || current_version(&path).ok().as_ref() != Some(&version)
    {
        return Ok(None);
    }
    Ok(Some(format!("{:x}", hash.finalize())))
}
