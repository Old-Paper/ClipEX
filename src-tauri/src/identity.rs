// 职责：管理本机持久身份及业务 UUID 校验。
// 输入：应用私有数据目录或 IPC 传入的 UUID。
// 输出：严格规范的小写 UUID v4；损坏的现有身份不会被自动替换。
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use uuid::{Uuid, Variant, Version};

use crate::models::IpcError;

const DEVICE_ID_FILE: &str = "device_id";

pub(crate) fn validate_uuid(id: &str) -> Result<(), IpcError> {
    if Uuid::parse_str(id).is_ok_and(|uuid| {
        uuid.get_variant() == Variant::RFC4122
            && uuid.get_version() == Some(Version::Random)
            && uuid.to_string() == id
    }) {
        Ok(())
    } else {
        Err(IpcError::new(
            "invalid_id",
            "Expected a canonical lowercase UUID v4",
        ))
    }
}

pub fn load_device_id(data_dir: &Path) -> Result<String, IpcError> {
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join(DEVICE_ID_FILE);
    let id = match fs::read_to_string(&path) {
        Ok(id) => id,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let id = Uuid::new_v4().to_string();
            let mut temp = tempfile::NamedTempFile::new_in(data_dir)?;
            temp.write_all(id.as_bytes())?;
            temp.as_file().sync_all()?;
            match temp.persist_noclobber(&path) {
                Ok(_) => id,
                Err(err) if err.error.kind() == ErrorKind::AlreadyExists => {
                    fs::read_to_string(&path)?
                }
                Err(err) => return Err(err.error.into()),
            }
        }
        Err(err) => return Err(err.into()),
    };
    validate_uuid(&id).map_err(|_| {
        IpcError::new(
            "invalid_device_id",
            "Stored device_id is not a lowercase UUID v4",
        )
    })?;
    Ok(id)
}
