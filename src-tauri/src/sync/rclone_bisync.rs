// 职责：仅运行具备双端状态的独立媒体目录交换。
// 输入：配置好的适配器、隔离源、交换配对和取消令牌。
// 输出：非覆盖冲突策略下的 Rclone bisync 或人工审核请求。
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::{private, RcloneStorageProvider};
use crate::{
    cancel::CancelToken,
    media::paths::{is_reparse_point, keys_overlap, path_key},
    sync::{
        provider::ProviderError,
        rclone_paths::{
            check_cancel, inspect_exchange, pin_directory, remote, separate_directory, uuid,
            MEDIA_EXTENSIONS,
        },
        rclone_transfer::ExchangePair,
    },
};

impl RcloneStorageProvider {
    pub fn bisync(
        &self,
        app_data: &Path,
        library_id: &str,
        pair: &ExchangePair,
        mounted_roots: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<(), ProviderError> {
        check_cancel(cancel)?;
        let target = remote(&format!(
            "{}/{}/bisync/{}",
            super::mirror_roots::META,
            uuid(library_id)?,
            uuid(&pair.id)?
        ))?;
        let source = separate_directory(&pair.directory, app_data, mounted_roots)?;
        let _directory_guard = pin_directory(&source)?;
        let root_digest = format!("{:x}", Sha256::digest(self.folder.as_bytes()));
        let workdir = private::workspace(
            &self.private,
            &format!("bisync-{library_id}-{}-{}", pair.id, &root_digest[..16]),
        )?;
        let key = path_key(&source).map_err(|_| ProviderError::InvalidPath)?;
        if keys_overlap(
            &key,
            &path_key(&workdir).map_err(|_| ProviderError::InvalidPath)?,
        ) {
            return Err(ProviderError::InvalidPath);
        }
        inspect_exchange(&source, cancel, true)?;
        let mut has_first = false;
        let mut has_second = false;
        for entry in fs::read_dir(&workdir)? {
            let entry = entry?;
            let metadata = fs::symlink_metadata(entry.path())?;
            if is_reparse_point(&metadata) {
                return Err(ProviderError::BisyncReview);
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(ProviderError::BisyncReview);
            };
            if name.ends_with(".lck") || name.ends_with(".lst-err") {
                return Err(ProviderError::BisyncReview);
            }
            has_first |= name.ends_with(".path1.lst");
            has_second |= name.ends_with(".path2.lst");
        }
        // Never pass --resync or clear a work lock from the idle worker.
        if !has_first || !has_second {
            return Err(ProviderError::BisyncReview);
        }
        let mut args: Vec<OsString> = [
            "bisync".into(),
            source.into_os_string(),
            target.into(),
            "--workdir".into(),
            workdir.into_os_string(),
            "--conflict-resolve".into(),
            "none".into(),
            "--conflict-loser".into(),
            "num".into(),
            "--suffix-keep-extension".into(),
            "--ignore-case".into(),
            "--drive-skip-shortcuts".into(),
            "--drive-skip-gdocs".into(),
        ]
        .into_iter()
        .collect();
        for ext in MEDIA_EXTENSIONS {
            args.extend(["--include".into(), format!("**/*.{ext}").into()]);
        }
        self.root_progress(0, 1);
        self.run(args, self.reported_output(), cancel).map(|_| ())
    }
}
