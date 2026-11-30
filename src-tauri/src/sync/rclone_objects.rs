// 职责：通过受管侧车列出、读取及上传固定命名空间的对象。
// 输入：经过验证的快照键、暂存文件和取消令牌。
// 输出：有界对象读写或无敏感数据的失败分类。
use std::{
    fs,
    io::{Read, Seek},
    path::Path,
};

use serde::Deserialize;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

use super::{Output, RcloneStorageProvider};
use crate::{
    cancel::CancelToken,
    media::paths::is_reparse_point,
    sync::{
        provider::{ProviderError, RemoteObject, StorageProvider},
        rclone_paths::{
            canonical_directory, check_cancel, reject_hardlinks, remote, validate_upload,
        },
    },
};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listing {
    path: String,
    size: u64,
    mod_time: Option<String>,
}

impl StorageProvider for RcloneStorageProvider {
    fn name(&self) -> &'static str {
        "rclone"
    }

    fn list_objects(
        &self,
        prefix: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<RemoteObject>, ProviderError> {
        let target = remote(prefix)?;
        let output = self.run(
            vec![
                "lsjson".into(),
                "--recursive".into(),
                "--files-only".into(),
                target.into(),
            ],
            Output::Json(Vec::new()),
            cancel,
        );
        let Output::Json(json) = (match output {
            Err(ProviderError::RcloneDirectoryMissing) => return Ok(Vec::new()),
            other => other?,
        }) else {
            return Err(ProviderError::Configuration);
        };
        let rows: Vec<Listing> =
            serde_json::from_slice(&json).map_err(|_| ProviderError::Integrity)?;
        let mut results = Vec::with_capacity(rows.len());
        for row in rows {
            check_cancel(cancel)?;
            let key = format!("{prefix}/{}", row.path);
            remote(&key)?;
            let modified_ms = row
                .mod_time
                .and_then(|raw| OffsetDateTime::parse(&raw, &Rfc3339).ok())
                .and_then(|t| i64::try_from(t.unix_timestamp_nanos().div_euclid(1_000_000)).ok());
            results.push(RemoteObject {
                key,
                size_bytes: row.size,
                modified_ms,
            });
        }
        results.sort_unstable_by(|a, b| a.key.cmp(&b.key));
        if results.windows(2).any(|pair| pair[0].key == pair[1].key) {
            return Err(ProviderError::Integrity);
        }
        Ok(results)
    }

    fn read_object(
        &self,
        key: &str,
        cancel: &CancelToken,
    ) -> Result<Box<dyn Read + Send>, ProviderError> {
        self.read_object_bounded(key, 16 * 1024 * 1024, cancel)
    }

    fn read_object_bounded(
        &self,
        key: &str,
        max_bytes: u64,
        cancel: &CancelToken,
    ) -> Result<Box<dyn Read + Send>, ProviderError> {
        let target = remote(key)?;
        check_cancel(cancel)?;
        let file = tempfile::tempfile_in(&self.private)?;
        let Output::File { mut file, .. } = self.run(
            vec!["cat".into(), target.into()],
            Output::File {
                file,
                remaining: max_bytes,
            },
            cancel,
        )?
        else {
            return Err(ProviderError::Configuration);
        };
        file.rewind()?;
        Ok(Box::new(file))
    }

    fn upload_object(
        &self,
        local: &Path,
        key: &str,
        cancel: &CancelToken,
    ) -> Result<RemoteObject, ProviderError> {
        let target = remote(key)?;
        validate_upload(local, key)?;
        let file = local.file_name().ok_or(ProviderError::InvalidPath)?;
        let parent = canonical_directory(local.parent().ok_or(ProviderError::InvalidPath)?)?;
        let local = parent.join(file);
        let meta = fs::symlink_metadata(&local)?;
        if !meta.is_file() || is_reparse_point(&meta) {
            return Err(ProviderError::InvalidPath);
        }
        reject_hardlinks(&local)?;
        self.run(
            vec![
                "copyto".into(),
                "--immutable".into(),
                "--checksum".into(),
                local.into_os_string(),
                target.into(),
            ],
            self.reported_output(),
            cancel,
        )?;
        Ok(RemoteObject {
            key: key.into(),
            size_bytes: meta.len(),
            modified_ms: None,
        })
    }

    fn cancel(&self) {
        if let Ok(mut token) = self.active.lock() {
            std::mem::take(&mut *token).cancel();
        }
    }
}
