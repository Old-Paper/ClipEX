// 职责：以创建新条目的方式复制文件和目录，绝不覆盖或移动已有条目。
// 输入：已验证的源、目标目录、导入统计与应用私有目录。
// 输出：成功文件计数、顶层冲突重命名统计和可理解的部分失败提示。
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

#[cfg(all(test, windows))]
mod error_tests;
mod stable;
use super::paths::{contains, invalid, ordinary, source_open_error, validate_name, CheckedPath};
use crate::{
    media::ignore_rules::{is_ignored_name, is_ignored_path},
    models::{ImportDropResult, IpcError},
};
use stable::{copy_stable, target_error};

pub(super) struct CopyContext<'a> {
    pub(super) private: &'a Path,
    pub(super) result: &'a mut ImportDropResult,
}

impl CopyContext<'_> {
    pub(super) fn copy(
        &mut self,
        source: &CheckedPath,
        target: &CheckedPath,
    ) -> Result<(), IpcError> {
        if is_ignored_path(&source.path, source.is_dir) {
            self.result.skipped += 1;
            return Ok(());
        }
        let name = source.path.file_name().ok_or_else(invalid)?;
        let original = target.path.join(name);
        // The canonical source parent catches the same effective path under Windows casing.
        let source_parent = source.path.parent().ok_or_else(invalid)?;
        if crate::media::paths::path_key(source_parent)? == target.key {
            return Err(IpcError::new(
                "import_same_source",
                "源文件和目标相同，已跳过。",
            ));
        }
        if source.is_dir && contains(&source.key, &target.key) {
            return Err(IpcError::new(
                "import_recursive_target",
                "不能将文件夹复制到自身或其子文件夹。",
            ));
        }
        // Use atomic directory/file creation as the conflict check (including aliases on Windows).
        for index in 0..=9999 {
            let path = if index == 0 {
                original.clone()
            } else {
                target.path.join(conflict_name(name, index, source.is_dir)?)
            };
            if source.is_dir {
                match fs::create_dir(&path) {
                    Ok(()) => {
                        self.result.renamed += u32::from(index != 0);
                        let destination = CheckedPath::open(&path, self.private)?;
                        if !destination.is_dir || !contains(&target.key, &destination.key) {
                            return Err(invalid());
                        }
                        return self.tree(source, &destination);
                    }
                    Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                    Err(err) => return Err(target_error(err)),
                }
            } else {
                let mut input = source.open_source_file()?;
                match create_file(&path) {
                    Ok(output) => {
                        self.transfer(&source.path, &mut input, output, &path)?;
                        self.result.renamed += u32::from(index != 0);
                        return Ok(());
                    }
                    Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                    Err(err) => return Err(target_error(err)),
                }
            }
        }
        Err(IpcError::new(
            "import_name_conflict",
            "同名条目过多，无法生成新名称。",
        ))
    }

    fn tree(&mut self, source: &CheckedPath, target: &CheckedPath) -> Result<(), IpcError> {
        // Iterative walk keeps untrusted directory depth off the Rust stack. Each pending
        // destination is strictly new; nested conflicts are errors, not merges into old data.
        let mut pending = vec![(source.path.clone(), target.path.clone())];
        while let Some((from, to)) = pending.pop() {
            if let Err(err) = self.tree_level(&from, &to, source, target, &mut pending) {
                self.skip(&from, err);
            }
        }
        Ok(())
    }

    fn tree_level(
        &mut self,
        from: &Path,
        to: &Path,
        source: &CheckedPath,
        target: &CheckedPath,
        pending: &mut Vec<(PathBuf, PathBuf)>,
    ) -> Result<(), IpcError> {
        let from = CheckedPath::open_source(from, self.private)?;
        let to = CheckedPath::open(to, self.private)?;
        if !from.is_dir
            || !to.is_dir
            || !contains(&source.key, &from.key)
            || !contains(&target.key, &to.key)
        {
            return Err(invalid());
        }
        for entry in fs::read_dir(&from.path).map_err(source_open_error)? {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) => {
                    self.skip(&from.path, source_open_error(err));
                    continue;
                }
            };
            if let Err(err) = self.tree_entry(&entry, &from, &to, &source.path, pending) {
                self.skip(&entry.path(), err);
            }
        }
        Ok(())
    }

    fn tree_entry(
        &mut self,
        entry: &fs::DirEntry,
        from: &CheckedPath,
        to: &CheckedPath,
        source_root: &Path,
        pending: &mut Vec<(PathBuf, PathBuf)>,
    ) -> Result<(), IpcError> {
        let name = entry.file_name();
        validate_name(&name)?;
        let ty = entry.file_type().map_err(source_open_error)?;
        if crate::media::ignore_rules::ignored_entry(&entry.path(), ty.is_dir(), true, source_root)
        {
            self.result.skipped += 1;
            return Ok(());
        }
        // Check before opening to avoid following ordinary reparse entries; CheckedPath
        // then reopens before reads and keeps Windows ancestors pinned through the copy.
        let meta = entry.metadata().map_err(source_open_error)?;
        ordinary(&meta)?;
        if is_ignored_name(&name.to_string_lossy(), meta.is_dir()) {
            self.result.skipped += 1;
            return Ok(());
        }
        let input = CheckedPath::open_source(&entry.path(), self.private)?;
        if is_ignored_path(&input.path, input.is_dir) {
            self.result.skipped += 1;
            return Ok(());
        }
        if !contains(&from.key, &input.key) {
            return Err(invalid());
        }
        let output = to.path.join(name);
        if input.is_dir {
            fs::create_dir(&output).map_err(target_error)?;
            pending.push((input.path.clone(), output));
        } else {
            let mut source_file = input.open_source_file()?;
            self.transfer(
                &input.path,
                &mut source_file,
                create_file(&output).map_err(target_error)?,
                &output,
            )?;
        }
        Ok(())
    }

    fn transfer(
        &mut self,
        source: &Path,
        input: &mut File,
        mut output: File,
        dest: &Path,
    ) -> Result<(), IpcError> {
        if let Err(err) = copy_stable(source, input, &mut output) {
            if !discard_partial(&output) {
                warn(self.result, dest, "复制中断，未能清理不完整文件。");
            }
            return Err(err);
        }
        self.result.copied += 1;
        Ok(())
    }

    pub(super) fn skip(&mut self, path: &Path, err: IpcError) {
        if err.code == "import_source_locked" {
            self.result.locked_sources += 1;
        } else {
            self.result.skipped += 1;
        }
        warn(self.result, path, &err.message);
    }
}

pub(super) fn warn(result: &mut ImportDropResult, path: &Path, message: &str) {
    // Bound IPC output even when an entire recursive subtree is inaccessible.
    match result.warnings.len() {
        0..=18 => result.warnings.push(format!(
            "{}：{message}",
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
        )),
        19 => result.warnings.push("还有其他未显示的导入提示。".into()),
        _ => {}
    }
}

fn create_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_GENERIC_WRITE, FILE_SHARE_READ,
        };
        options
            .access_mode(FILE_GENERIC_WRITE | DELETE)
            .share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

#[cfg(windows)]
fn discard_partial(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
    };
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the owned File is alive and info is a valid FILE_DISPOSITION_INFO.
    unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        ) != 0
    }
}

#[cfg(not(windows))]
fn discard_partial(_: &File) -> bool {
    false // Never unlink a potentially replaced path.
}

fn conflict_name(name: &OsStr, index: u32, is_dir: bool) -> Result<String, IpcError> {
    let name = name.to_str().ok_or_else(invalid)?;
    if !is_dir {
        let path = Path::new(name);
        if let (Some(stem), Some(ext)) = (path.file_stem(), path.extension()) {
            return Ok(format!(
                "{} ({index}).{}",
                stem.to_string_lossy(),
                ext.to_string_lossy()
            ));
        }
    }
    Ok(format!("{name} ({index})"))
}
