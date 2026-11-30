// 职责：约束 MCP 私有文件位置，提供有界读取与同目录原子替换。
// 输入：已打开数据库的应用数据目录和后端固定文件名。
// 输出：普通私有目录下的数据；不跟随文件重解析点，不泄露路径。
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use crate::{media::paths::is_reparse_point, models::IpcError};

pub(crate) const DIR: &str = "mcp-private";

fn err() -> IpcError {
    IpcError::new("mcp_store", "无法安全访问本机 MCP 私有存储。")
}

fn directory(data: &Path, create: bool) -> Result<Option<PathBuf>, IpcError> {
    let meta = fs::symlink_metadata(data).map_err(|_| err())?;
    if !data.is_absolute() || !meta.is_dir() || is_reparse_point(&meta) {
        return Err(err());
    }
    let dir = data.join(DIR);
    if create {
        match fs::create_dir(&dir) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(_) => return Err(err()),
        }
    }
    match fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() && !is_reparse_point(&m) => Ok(Some(dir)),
        Err(e) if !create && e.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(err()),
    }
}

pub(super) fn read(data: &Path, name: &str, max: usize) -> Result<Option<Vec<u8>>, IpcError> {
    let Some(dir) = directory(data, false)? else {
        return Ok(None);
    };
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && !is_reparse_point(&m) => (),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(err()),
    }
    let file = options.open(path).map_err(|_| err())?;
    let meta = file.metadata().map_err(|_| err())?;
    if !meta.is_file() || is_reparse_point(&meta) || meta.len() > max as u64 {
        return Err(err());
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| err())?;
    if bytes.len() > max {
        Err(err())
    } else {
        Ok(Some(bytes))
    }
}

pub(super) fn write(data: &Path, name: &str, bytes: &[u8]) -> Result<(), IpcError> {
    let dir = directory(data, true)?.ok_or_else(err)?;
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && !is_reparse_point(&m) => (),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        _ => return Err(err()),
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| err())?;
    temp.write_all(bytes).map_err(|_| err())?;
    temp.as_file().sync_all().map_err(|_| err())?;
    temp.persist(path).map_err(|_| err())?;
    Ok(())
}
