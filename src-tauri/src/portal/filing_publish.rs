// 职责：以唯一的同目录暂存文件承载归档，并保有不覆盖发布的回滚能力。
// 输入：已验证的目标目录与最终位置。
// 输出：可流式写入的临时文件，或仅能回滚本次产物的已发布句柄。
use std::{fs::File, io, path::Path};

use crate::media::fingerprint::{fingerprint, Stamp};

pub(super) struct WritableTemp {
    #[cfg(not(windows))]
    temp: tempfile::NamedTempFile,
    #[cfg(windows)]
    file: PublishedFile,
    #[cfg(windows)]
    path: tempfile::TempPath,
}

impl WritableTemp {
    pub fn new(dir: &Path) -> io::Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(".clipex-portal-");
        #[cfg(windows)]
        {
            use std::fs::OpenOptions;
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                DELETE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            };
            let access = FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE;
            let mut options = OpenOptions::new();
            options
                .access_mode(access)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
            let temp = builder.make_in(dir, |path| options.create_new(true).open(path))?;
            let (file, mut path) = temp.into_parts();
            path.disable_cleanup(true);
            Ok(Self {
                file: PublishedFile { file, remove: true },
                path,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self {
                temp: builder.tempfile_in(dir)?,
            })
        }
    }

    pub fn writable(&mut self) -> &mut File {
        #[cfg(windows)]
        {
            &mut self.file.file
        }
        #[cfg(not(windows))]
        {
            self.temp.as_file_mut()
        }
    }

    pub fn stamp(&self) -> io::Result<Stamp> {
        #[cfg(windows)]
        let file = &self.file.file;
        #[cfg(not(windows))]
        let file = self.temp.as_file();
        Stamp::from_metadata(&file.metadata()?)
    }

    pub fn fingerprint(&self) -> io::Result<String> {
        #[cfg(windows)]
        let path: &Path = self.path.as_ref();
        #[cfg(not(windows))]
        let path = self.temp.path();
        fingerprint(path, self.stamp()?).map(|(value, _)| value)
    }

    pub fn publish(self, path: &Path) -> Result<PublishedFile, (io::Error, Self)> {
        #[cfg(windows)]
        {
            if let Err(err) = rename(&self.file.file, path) {
                return Err((err, self));
            }
            Ok(self.file)
        }
        #[cfg(not(windows))]
        {
            match self.temp.persist_noclobber(path) {
                Ok(file) => Ok(PublishedFile {
                    file,
                    path: path.to_owned(),
                    remove: true,
                }),
                Err(failure) => Err((failure.error, Self { temp: failure.file })),
            }
        }
    }
}

pub(super) struct PublishedFile {
    file: File,
    #[cfg(not(windows))]
    path: std::path::PathBuf,
    remove: bool,
}

impl PublishedFile {
    pub fn keep(&mut self) {
        self.remove = false;
    }
}

impl Drop for PublishedFile {
    fn drop(&mut self) {
        if !self.remove {
            return;
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
            };
            let info = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: the retained regular-file handle grants DELETE; `info` is initialized.
            unsafe {
                SetFileInformationByHandle(
                    self.file.as_raw_handle(),
                    FileDispositionInfo,
                    (&info as *const FILE_DISPOSITION_INFO).cast(),
                    std::mem::size_of_val(&info) as u32,
                );
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let (Ok(opened), Ok(current)) = (self.file.metadata(), self.path.symlink_metadata())
            {
                if (opened.dev(), opened.ino()) == (current.dev(), current.ino()) {
                    let _ = std::fs::remove_file(&self.path);
                }
            }
        }
    }
}

#[cfg(windows)]
fn rename(file: &File, path: &Path) -> io::Result<()> {
    use std::{
        mem::{offset_of, size_of},
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FileRenameInfo, SetFileInformationByHandle, FILE_RENAME_INFO,
    };
    let wide = path.as_os_str().encode_wide().collect::<Vec<_>>();
    let bytes = wide.len() * size_of::<u16>();
    let len = size_of::<FILE_RENAME_INFO>().max(offset_of!(FILE_RENAME_INFO, FileName) + bytes + 2);
    // Aligned and zeroed: no replacement and an absolute destination.
    let mut storage = vec![0usize; len.div_ceil(size_of::<usize>())];
    let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: `storage` is initialized, aligned and its trailing field fits `wide`.
    let result = unsafe {
        (*info).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr(),
            std::ptr::addr_of_mut!((*info).FileName).cast(),
            wide.len(),
        );
        SetFileInformationByHandle(
            file.as_raw_handle(),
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
