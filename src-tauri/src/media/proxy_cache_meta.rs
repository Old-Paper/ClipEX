// 职责：编解码、验证并原子写入媒体预览的持久元数据。
// 输入：预览签名、实际字节数、文件戳及生成版本。
// 输出：限长的私有 JSON 旁车及可校验的缓存对。
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::{disk, invalid_entry, CacheKind, ProxyKey, GENERATOR_VERSION};
use serde::{Deserialize, Serialize};

pub(super) const MAX_META_BYTES: u64 = 192;

#[derive(Deserialize, Serialize)]
struct EntryMeta {
    mime: String,
    byte_size: u64,
    source: SourceMeta,
    generator_version: u32,
}

#[derive(Deserialize, Serialize)]
struct SourceMeta {
    file_size: u64,
    mtime_ms: i64,
}

pub(super) fn sidecar(payload: &Path) -> PathBuf {
    let mut path = payload.as_os_str().to_owned();
    path.push(".meta");
    path.into()
}

pub(super) fn valid(payload: &Path, kind: CacheKind, bytes: u64, key: Option<&ProxyKey>) -> bool {
    let result = (|| -> io::Result<bool> {
        let sidecar = sidecar(payload);
        if disk::plain_file(&sidecar)?.len() > MAX_META_BYTES {
            return Err(invalid_entry());
        }
        let mut data = Vec::new();
        File::open(sidecar)?
            .take(MAX_META_BYTES + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX_META_BYTES {
            return Err(invalid_entry());
        }
        let meta: EntryMeta = serde_json::from_slice(&data)?;
        let current = key.is_none_or(|key| {
            meta.source.file_size == key.source.file_size
                && meta.source.mtime_ms == key.source.mtime_ms
        });
        Ok(meta.byte_size == bytes
            && meta.mime == kind.mime()
            && meta.generator_version == GENERATOR_VERSION
            && current
            && disk::valid_entry(payload, kind, bytes)?)
    })();
    result.unwrap_or(false)
}

pub(super) fn encode(key: &ProxyKey, bytes: u64) -> io::Result<Vec<u8>> {
    let meta = EntryMeta {
        mime: key.kind.mime().into(),
        byte_size: bytes,
        source: SourceMeta {
            file_size: key.source.file_size,
            mtime_ms: key.source.mtime_ms,
        },
        generator_version: GENERATOR_VERSION,
    };
    let data = serde_json::to_vec(&meta)?;
    if data.len() as u64 > MAX_META_BYTES {
        return Err(invalid_entry());
    }
    Ok(data)
}

pub(super) fn remove_pair(payload: &Path) -> io::Result<()> {
    remove(payload)?;
    remove(&sidecar(payload))
}

pub(super) fn remove(path: &Path) -> io::Result<()> {
    match disk::plain_file(path) {
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
