// 职责：按 fp1 规范采样，核对文件身份及修改时间。
// 输入：原件路径与扫描时的大小、mtime 观测。
// 输出：带 fp1 版本前缀的 SHA-256；不稳定文件返回 IO 错误。
use std::{
    fs::{File, Metadata},
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::Path,
    time::UNIX_EPOCH,
};

const SAMPLE: usize = 64 * 1024;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub size: i64,
    pub mtime: i64,
}

pub(crate) fn created_at(meta: &Metadata) -> Option<i64> {
    let time = meta.created().ok()?;
    let ticks = match time.duration_since(UNIX_EPOCH) {
        Ok(delta) => i128::try_from(delta.as_nanos() / 100).ok()?,
        Err(err) => -i128::try_from(err.duration().as_nanos() / 100).ok()?,
    };
    i64::try_from(ticks).ok()
}

impl Stamp {
    pub fn from_metadata(meta: &Metadata) -> io::Result<Self> {
        let delta = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        Ok(Self {
            size: i64::try_from(meta.len()).map_err(io::Error::other)?,
            mtime: i64::try_from(delta.as_nanos() / 100).map_err(io::Error::other)?,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FileVersion {
    pub stamp: Stamp,
    identity: (u64, u64),
}

pub fn fast_fingerprint(path: &Path) -> io::Result<String> {
    fingerprint(path, Stamp::from_metadata(&path.metadata()?)?).map(|(digest, _)| digest)
}

pub(crate) fn fingerprint(path: &Path, stamp: Stamp) -> io::Result<(String, FileVersion)> {
    fingerprint_pinned(path, &open_original(path)?, stamp)
}

pub(super) fn fingerprint_pinned(
    path: &Path,
    mut reader: &File,
    stamp: Stamp,
) -> io::Result<(String, FileVersion)> {
    let version = file_version(reader)?;
    if version.stamp != stamp {
        return Err(changed());
    }
    let size = u64::try_from(stamp.size).map_err(io::Error::other)?;
    let mut hash = Sha256::new();
    hash.update(b"ClipEX-fp1");
    hash.update(size.to_le_bytes());
    let mut buffer = vec![0; size.min((2 * SAMPLE) as u64) as usize];
    if size <= (2 * SAMPLE) as u64 {
        reader.read_exact(&mut buffer)?;
    } else {
        let (head, tail) = buffer.split_at_mut(SAMPLE);
        reader.read_exact(head)?;
        reader.seek(SeekFrom::End(-(SAMPLE as i64)))?;
        reader.read_exact(tail)?;
    }
    hash.update(buffer);
    reader.seek(SeekFrom::Start(0))?;
    if file_version(reader)? != version || current_version(path)? != version {
        return Err(changed());
    }
    Ok((format!("fp1:{:x}", hash.finalize()), version))
}

pub(crate) fn current_version(path: &Path) -> io::Result<FileVersion> {
    file_version(&open_original(path)?)
}

fn changed() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "File changed during observation")
}

pub(crate) fn open_original(path: &Path) -> io::Result<File> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
    }
    let before = path.symlink_metadata()?;
    if !before.is_file() || super::paths::is_reparse_point(&before) {
        return Err(changed());
    }
    let file = opts.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file()
        || super::paths::is_reparse_point(&opened)
        || file_version(&file)?.stamp != Stamp::from_metadata(&before)?
    {
        return Err(changed());
    }
    Ok(file)
}

pub(crate) fn file_version(file: &File) -> io::Result<FileVersion> {
    let meta = file.metadata()?;
    if !meta.is_file() || super::paths::is_reparse_point(&meta) {
        return Err(changed());
    }
    Ok(FileVersion {
        stamp: Stamp::from_metadata(&meta)?,
        identity: file_identity(file, &meta)?,
    })
}

#[cfg(windows)]
fn file_identity(file: &File, _: &Metadata) -> io::Result<(u64, u64)> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;

    let mut info = MaybeUninit::uninit();
    // SAFETY: the live file handle and writable BY_HANDLE_FILE_INFORMATION out-pointer are valid.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful call initialized the result structure.
    let info = unsafe { info.assume_init() };
    Ok((
        info.dwVolumeSerialNumber.into(),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

#[cfg(unix)]
fn file_identity(_: &File, meta: &Metadata) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Ok((meta.dev(), meta.ino()))
}
