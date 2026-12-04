// 职责：读取绑定交换对的 Rclone 媒体清单，核验处置涉及的准确文件。
// 输入：交换 UUID、端点路径、远端相对路径及取消令牌。
// 输出：无重复的媒体清单与有界读取的 SHA-256。
use std::{
    collections::{BTreeMap, HashSet},
    ffi::{OsStr, OsString},
    io::{Seek, SeekFrom},
    path::Path,
};

use serde::Deserialize;

use crate::{
    cancel::CancelToken,
    sync::{conflict_media, rclone_paths as paths, ProviderError},
};

use super::{mirror_roots::META, Output, RcloneStorageProvider};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Row {
    path: String,
    size: u64,
    #[serde(default)]
    hashes: BTreeMap<String, String>,
}

pub(in crate::sync) type Inventory = BTreeMap<String, Entry>;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::sync) struct Entry {
    pub(in crate::sync) size: u64,
    pub(in crate::sync) md5: Option<String>,
}

pub(in crate::sync) fn canonical_md5(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl RcloneStorageProvider {
    pub(in crate::sync) fn conflict_private(&self) -> (&Path, &str) {
        (&self.private, &self.folder)
    }

    pub(in crate::sync) fn conflict_remote_inventory(
        &self,
        library: &str,
        pair: &str,
        hash: bool,
        cancel: &CancelToken,
    ) -> Result<Inventory, ProviderError> {
        self.conflict_inventory(OsStr::new(&target(library, pair)?), hash, cancel)
    }

    pub(in crate::sync) fn conflict_local_inventory(
        &self,
        directory: &Path,
        cancel: &CancelToken,
    ) -> Result<Inventory, ProviderError> {
        let _guard = paths::pin_directory(directory)?;
        paths::inspect_exchange(directory, cancel, true)?;
        self.conflict_inventory(directory.as_os_str(), true, cancel)
    }

    fn conflict_inventory(
        &self,
        endpoint: &OsStr,
        hash: bool,
        cancel: &CancelToken,
    ) -> Result<Inventory, ProviderError> {
        let mut arguments = vec![OsString::from("lsjson"), endpoint.to_os_string()];
        arguments.extend(
            [
                "--recursive",
                "--files-only",
                "--drive-skip-shortcuts",
                "--drive-skip-gdocs",
            ]
            .map(OsString::from),
        );
        if hash {
            arguments.extend(["--hash", "--hash-type", "md5"].map(OsString::from));
        }
        let Output::Json(json) = self.run(arguments, Output::Json(Vec::new()), cancel)? else {
            return Err(ProviderError::Integrity);
        };
        let rows: Vec<Row> = serde_json::from_slice(&json).map_err(|_| ProviderError::Integrity)?;
        let mut listing = Inventory::new();
        let mut insensitive = HashSet::new();
        for row in rows {
            paths::check_cancel(cancel)?;
            if !paths::is_media(Path::new(&row.path)) {
                continue;
            }
            if !insensitive.insert(row.path.to_lowercase()) {
                return Err(ProviderError::Integrity);
            }
            let md5 = row
                .hashes
                .get("md5")
                .filter(|digest| canonical_md5(digest))
                .cloned();
            if hash && md5.is_none() {
                return Err(ProviderError::BisyncReview);
            }
            listing.insert(
                row.path,
                Entry {
                    size: row.size,
                    md5,
                },
            );
        }
        Ok(listing)
    }

    pub(in crate::sync) fn conflict_remote_hash(
        &self,
        library: &str,
        pair: &str,
        path: &str,
        size: u64,
        cancel: &CancelToken,
    ) -> Result<String, ProviderError> {
        if !conflict_media::relative(path) || !paths::is_media(Path::new(path)) {
            return Err(ProviderError::InvalidPath);
        }
        let key = format!("{}/{path}", target(library, pair)?);
        let file = tempfile::tempfile_in(&self.private)?;
        let result = self.run(
            ["cat", &key, "--drive-skip-shortcuts", "--drive-skip-gdocs"]
                .into_iter()
                .map(Into::into)
                .collect(),
            Output::File {
                file,
                remaining: size,
            },
            cancel,
        )?;
        let Output::File {
            mut file,
            remaining: 0,
        } = result
        else {
            return Err(ProviderError::Integrity);
        };
        file.seek(SeekFrom::Start(0))?;
        conflict_media::disk::digest(&mut file, None, cancel)
    }
}

fn target(library: &str, pair: &str) -> Result<String, ProviderError> {
    paths::remote(&format!(
        "{META}/{}/bisync/{}",
        paths::uuid(library)?,
        paths::uuid(pair)?
    ))
}
