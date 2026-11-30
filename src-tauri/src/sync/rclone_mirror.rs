// 职责：运行单向原目录镜像、历史归档及按清单的独立无覆盖恢复。
// 输入：已预检挂载源、当前库、私有目录及可取消的受管侧车。
// 输出：已归档的云端旧版本、可恢复的根清单，或结构化失败。
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use time::{Duration, OffsetDateTime};

use super::{
    mirror_manifest::Manifest,
    mirror_roots::{self, fold, Source, HISTORY},
    Output, RcloneStorageProvider,
};
use crate::{
    cancel::CancelToken,
    sync::{
        provider::ProviderError,
        rclone_paths::{
            check_cancel, inspect_exchange, inspect_tree, pin_directory, reject_hardlinks, remote,
            separate_directory,
        },
    },
};

const EXCLUDES: &[&str] = &[
    "desktop.ini",
    "Thumbs.db",
    ".DS_Store",
    "~$*",
    "*.tmp",
    ".clipex*",
    ".clipex*/**",
    "*.db",
    "*.sqlite",
    "*.sqlite3",
    "*-wal",
    "*-shm",
    "*-journal",
    "oauth_tokens.bin",
];

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Entry {
    pub(super) path: String,
    pub(super) size: i64,
    is_dir: bool,
}

impl RcloneStorageProvider {
    pub(super) fn mirror_listing(
        &self,
        prefix: &str,
        files_only: bool,
        cancel: &CancelToken,
    ) -> Result<Vec<Entry>, ProviderError> {
        let target = if prefix == HISTORY {
            format!("clipex:{HISTORY}")
        } else if prefix.is_empty() {
            "clipex:".into()
        } else {
            remote(prefix)?
        };
        let mut args = vec![
            "lsjson".into(),
            target.into(),
            "--drive-skip-shortcuts".into(),
            "--drive-skip-gdocs".into(),
        ];
        if files_only {
            args.push("--files-only".into());
        }
        match self.run(args, Output::Json(Vec::new()), cancel) {
            Err(ProviderError::RcloneDirectoryMissing) => Ok(Vec::new()),
            Ok(Output::Json(bytes)) => {
                serde_json::from_slice(&bytes).map_err(|_| ProviderError::Integrity)
            }
            Err(err) => Err(err),
            Ok(_) => Err(ProviderError::Configuration),
        }
    }

    pub(in crate::sync) fn backup_mirrors(
        &self,
        library: &str,
        roots: &[Source],
        cancel: &CancelToken,
    ) -> Result<BTreeMap<String, String>, ProviderError> {
        // Acquire every root before any destructive command; source errors never trigger --ignore-errors.
        let mut guards = Vec::with_capacity(roots.len());
        for root in roots {
            check_cancel(cancel)?;
            root.ensure_readable()?;
            guards
                .push(pin_directory(&root.path).map_err(|_| ProviderError::BackupRootUnavailable)?);
            inspect_tree(&root.path, cancel, reject_hardlinks).map_err(|error| match error {
                ProviderError::Io(_) => ProviderError::BackupRootUnavailable,
                other => other,
            })?;
        }
        let occupied = self.mirror_top_level(cancel)?;
        let mut manifest = Manifest::load(self, library, cancel)?;
        let known = manifest.roots.clone();
        for name in known.values() {
            check_remote_dir(&occupied, name)?;
        }
        mirror_roots::assign(roots, &mut manifest.roots, &occupied.into_keys().collect())?;
        if known != manifest.roots {
            for root in roots.iter().filter(|root| !known.contains_key(&root.id)) {
                manifest.reserve(root.id.clone());
            }
            manifest.upload(self, &self.private, cancel)?;
        }
        let stamp = self.history_stamp(cancel)?;
        for (index, root) in roots.iter().enumerate() {
            check_cancel(cancel)?;
            root.ensure_readable()?;
            self.root_progress(index, roots.len());
            let name = &manifest.roots[&root.id];
            let target = format!("clipex:{name}");
            let archive = format!("clipex:{HISTORY}/{stamp}/{name}");
            let mut args = vec![
                "sync".into(),
                root.path.as_os_str().to_owned(),
                target.into(),
                "--track-renames".into(),
                "--track-renames-strategy".into(),
                "hash".into(),
                "--backup-dir".into(),
                archive.into(),
                "--delete-after".into(),
                "--checksum".into(),
            ];
            mirror_flags(&mut args);
            self.run(args, self.reported_output(), cancel)?;
            manifest.complete(&root.id);
        }
        manifest.upload(self, &self.private, cancel)?;
        Ok(roots
            .iter()
            .map(|root| (root.id.clone(), manifest.roots[&root.id].clone()))
            .collect())
    }

    pub(in crate::sync) fn mirror_bindings(
        &self,
        library: &str,
        cancel: &CancelToken,
    ) -> Result<BTreeMap<String, String>, ProviderError> {
        let manifest = Manifest::load(self, library, cancel)?;
        let ready: BTreeSet<_> = manifest.ready().collect();
        Ok(manifest
            .roots
            .iter()
            .filter(|(_, name)| ready.contains(name.as_str()))
            .map(|(id, name)| (id.clone(), name.clone()))
            .collect())
    }

    fn mirror_top_level(
        &self,
        cancel: &CancelToken,
    ) -> Result<BTreeMap<String, Vec<Entry>>, ProviderError> {
        let mut occupied = BTreeMap::<_, Vec<_>>::new();
        for item in self.mirror_listing("", false, cancel)? {
            check_cancel(cancel)?;
            occupied.entry(fold(&item.path)).or_default().push(item);
        }
        check_remote_dir(&occupied, mirror_roots::META)?;
        check_remote_dir(&occupied, HISTORY)?;
        Ok(occupied)
    }

    fn history_stamp(&self, cancel: &CancelToken) -> Result<String, ProviderError> {
        let entries = self.mirror_listing(HISTORY, false, cancel)?;
        let mut time = OffsetDateTime::now_utc();
        for _ in 0..=entries.len() {
            let stamp = format!(
                "{:04}-{:02}-{:02}_{:02}{:02}{:02}",
                time.year(),
                u8::from(time.month()),
                time.day(),
                time.hour(),
                time.minute(),
                time.second()
            );
            if !entries.iter().any(|entry| entry.path == stamp) {
                return Ok(stamp);
            }
            time += Duration::seconds(1);
        }
        Err(ProviderError::MirrorConflict)
    }

    pub(in crate::sync) fn restore_mirrors(
        &self,
        app_data: &Path,
        library: &str,
        destination: &Path,
        mounted: &[PathBuf],
        cancel: &CancelToken,
    ) -> Result<bool, ProviderError> {
        let destination = separate_directory(destination, app_data, mounted)?;
        let _guard = pin_directory(&destination)?;
        let occupied = self.mirror_top_level(cancel)?;
        let manifest = Manifest::load(self, library, cancel)?;
        let names: Vec<_> = manifest.ready().collect();
        for &name in &names {
            check_remote_dir(&occupied, name)?;
            if !occupied.contains_key(&fold(name)) {
                return Err(ProviderError::RcloneDirectoryMissing);
            }
        }
        // Validate all existing destinations before downloading; do not traverse reparse points.
        for &name in &names {
            let path = destination.join(name);
            match fs::symlink_metadata(&path) {
                Ok(_) => {
                    let path = separate_directory(&path, app_data, mounted)?;
                    inspect_exchange(&path, cancel, false)?;
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => (),
                Err(err) => return Err(err.into()),
            }
        }
        for (index, &name) in names.iter().enumerate() {
            check_cancel(cancel)?;
            self.root_progress(index, names.len());
            let path = destination.join(name);
            match fs::create_dir(&path) {
                Ok(()) => (),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => (),
                Err(err) => return Err(err.into()),
            }
            let path = separate_directory(&path, app_data, mounted)?;
            let _guard = pin_directory(&path)?;
            inspect_exchange(&path, cancel, false)?;
            let mut args = vec![
                "copy".into(),
                format!("clipex:{name}").into(),
                path.into_os_string(),
                "--ignore-existing".into(),
            ];
            mirror_flags(&mut args);
            self.run(args, self.reported_output(), cancel)?;
        }
        Ok(!names.is_empty())
    }
}

fn check_remote_dir(
    occupied: &BTreeMap<String, Vec<Entry>>,
    name: &str,
) -> Result<(), ProviderError> {
    if occupied
        .get(&fold(name))
        .is_some_and(|entries| entries.len() != 1 || entries[0].path != name || !entries[0].is_dir)
    {
        return Err(ProviderError::MirrorConflict);
    }
    Ok(())
}

fn mirror_flags(args: &mut Vec<OsString>) {
    args.extend([
        "--ignore-case".into(),
        "--drive-skip-shortcuts".into(),
        "--drive-skip-gdocs".into(),
        "--create-empty-src-dirs".into(),
    ]);
    for pattern in EXCLUDES {
        args.extend(["--exclude".into(), (*pattern).into()]);
    }
}
