// 职责：从已固定的挂载根复制历史 SQLite 家族，仅读取临时副本。
// 输入：挂载根内固定的 .bf 目录、系统 TEMP 和一次导入工作。
// 输出：已清理临时目录的解析结果，或不泄露本机路径的错误。
use std::{fs, io, path::Path};

use rusqlite::{Connection, OpenFlags};
use uuid::Uuid;

use super::{source, Library};
use crate::{media::paths::is_reparse_point, models::IpcError};

const FILES: [&str; 3] = ["billfish.db", "billfish.db-wal", "billfish.db-shm"];

pub(super) fn read(root: &crate::folders::paths::PinnedDir) -> Result<Library, IpcError> {
    let mut root = root.clone();
    let path = root.path.join(".bf");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(not_found()),
        Err(_) => return Err(source_io()),
        Ok(_) => root.child(".bf", true).map_err(|_| source_io())?,
    }
    let mut slots = Vec::with_capacity(FILES.len());
    for (i, name) in FILES.iter().enumerate() {
        let path = root.path.join(name);
        let file = match open_source(&path) {
            Ok(file) => {
                let meta = file.metadata().map_err(|_| source_io())?;
                if !meta.is_file() || is_reparse_point(&meta) {
                    return Err(source_io());
                }
                Some((file, meta.len(), meta.modified().map_err(|_| source_io())?))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && i == 0 => return Err(not_found()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return Err(source_io()),
        };
        slots.push(file);
    }
    let tmp = tempfile::Builder::new()
        .prefix(&format!("clipex_bf_{}", Uuid::new_v4()))
        .rand_bytes(0)
        .tempdir_in(std::env::temp_dir())
        .map_err(|_| snapshot_io())?;
    let result = (|| {
        for (name, entry) in FILES.iter().zip(&mut slots) {
            if let Some((file, _, _)) = entry {
                let mut out =
                    fs::File::create_new(tmp.path().join(name)).map_err(|_| snapshot_io())?;
                io::copy(file, &mut out).map_err(|_| snapshot_io())?;
            }
        }
        // The original is never opened by SQLite. Fail rather than knowingly use a torn copy.
        for (name, entry) in FILES.iter().zip(&slots) {
            if let Some((file, len, modified)) = entry {
                let meta = file.metadata().map_err(|_| source_io())?;
                if (meta.len(), meta.modified().map_err(|_| source_io())?) != (*len, *modified) {
                    return Err(changed());
                }
            } else {
                match fs::symlink_metadata(root.path.join(name)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    _ => return Err(changed()),
                }
            }
        }
        let conn = Connection::open_with_flags(
            tmp.path().join(FILES[0]),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| invalid_db())?;
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")
            .map_err(|_| invalid_db())?;
        source::parse(&conn).map_err(|_| invalid_db())
    })();
    tmp.close().map_err(|_| {
        IpcError::new(
            "billfish_temp_cleanup",
            "无法清理 Billfish 导入的临时副本。",
        )
    })?;
    result
}

#[cfg(windows)]
fn open_source(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
    // Deny new writers/deletes while copying DB and sidecars without touching SQLite locks.
    // An active writer may require closing Billfish first; never downgrade to a racy copy.
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(windows))]
fn open_source(path: &Path) -> io::Result<fs::File> {
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    fs::File::open(path)
}

fn not_found() -> IpcError {
    IpcError::new(
        "billfish_not_found",
        "所选挂载根中没有找到 Billfish 数据库。",
    )
}

fn source_io() -> IpcError {
    IpcError::new(
        "billfish_source_io",
        "无法安全读取 Billfish 数据库，请先关闭 Billfish 后重试。",
    )
}

fn snapshot_io() -> IpcError {
    IpcError::new(
        "billfish_temp_io",
        "无法建立 Billfish 导入的临时副本，请检查临时空间和权限。",
    )
}

fn invalid_db() -> IpcError {
    IpcError::new(
        "billfish_invalid_db",
        "Billfish 数据库无法读取或版本不支持，请关闭 Billfish 后重试。",
    )
}

fn changed() -> IpcError {
    IpcError::new(
        "billfish_source_changed",
        "Billfish 数据库在复制时发生变化，请关闭 Billfish 后重试。",
    )
}
