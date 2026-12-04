// 职责：仅运行具备双端状态的独立媒体目录交换。
// 输入：配置好的适配器、隔离源、交换配对和取消令牌。
// 输出：常规双向传输，或经明确授权后发布初始化和恢复状态。
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::{command::Output, private, RcloneStorageProvider};
use crate::{
    cancel::CancelToken,
    media::paths::{is_reparse_point, keys_overlap, path_key},
    models::BisyncState,
    sync::{
        conflict_media,
        provider::ProviderError,
        rclone_paths::{
            canonical_directory, check_cancel, inspect_exchange, pin_directory, remote,
            separate_directory, uuid, MEDIA_EXTENSIONS,
        },
        rclone_transfer::ExchangePair,
    },
};

#[path = "rclone_bisync_state.rs"]
mod state;
pub(in crate::sync) use state::Health;

#[derive(Debug)]
pub(in crate::sync) struct Scope {
    pub(in crate::sync) source: PathBuf,
    workdir: PathBuf,
    target: String,
    binding: String,
}

impl Scope {
    pub(in crate::sync) fn new(
        app_data: &Path,
        private: &Path,
        folder: &str,
        library: &str,
        pair: &ExchangePair,
        mounted: &[PathBuf],
    ) -> Result<Self, ProviderError> {
        let target = remote(&format!(
            "{}/{}/bisync/{}",
            super::mirror_roots::META,
            uuid(library)?,
            uuid(&pair.id)?,
        ))?;
        let source = separate_directory(&pair.directory, app_data, mounted)?;
        let key = path_key(&source).map_err(|_| ProviderError::InvalidPath)?;
        let digest = format!("{:x}", Sha256::digest(format!("{folder}\0{key}")));
        let workdir = private.join(format!("bisync-{library}-{}-{}", pair.id, &digest[..16]));
        let work_key = path_key(&workdir).map_err(|_| ProviderError::InvalidPath)?;
        if keys_overlap(&key, &work_key) {
            return Err(ProviderError::InvalidPath);
        }
        let binding = format!("{work_key}\0{key}\0{target}");
        Ok(Self {
            source,
            workdir,
            target,
            binding,
        })
    }

    pub(in crate::sync) fn state(&self) -> Result<state::Health, ProviderError> {
        let parent = self.workdir.parent().ok_or(ProviderError::InvalidPath)?;
        // Validate every existing ancestor when the private directory does not exist yet.
        for candidate in parent.ancestors() {
            match fs::symlink_metadata(candidate) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err.into()),
                Ok(meta) if is_reparse_point(&meta) || !meta.is_dir() => {
                    return Ok(Health::unsafe_workspace());
                }
                Ok(_) => {
                    canonical_directory(candidate)?;
                    break;
                }
            }
        }
        state::inspect(&self.workdir, &self.binding)
    }
}

impl RcloneStorageProvider {
    pub(in crate::sync) fn bisync_scope(
        &self,
        app_data: &Path,
        library: &str,
        pair: &ExchangePair,
        mounted: &[PathBuf],
    ) -> Result<Scope, ProviderError> {
        Scope::new(
            app_data,
            &self.private,
            &self.folder,
            library,
            pair,
            mounted,
        )
    }

    pub(in crate::sync) fn bisync_workdir(
        &self,
        app_data: &Path,
        library: &str,
        pair: &ExchangePair,
        mounted: &[PathBuf],
    ) -> Result<PathBuf, ProviderError> {
        let scope = self.bisync_scope(app_data, library, pair, mounted)?;
        scope.state()?.require_ready()?;
        Ok(scope.workdir)
    }

    pub fn bisync(
        &self,
        app_data: &Path,
        library: &str,
        pair: &ExchangePair,
        mounted: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<(), ProviderError> {
        check_cancel(cancel)?;
        let scope = self.bisync_scope(app_data, library, pair, mounted)?;
        scope.state()?.require_ready()?;
        let _source_guard = pin_directory(&scope.source)?;
        let _state_guard = pin_directory(&scope.workdir)?;
        inspect_exchange(&scope.source, cancel, true)?;
        let before = conflict_media::before(&scope.source, cancel)?;
        self.root_progress(0, 1);
        if let Err(error) = self.run(args(&scope, &scope.workdir), self.reported_output(), cancel) {
            if !matches!(error, ProviderError::Cancelled)
                && scope.state()?.state != BisyncState::Ready
            {
                return Err(ProviderError::BisyncNeedsRecovery);
            }
            return Err(error);
        }
        // The private seal is atomically replaced; Win32 disallows this with
        // the no-share directory handles open.
        drop((_source_guard, _state_guard));
        state::seal(&scope.workdir, &scope.binding)?;
        let _source_guard = pin_directory(&scope.source)?;
        conflict_media::after(
            before,
            &scope.source,
            library,
            &pair.id,
            &self.folder,
            &self.private,
            cancel,
        )
    }

    pub(in crate::sync) fn prepare_bisync_scope(
        &self,
        scope: &Scope,
        expected: BisyncState,
        fingerprint: &str,
        cancel: &CancelToken,
    ) -> Result<(), ProviderError> {
        check_cancel(cancel)?;
        let current = scope.state()?;
        if current.state != expected || current.fingerprint != fingerprint {
            return Err(ProviderError::BisyncConfirmationStale);
        }
        let _source_guard = pin_directory(&scope.source)?;
        let _private_guard = pin_directory(&self.private)?;
        inspect_exchange(&scope.source, cancel, true)?;
        // Bisync insists that both roots already exist even during a dry-run.
        self.run(
            vec!["mkdir".into(), scope.target.clone().into()],
            Output::Ignore,
            cancel,
        )?;
        // Both attempts run in fresh private directories. Never unlink a native lock
        // or error listing, and retain the previous workspace as a private archive.
        let stage = tempfile::Builder::new()
            .prefix("bisync-preparation-")
            .tempdir_in(&self.private)?;
        let dry = private::workspace(stage.path(), "dry")?;
        let live = private::workspace(stage.path(), "live")?;
        let mut preview = preparation_args(scope, &dry);
        preview.push("--dry-run".into());
        self.run(preview, Output::Ignore, cancel)
            .map_err(preparation_error)?;
        check_cancel(cancel)?;
        if scope.state()? != current {
            return Err(ProviderError::BisyncConfirmationStale);
        }
        self.root_progress(0, 1);
        self.run(
            preparation_args(scope, &live),
            self.reported_output(),
            cancel,
        )
        .map_err(preparation_error)?;
        check_cancel(cancel)?;
        state::seal(&live, &scope.binding)?;
        if scope.state()? != current {
            return Err(ProviderError::BisyncConfirmationStale);
        }
        // No deletion or recursive cleanup of existing state, including failure rollback.
        let backup = private::workspace(
            &self.private,
            &format!("bisync-archive-{}", uuid::Uuid::new_v4()),
        )?;
        // Win32 directory rename needs access incompatible with the no-share pins.
        drop((_source_guard, _private_guard));
        if scope.state()? != current {
            return Err(ProviderError::BisyncConfirmationStale);
        }
        state::publish(&live, &scope.workdir, &backup)
    }
}

fn args(scope: &Scope, workdir: &Path) -> Vec<OsString> {
    let mut args = vec![
        "bisync".into(),
        scope.source.as_os_str().to_owned(),
        scope.target.clone().into(),
        "--workdir".into(),
        workdir.as_os_str().to_owned(),
        "--conflict-resolve".into(),
        "none".into(),
        "--conflict-loser".into(),
        "num".into(),
        "--conflict-suffix".into(),
        "clipex-conflict-local,clipex-conflict-remote".into(),
        "--suffix-keep-extension".into(),
        "--compare".into(),
        "size,checksum".into(),
        "--ignore-case".into(),
        "--drive-skip-shortcuts".into(),
        "--drive-skip-gdocs".into(),
    ];
    for ext in MEDIA_EXTENSIONS {
        // A bare glob matches each leaf; **/*.ext misses root-level media in Rclone.
        args.extend(["--include".into(), format!("*.{ext}").into()]);
    }
    args
}

fn preparation_args(scope: &Scope, workdir: &Path) -> Vec<OsString> {
    let mut args = args(scope, workdir);
    args.extend(
        [
            "--resync",
            "--immutable",
            "--checksum",
            "--check-first",
            "--no-update-modtime",
        ]
        .map(OsString::from),
    );
    args
}

fn preparation_error(error: ProviderError) -> ProviderError {
    match error {
        // Bisync reports immutable mismatches as a fatal failure (7) upstream.
        ProviderError::RcloneExit(7) => ProviderError::BisyncPreparationBlocked,
        other => other,
    }
}
