// 职责：持久化完整落选版本，并枚举安全可显示的冲突标识。
// 输入：私有冲突目录、已验证的库身份和失败竞争记录。
// 输出：不可变冲突 JSON 与不含本机绝对路径的索引。
use std::{
    fs::{self, DirEntry},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::models::SyncConflictInfo;

use super::{
    portable::MAX_SAFE_INT,
    record::{valid_hash, Record},
    valid_id, MergeError,
};

#[derive(Serialize)]
struct Archived<T> {
    schema_version: u32,
    library_id: String,
    data_sha256: String,
    record: T,
}

pub(super) fn archive(root: &Path, library: &str, loser: &Record) -> Result<(), MergeError> {
    create_root(root)?;
    let directory = [library, &loser.row.device_id, &loser.hash]
        .into_iter()
        .try_fold(root.to_owned(), |base, part| private_child(&base, part))?;
    let name = format!(
        "{}_{}_{}.json",
        loser.row.updated_at,
        loser.kind().name(),
        loser.row.asset_id
    );
    let target = directory.join(name);
    let bytes = serde_json::to_vec(&Archived {
        schema_version: 1,
        library_id: library.to_owned(),
        data_sha256: loser.hash.clone(),
        record: loser.value(&loser.data),
    })?;
    let mut temp = tempfile::NamedTempFile::new_in(&directory)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    match publish(temp, &target) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(&target)?;
            if is_link(&meta) || !meta.is_file() {
                return Err(MergeError::Invalid("invalid pre-existing conflict archive"));
            }
            let file = fs::File::open(&target)?;
            let mut existing = Vec::new();
            file.take(bytes.len() as u64 + 1)
                .read_to_end(&mut existing)?;
            if bytes != existing {
                return Err(MergeError::Invalid("existing conflict archive differs"));
            }
        }
        result => result?,
    }
    #[cfg(unix)]
    for dir in directory
        .ancestors()
        .take(5)
        .filter(|p| !p.as_os_str().is_empty())
    {
        fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn create_root(root: &Path) -> io::Result<()> {
    if !root.exists() {
        fs::create_dir_all(root)?;
    }
    require_real_dir(root)
}

fn private_child(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
        result => result?,
    }
    require_real_dir(&path)?;
    Ok(path)
}

fn require_real_dir(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() && !is_link(&meta) {
        Ok(())
    } else {
        Err(io::Error::other(
            "conflict directory is not a real directory",
        ))
    }
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        (meta.file_attributes() & 0x400) != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

#[cfg(windows)]
pub(super) fn publish(temp: tempfile::NamedTempFile, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};

    let temp = temp.into_temp_path();
    let source = fs::canonicalize(&temp)?;
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("missing output name"))?;
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let target = fs::canonicalize(parent)?.join(name);
    let source: Vec<u16> = source.as_os_str().encode_wide().chain([0]).collect();
    let target: Vec<u16> = target.as_os_str().encode_wide().chain([0]).collect();
    if source[..source.len() - 1].contains(&0) || target[..target.len() - 1].contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in output path",
        ));
    }
    // Same-directory rename; never replace an existing immutable object.
    let moved = unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if moved != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
pub(super) fn publish(temp: tempfile::NamedTempFile, target: &Path) -> io::Result<()> {
    temp.persist_noclobber(target)
        .map_err(|error| error.error)?;
    #[cfg(unix)]
    fs::File::open(
        target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?
    .sync_all()?;
    Ok(())
}

pub fn list_sync_conflicts(root: &Path) -> Result<Vec<SyncConflictInfo>, MergeError> {
    match require_real_dir(root) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    }
    let mut conflicts = Vec::new();
    for (library, lib_path) in child_directories(root, |x| valid_id(x).is_ok())? {
        for (device, device_path) in child_directories(&lib_path, |x| valid_id(x).is_ok())? {
            for (digest, digest_path) in child_directories(&device_path, valid_hash)? {
                for entry in fs::read_dir(digest_path)? {
                    let entry = entry?;
                    let meta = fs::symlink_metadata(entry.path())?;
                    if !meta.is_file() || is_link(&meta) {
                        continue;
                    }
                    let name = entry.file_name();
                    if let Some((name, timestamp, entity, id)) = name.to_str().and_then(parse_name)
                    {
                        conflicts.push(SyncConflictInfo {
                            filename: format!("{library}/{device}/{digest}/{name}"),
                            timestamp,
                            entity_type: entity.to_owned(),
                            asset_id: id.to_owned(),
                        });
                    }
                }
            }
        }
    }
    conflicts.sort_unstable_by(|a, b| (b.timestamp, &a.filename).cmp(&(a.timestamp, &b.filename)));
    Ok(conflicts)
}

fn child_directories(
    dir: &Path,
    valid: impl Fn(&str) -> bool,
) -> io::Result<Vec<(String, PathBuf)>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry: DirEntry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|x| valid(x)) else {
            continue;
        };
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() && !is_link(&meta) {
            dirs.push((name.to_owned(), path));
        }
    }
    Ok(dirs)
}

fn parse_name(name: &str) -> Option<(&str, i64, &str, &str)> {
    let (clock, rest) = name.strip_suffix(".json")?.split_once('_')?;
    let (entity, id) = rest.split_once('_')?;
    let timestamp = clock.parse::<i64>().ok()?;
    ((0..=MAX_SAFE_INT).contains(&timestamp)
        && timestamp.to_string() == clock
        && matches!(entity, "asset" | "note" | "labels")
        && valid_id(id).is_ok())
    .then_some((name, timestamp, entity, id))
}
