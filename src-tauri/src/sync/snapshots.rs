// 职责：用不可变 JSON 与最后上传的提交标记发布、核验及导入快照。
// 输入：同库远端对象、私有暂存目录与本地数据库。
// 输出：经库/设备/快照身份和大小及 SHA-256 核对的元数据操作。
use std::{collections::BTreeMap, fs, io::Read, path::PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    engine::{check_cancel, SyncEngine},
    folder_order_payload::{merge_group, OrderWinners},
    merge,
    rclone::mirror_roots::metadata_dir,
    transfer::provider_error,
    StorageProvider,
};
use crate::{cancel::CancelToken, folders::order_sync, identity::validate_uuid, models::IpcError};

const SNAPSHOT_LIMIT: u64 = 64 * 1024 * 1024;
const MARKER_LIMIT: u64 = 4096;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Commit {
    snapshot_id: String,
    size_bytes: u64,
    sha256: String,
}

pub(super) struct Snapshot {
    _dir: tempfile::TempDir,
    json: PathBuf,
    marker: PathBuf,
    prefix: String,
}

fn integrity() -> IpcError {
    IpcError::new(
        "snapshot_integrity",
        "远端元数据的提交标记、身份、大小或校验和不匹配。",
    )
}

fn read_exact(reader: impl Read, size: u64, cap: u64) -> Result<Vec<u8>, IpcError> {
    if size == 0 || size > cap {
        return Err(integrity());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    reader.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(integrity());
    }
    Ok(bytes)
}

impl Snapshot {
    pub(super) fn export(
        engine: &SyncEngine,
        library: &str,
        mirrors: &BTreeMap<String, String>,
    ) -> Result<Self, IpcError> {
        let orders = {
            let _slot = engine.order_slot.lock().unwrap();
            order_sync::export(&engine.data_dir, mirrors, &engine.device_id)?
        };
        let dir = tempfile::Builder::new()
            .prefix("snapshot-")
            .tempdir_in(&engine.private)
            .map_err(snapshot_local_io)?;
        let id = Uuid::new_v4().to_string();
        let json = dir.path().join(format!("{id}.json"));
        let marker = dir.path().join(format!("{id}.commit"));
        merge::export_with_extensions(
            &engine.db,
            library,
            &engine.device_id,
            &id,
            &json,
            &orders,
            mirrors,
        )
        .map_err(|error| metadata_error(error, MetadataOperation::Export))?;
        let mut file = fs::File::open(&json).map_err(snapshot_local_io)?;
        let size_bytes = file.metadata().map_err(snapshot_local_io)?.len();
        if size_bytes == 0 {
            return Err(integrity());
        }
        if size_bytes > SNAPSHOT_LIMIT {
            return Err(metadata_error(
                merge::MergeError::SizeLimit,
                MetadataOperation::Export,
            ));
        }
        let mut hash = Sha256::new();
        std::io::copy(&mut file, &mut hash).map_err(snapshot_local_io)?;
        let commit = Commit {
            snapshot_id: id.clone(),
            size_bytes,
            sha256: format!("{:x}", hash.finalize()),
        };
        fs::write(
            &marker,
            serde_json::to_vec(&commit).map_err(|_| integrity())?,
        )
        .map_err(snapshot_local_io)?;
        Ok(Self {
            _dir: dir,
            json,
            marker,
            prefix: format!("{}/{}/{id}", metadata_dir(library), engine.device_id),
        })
    }

    pub(super) fn upload(
        &self,
        provider: &dyn StorageProvider,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        check_cancel(cancel)?;
        provider
            .upload_object(&self.json, &format!("{}.json", self.prefix), cancel)
            .map_err(provider_error)?;
        check_cancel(cancel)?;
        provider
            .upload_object(&self.marker, &format!("{}.commit", self.prefix), cancel)
            .map_err(provider_error)?;
        Ok(())
    }
}

fn parts<'a>(key: &'a str, prefix: &str) -> Result<(&'a str, &'a str), IpcError> {
    let rest = key
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('/'))
        .ok_or_else(integrity)?;
    let (device, file) = rest.split_once('/').ok_or_else(integrity)?;
    let id = file.strip_suffix(".commit").ok_or_else(integrity)?;
    validate_uuid(device).map_err(|_| integrity())?;
    validate_uuid(id).map_err(|_| integrity())?;
    Ok((device, id))
}

pub(super) fn download(
    engine: &SyncEngine,
    provider: &dyn StorageProvider,
    library: &str,
    bindings: &BTreeMap<String, String>,
    cancel: &CancelToken,
) -> Result<bool, IpcError> {
    check_cancel(cancel)?;
    let prefix = metadata_dir(library);
    let objects = provider
        .list_objects(&prefix, cancel)
        .map_err(provider_error)?;
    let sizes: BTreeMap<_, _> = objects
        .iter()
        .map(|obj| (obj.key.as_str(), obj.size_bytes))
        .collect();
    let mut found = false;
    let mut winners = OrderWinners::new();
    for object in objects
        .iter()
        .filter(|object| object.key.ends_with(".commit"))
    {
        check_cancel(cancel)?;
        let (device, id) = parts(&object.key, &prefix)?;
        // A rebuilt local database may still use the same device ID as its backup.
        if object.size_bytes == 0 || object.size_bytes > MARKER_LIMIT {
            return Err(integrity());
        }
        let marker = provider
            .read_object_bounded(&object.key, object.size_bytes, cancel)
            .map_err(provider_error)?;
        let bytes = read_exact(marker, object.size_bytes, MARKER_LIMIT)?;
        let marker: Commit = serde_json::from_slice(&bytes).map_err(|_| integrity())?;
        let key = format!("{prefix}/{device}/{id}.json");
        if marker.snapshot_id != id
            || marker.size_bytes == 0
            || sizes.get(key.as_str()).copied() != Some(marker.size_bytes)
        {
            return Err(integrity());
        }
        if marker.size_bytes > SNAPSHOT_LIMIT {
            return Err(metadata_error(
                merge::MergeError::SizeLimit,
                MetadataOperation::Apply,
            ));
        }
        let reader = provider
            .read_object_bounded(&key, marker.size_bytes, cancel)
            .map_err(provider_error)?;
        let bytes = read_exact(reader, marker.size_bytes, SNAPSHOT_LIMIT)?;
        if marker.sha256 != format!("{:x}", Sha256::digest(&bytes)) {
            return Err(integrity());
        }
        check_cancel(cancel)?;
        let (_, orders) = merge::merge_with_extensions(
            &engine.db,
            library,
            (device, id),
            &bytes,
            &engine.private.join("conflicts"),
            super::now_ms(),
        )
        .map_err(|error| metadata_error(error, MetadataOperation::Apply))?;
        for order in orders {
            if bindings
                .values()
                .any(|name| name.to_lowercase() == order.mirror_dir_name.to_lowercase())
            {
                merge_group(&mut winners, order);
            }
        }
        found = true;
    }
    let changed = {
        let _slot = engine.order_slot.lock().unwrap();
        check_cancel(cancel)?;
        order_sync::apply(&engine.data_dir, &engine.db, library, bindings, winners)?
    };
    if changed {
        engine.folder_orders_changed();
    }
    Ok(found)
}

#[cfg(all(test, windows))]
#[path = "snapshots_tests.rs"]
mod tests;

#[derive(Clone, Copy)]
enum MetadataOperation {
    Export,
    Apply,
}

fn snapshot_local_io(_: std::io::Error) -> IpcError {
    IpcError::new(
        "snapshot_local_io",
        "无法读写快照暂存或冲突归档，请检查磁盘空间与写入权限。",
    )
}

fn metadata_error(error: merge::MergeError, operation: MetadataOperation) -> IpcError {
    use crate::db::DbError;
    use merge::MergeError;

    let (code, message) = match error {
        MergeError::UnsupportedVersion(_) => {
            ("snapshot_version_unsupported", "不支持该元数据快照版本。")
        }
        MergeError::FutureClock => (
            "snapshot_future_clock",
            "快照的时间超出允许范围，请检查设备时钟。",
        ),
        MergeError::WrongLibrary => ("snapshot_wrong_library", "快照不属于当前资料库。"),
        MergeError::SizeLimit => ("snapshot_size_limit", "元数据快照超出 64 MiB 上限。"),
        MergeError::RecordLimit => ("snapshot_record_limit", "元数据快照超出 25 万条记录上限。"),
        MergeError::RightsEntryLimit => (
            "snapshot_rights_entry_limit",
            "版权快照超出 4096 条记录上限。",
        ),
        MergeError::RightsSizeLimit => {
            ("snapshot_rights_size_limit", "版权快照超出允许的大小上限。")
        }
        MergeError::Io(error) => return snapshot_local_io(error),
        MergeError::Sqlite(error) | MergeError::Database(DbError::Sqlite(error))
            if DbError::is_busy(&error) =>
        {
            ("snapshot_database_busy", "资料库暂时被占用，请稍后重试。")
        }
        MergeError::Sqlite(_) | MergeError::Database(_) => match operation {
            MetadataOperation::Export => {
                ("snapshot_database_read_failed", "无法读取本地资料库记录。")
            }
            MetadataOperation::Apply => (
                "snapshot_database_apply_failed",
                "无法将此元数据快照提交到本地资料库。",
            ),
        },
        MergeError::Invalid(_) | MergeError::Json(_) => match operation {
            MetadataOperation::Export => (
                "snapshot_export_data_invalid",
                "本地快照数据未通过格式校验，未发布快照。",
            ),
            MetadataOperation::Apply => (
                "snapshot_apply_data_invalid",
                "快照格式或合并记录校验未通过，未应用此快照。",
            ),
        },
    };
    IpcError::new(code, message)
}
