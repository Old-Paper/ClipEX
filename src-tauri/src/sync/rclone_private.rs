// 职责：创建和核对仅当前用户可访问的 Rclone 工作目录。
// 输入：可信应用数据目录及模块构造的单层子目录名。
// 输出：无链接穿透、具受保护继承 ACL 的工作目录。
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::media::paths::is_reparse_point;

pub(super) fn workspace(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let path = parent.join(name);
    #[cfg(windows)]
    win::ensure_private(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        match fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => (),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => (),
            Err(err) => return Err(err),
        }
        let meta = fs::symlink_metadata(&path)?;
        if is_reparse_point(&meta) || meta.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unsafe sync directory",
            ));
        }
    }
    let meta = fs::symlink_metadata(&path)?;
    if is_reparse_point(&meta) || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe sync directory",
        ));
    }
    fs::canonicalize(path)
}

#[cfg(windows)]
mod win {
    use std::{
        ffi::c_void,
        mem::size_of,
        os::windows::{
            ffi::OsStrExt,
            io::{FromRawHandle, OwnedHandle},
        },
        ptr::{null, null_mut},
    };

    use windows_sys::Win32::{
        Foundation::{LocalFree, HANDLE},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
            },
            GetSecurityDescriptorDacl, GetTokenInformation, TokenUser, DACL_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        },
        Storage::FileSystem::CreateDirectoryW,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    use super::*;

    struct Local(*mut c_void);
    impl Drop for Local {
        fn drop(&mut self) {
            // SAFETY: allocation came from a documented LocalFree-returning API.
            unsafe {
                LocalFree(self.0);
            }
        }
    }

    fn sid() -> io::Result<String> {
        // SAFETY: OpenProcessToken writes to a live output slot; wrap ownership immediately.
        unsafe {
            let mut raw: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 {
                return Err(io::Error::last_os_error());
            }
            let _owned = OwnedHandle::from_raw_handle(raw);
            let mut len = 0;
            GetTokenInformation(raw, TokenUser, null_mut(), 0, &mut len);
            if len < size_of::<TOKEN_USER>() as u32 {
                return Err(io::Error::last_os_error());
            }
            let mut info = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
            if GetTokenInformation(raw, TokenUser, info.as_mut_ptr().cast(), len, &mut len) == 0 {
                return Err(io::Error::last_os_error());
            }
            let token = &*info.as_ptr().cast::<TOKEN_USER>();
            let mut text = null_mut();
            if ConvertSidToStringSidW(token.User.Sid, &mut text) == 0 {
                return Err(io::Error::last_os_error());
            }
            let _text = Local(text.cast());
            let count = (0..).take_while(|&offset| *text.add(offset) != 0).count();
            String::from_utf16(std::slice::from_raw_parts(text, count)).map_err(io::Error::other)
        }
    }

    pub(super) fn ensure_private(path: &Path) -> io::Result<()> {
        let sddl: Vec<u16> = format!("D:P(A;OICI;FA;;;{})", sid()?)
            .encode_utf16()
            .chain([0])
            .collect();
        let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: all pointers are to live storage; Local owns the allocated descriptor.
        unsafe {
            let mut raw = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut raw,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let sd = Local(raw);
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0,
                bInheritHandle: 0,
            };
            if CreateDirectoryW(path_wide.as_ptr(), &attrs) != 0 {
                return Ok(());
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::AlreadyExists {
                return Err(err);
            }
            let meta = fs::symlink_metadata(path)?;
            if !meta.is_dir() || is_reparse_point(&meta) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "unsafe sync directory",
                ));
            }
            // Reapply the protected ACL before creating sessions under an existing directory.
            let (mut present, mut dacl, mut defaulted) = (0, null_mut(), 0);
            if GetSecurityDescriptorDacl(sd.0, &mut present, &mut dacl, &mut defaulted) == 0
                || present == 0
                || dacl.is_null()
            {
                return Err(io::Error::last_os_error());
            }
            let result = SetNamedSecurityInfoW(
                path_wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                dacl,
                null(),
            );
            if result != 0 {
                return Err(io::Error::from_raw_os_error(result as i32));
            }
        }
        Ok(())
    }
}
