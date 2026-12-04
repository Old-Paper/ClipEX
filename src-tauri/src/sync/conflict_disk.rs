// 职责：固定冲突候选与目的路径，验证内容并安全发布或退役单个文件。
// 输入：已经隔离的目录、安全的相对媒体路径和预期 SHA-256。
// 输出：不覆盖旧文件的媒体副本，以及不跟随链接的精确删除。
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use crate::sync::{rclone_paths::check_cancel, ProviderError};
use crate::{cancel::CancelToken, folders::paths::PinnedDir, media::paths::is_reparse_point};

pub(super) struct Target {
    pub(super) path: PathBuf,
    _parent: PinnedDir,
}

pub(super) fn target(root: &Path, relative: &str, create: bool) -> Result<Target, ProviderError> {
    walk_target(root, relative, create)?.ok_or(ProviderError::InvalidPath)
}

pub(super) fn native_listing(root: &Path, name: &str) -> Result<Target, ProviderError> {
    // A native Rclone listing leaf derives from both complete endpoint paths, not a media name.
    if !(name.ends_with(".path1.lst") || name.ends_with(".path2.lst"))
        || name.encode_utf16().count() > 255
        || name
            .chars()
            .any(|ch| ch.is_control() || "\\/:*?\"<>|".contains(ch))
    {
        return Err(ProviderError::BisyncReview);
    }
    let parent = PinnedDir::existing(root).map_err(|_| ProviderError::InvalidPath)?;
    Ok(Target {
        path: parent.path.join(name),
        _parent: parent,
    })
}

pub(super) fn existing_parent(
    root: &Path,
    relative: &str,
) -> Result<Option<Target>, ProviderError> {
    walk_target(root, relative, false)
}

fn walk_target(root: &Path, relative: &str, create: bool) -> Result<Option<Target>, ProviderError> {
    if !super::relative(relative) {
        return Err(ProviderError::InvalidPath);
    }
    let mut parent = PinnedDir::existing(root).map_err(|_| ProviderError::InvalidPath)?;
    for part in super::parent(relative)
        .split('/')
        .filter(|part| !part.is_empty())
    {
        let next = parent.path.join(part);
        if create {
            match fs::create_dir(&next) {
                Ok(()) => (),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => (),
                Err(err) => return Err(err.into()),
            }
        } else {
            match fs::symlink_metadata(&next) {
                Ok(_) => (),
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(err) => return Err(err.into()),
            }
        }
        parent
            .child(part, false)
            .map_err(|_| ProviderError::InvalidPath)?;
    }
    Ok(Some(Target {
        path: parent.path.join(super::leaf(relative)),
        _parent: parent,
    }))
}

impl Target {
    pub(super) fn hash(&self, cancel: &CancelToken) -> Result<Option<String>, ProviderError> {
        self.open(false)?
            .map(|mut file| digest(&mut file, None, cancel))
            .transpose()
    }

    pub(super) fn open(&self, delete: bool) -> Result<Option<File>, ProviderError> {
        let metadata = match fs::symlink_metadata(&self.path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        if !metadata.is_file() || is_reparse_point(&metadata) {
            return Err(ProviderError::InvalidPath);
        }
        let mut open = File::options();
        open.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::{
                Foundation::GENERIC_READ,
                Storage::FileSystem::{DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ},
            };
            open.share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            if delete {
                open.access_mode(GENERIC_READ | DELETE);
            }
        }
        #[cfg(unix)]
        let _ = delete;
        let file = open.open(&self.path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || is_reparse_point(&metadata) || links(&file)? != 1 {
            return Err(ProviderError::InvalidPath);
        }
        Ok(Some(file))
    }

    pub(super) fn publish(
        &self,
        source: &Target,
        expected: &str,
        cancel: &CancelToken,
    ) -> Result<(), ProviderError> {
        match self.hash(cancel)? {
            Some(digest) if digest == expected => return Ok(()),
            Some(_) => return Err(ProviderError::Integrity),
            None => (),
        }
        let temp = self.stage(source, expected, cancel)?;
        self.install(temp)
    }

    pub(super) fn replace_verified(
        &self,
        source: &Target,
        previous: &str,
        expected: &str,
        cancel: &CancelToken,
    ) -> Result<(), ProviderError> {
        // Finish reading and syncing the winner before removing the verified loser.
        // The final no-clobber rename must not be interrupted by a cooperative cancellation.
        let winner = self.stage(source, expected, cancel)?;
        self.retire(previous, cancel)?;
        self.install(winner)
    }

    fn stage(
        &self,
        source: &Target,
        expected: &str,
        cancel: &CancelToken,
    ) -> Result<tempfile::NamedTempFile, ProviderError> {
        let mut input = source.open(false)?.ok_or(ProviderError::Integrity)?;
        let directory = self.path.parent().ok_or(ProviderError::InvalidPath)?;
        let mut temp = tempfile::Builder::new()
            .prefix(".clipex-conflict-")
            .suffix(".part")
            .tempfile_in(directory)?;
        if digest(&mut input, Some(temp.as_file_mut()), cancel)? != expected {
            return Err(ProviderError::Integrity);
        }
        temp.as_file().sync_all()?;
        check_cancel(cancel)?;
        Ok(temp)
    }

    fn install(&self, temp: tempfile::NamedTempFile) -> Result<(), ProviderError> {
        temp.persist_noclobber(&self.path)
            .map_err(|error| ProviderError::from(error.error))?;
        Ok(())
    }

    pub(super) fn retire(&self, expected: &str, cancel: &CancelToken) -> Result<(), ProviderError> {
        let Some(mut handle) = self.open(true)? else {
            return Ok(());
        };
        if digest(&mut handle, None, cancel)? != expected {
            return Err(ProviderError::Integrity);
        }
        check_cancel(cancel)?;
        #[cfg(windows)]
        {
            use std::{mem::size_of, os::windows::io::AsRawHandle};
            use windows_sys::Win32::Storage::FileSystem::{
                FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
            };
            let info = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: the exclusive DELETE handle and disposition structure are valid for this call.
            if unsafe {
                SetFileInformationByHandle(
                    handle.as_raw_handle(),
                    FileDispositionInfo,
                    (&info as *const FILE_DISPOSITION_INFO).cast(),
                    size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
        #[cfg(unix)]
        fs::remove_file(&self.path)?;
        Ok(())
    }
}

pub(in crate::sync) fn digest(
    input: &mut impl Read,
    mut output: Option<&mut File>,
    cancel: &CancelToken,
) -> Result<String, ProviderError> {
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        check_cancel(cancel)?;
        let len = input.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        digest.update(&buffer[..len]);
        if let Some(output) = output.as_mut() {
            output.write_all(&buffer[..len])?;
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[cfg(windows)]
fn links(file: &File) -> Result<u64, ProviderError> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;
    let mut info = MaybeUninit::uninit();
    // SAFETY: live handle and writable structure; the API initializes it on success.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(u64::from(unsafe { info.assume_init() }.nNumberOfLinks))
}

#[cfg(unix)]
fn links(file: &File) -> Result<u64, ProviderError> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink())
}
