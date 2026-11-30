// 职责：校验预览缓存的磁盘对象、文件签名及 LRU 排序。
// 输入：已知的缓存根、分桶名、文件类型及保留字节限额。
// 输出：不越过重解析点的文件检查与最旧条目淘汰。
use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{meta, CacheKind, MAX_PROBE_BYTES};
use crate::media::paths::is_reparse_point;

pub(super) fn plain_dir(path: &Path, create: bool) -> io::Result<()> {
    if create {
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || is_reparse_point(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsafe preview cache directory",
        ));
    }
    Ok(())
}

pub(super) fn plain_file(path: &Path) -> io::Result<Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || is_reparse_point(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsafe preview cache file",
        ));
    }
    Ok(metadata)
}

pub(super) fn valid_entry(path: &Path, kind: CacheKind, length: u64) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut header = [0; 16];
    let wanted = length.min(header.len() as u64) as usize;
    file.read_exact(&mut header[..wanted])?;
    Ok(valid_header(&header[..wanted], kind, length))
}

pub(super) fn valid_header(bytes: &[u8], kind: CacheKind, length: u64) -> bool {
    match kind {
        CacheKind::Probe => length <= MAX_PROBE_BYTES as u64 && bytes.first() == Some(&b'{'),
        CacheKind::Mp4 => {
            let Some(prefix) = bytes.get(..16) else {
                return false;
            };
            let atom_length = u32::from_be_bytes(prefix[..4].try_into().unwrap());
            &prefix[4..8] == b"ftyp" && atom_length >= 16 && u64::from(atom_length) <= length
        }
        CacheKind::WebP => {
            let Some(prefix) = bytes.get(..16) else {
                return false;
            };
            let riff_length = u32::from_le_bytes(prefix[4..8].try_into().unwrap());
            &prefix[..4] == b"RIFF"
                && u64::from(riff_length) + 8 == length
                && &prefix[8..12] == b"WEBP"
                && matches!(&prefix[12..16], b"VP8 " | b"VP8L" | b"VP8X")
        }
    }
}

pub(super) fn cleanup_staging(root: &Path, active: &[(PathBuf, u64)]) -> io::Result<()> {
    for bucket in fs::read_dir(root)? {
        let bucket = bucket?;
        let name = bucket.file_name();
        if !name
            .to_str()
            .is_some_and(|name| name.len() == 2 && is_hex(name))
            || plain_dir(&bucket.path(), false).is_err()
        {
            continue;
        }
        for child in fs::read_dir(bucket.path())? {
            let child = child?;
            let path = child.path();
            if child
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".preview-"))
                && !active.iter().any(|(owned, _)| owned == &path)
                && plain_file(&path).is_ok()
            {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

struct Entry {
    modified: SystemTime,
    length: u64,
    path: PathBuf,
}

pub(super) fn make_room(root: &Path, max: u64) -> io::Result<()> {
    let mut entries = Vec::new();
    let mut total = 0u64;
    for bucket in fs::read_dir(root)? {
        let bucket = bucket?;
        let name = bucket.file_name();
        let Some(name) = name.to_str().filter(|name| name.len() == 2 && is_hex(name)) else {
            continue;
        };
        let bucket = bucket.path();
        if let Err(error) = plain_dir(&bucket, false) {
            if error.kind() == io::ErrorKind::InvalidData {
                continue;
            }
            return Err(error);
        }
        for (path, kind) in candidates(&bucket, name)? {
            let payload = regular_metadata(&path)?;
            let valid = payload
                .as_ref()
                .is_some_and(|file| meta::valid(&path, kind, file.len(), None));
            if !valid {
                let _ = meta::remove_pair(&path);
            }
            let length = pair_length(&path)?;
            if length == 0 {
                continue;
            }
            total = add_bytes(total, length)?;
            entries.push(Entry {
                modified: payload
                    .and_then(|file| file.modified().ok())
                    .unwrap_or(UNIX_EPOCH),
                length,
                path,
            });
        }
    }
    entries.sort_unstable_by(|a, b| (&a.modified, &a.path).cmp(&(&b.modified, &b.path)));
    for entry in entries {
        if total <= max {
            break;
        }
        // Windows can refuse deletion of in-use files. Charge whichever bytes remain.
        let _ = meta::remove_pair(&entry.path);
        total = add_bytes(total - entry.length, pair_length(&entry.path)?)?;
    }
    if total <= max {
        Ok(())
    } else {
        Err(io::Error::other("preview cache byte budget exhausted"))
    }
}

fn candidates(bucket: &Path, name: &str) -> io::Result<HashMap<PathBuf, CacheKind>> {
    let mut entries = HashMap::new();
    for child in fs::read_dir(bucket)? {
        let child = child?;
        let filename = child.file_name();
        let Some(filename) = filename.to_str() else {
            continue;
        };
        let payload = filename.strip_suffix(".meta").unwrap_or(filename);
        if let Some(kind) = committed_kind(payload, name) {
            entries.insert(bucket.join(payload), kind);
        }
    }
    Ok(entries)
}

fn regular_metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match plain_file(path) {
        Ok(file) => Ok(Some(file)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidData
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn pair_length(path: &Path) -> io::Result<u64> {
    let payload = regular_metadata(path)?.map_or(0, |file| file.len());
    let sidecar = regular_metadata(&meta::sidecar(path))?.map_or(0, |file| file.len());
    add_bytes(payload, sidecar)
}

fn add_bytes(left: u64, right: u64) -> io::Result<u64> {
    left.checked_add(right)
        .ok_or_else(|| io::Error::other("preview cache byte count overflow"))
}

fn is_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|ch| matches!(ch, b'0'..=b'9' | b'a'..=b'f'))
}

fn committed_kind(filename: &str, bucket: &str) -> Option<CacheKind> {
    let (key, extension) = filename.split_once('.')?;
    if key.len() != 64 || !is_hex(key) || !key.ends_with(bucket) {
        return None;
    }
    match extension {
        "mp4" => Some(CacheKind::Mp4),
        "webp" => Some(CacheKind::WebP),
        "json" => Some(CacheKind::Probe),
        _ => None,
    }
}
