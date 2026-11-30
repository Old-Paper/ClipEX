// 职责：在已固定的父级之间按打开的源句柄执行不覆盖重命名。
// 输入：已验证的绝对源和目标路径，以及源类型。
// 输出：同卷重命名或不触碰目标的系统错误。
use super::paths::ignored;
#[cfg(not(windows))]
use super::paths::present;
use std::{fs, io, path::Path};

fn check(meta: fs::Metadata, directory: bool) -> io::Result<()> {
    if ignored(&meta)
        || !(if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        })
    {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular rename source",
        ))
    } else {
        Ok(())
    }
}

#[cfg(windows)]
pub(super) fn open_rename(source: &Path, directory: bool) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let handle = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(source)?;
    check(handle.metadata()?, directory)?;
    Ok(handle)
}

pub(crate) fn rename(source: &Path, target: &Path, directory: bool) -> io::Result<()> {
    #[cfg(windows)]
    {
        let handle = open_rename(source, directory)?;
        rename_handle(&handle, target)
    }
    #[cfg(not(windows))]
    {
        check(fs::symlink_metadata(source)?, directory)?;
        if present(target)? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(source, target)
    }
}

#[cfg(windows)]
pub(crate) fn rename_handle(handle: &fs::File, target: &Path) -> io::Result<()> {
    use std::{
        mem::{offset_of, size_of},
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FileRenameInfo, SetFileInformationByHandle, FILE_RENAME_INFO,
    };
    let wide = target.as_os_str().encode_wide().collect::<Vec<_>>();
    let bytes = wide.len() * size_of::<u16>();
    let len = size_of::<FILE_RENAME_INFO>()
        .max(offset_of!(FILE_RENAME_INFO, FileName) + bytes + size_of::<u16>());
    // Aligned and zeroed: ReplaceIfExists=false, RootDirectory=NULL (absolute destination).
    let mut storage = vec![0usize; len.div_ceil(size_of::<usize>())];
    let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the buffer is initialized, aligned, and its trailing field fits `wide`.
    let result = unsafe {
        (*info).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr(),
            std::ptr::addr_of_mut!((*info).FileName).cast(),
            wide.len(),
        );
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileRenameInfo,
            info.cast(),
            len as u32,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
