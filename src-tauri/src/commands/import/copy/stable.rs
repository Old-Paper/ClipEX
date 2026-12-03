// 职责：验证复制期间源身份与版本稳定，并区分源读取和目标写入失败。
// 输入：源路径、已打开的源文件和新建的目标输出。
// 输出：稳定复制结果或可按来源分类的 IPC 错误。
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

use super::{invalid, source_open_error};
use crate::{
    media::fingerprint::{current_version, file_version},
    models::IpcError,
};

pub(super) fn target_error(err: io::Error) -> IpcError {
    let message = if err.kind() == io::ErrorKind::PermissionDenied {
        "无权写入目标，请检查目标文件夹权限。"
    } else {
        "无法写入目标，请检查目标文件夹是否可写及磁盘剩余空间。"
    };
    IpcError::new("import_target_write_failed", message)
}

pub(super) fn copy_stable(
    source: &Path,
    input: &mut File,
    output: &mut impl Write,
) -> Result<(), IpcError> {
    let before = file_version(input).map_err(source_open_error)?;
    let changed = || IpcError::new("import_source_changed", "源文件在复制期间发生变化。");
    let mut buffer = [0; 64 * 1024];
    let mut remaining = u64::try_from(before.stamp.size).map_err(|_| invalid())?;
    while remaining != 0 {
        let limit = remaining.min(buffer.len() as u64) as usize;
        let n = input
            .read(&mut buffer[..limit])
            .map_err(source_open_error)?;
        if n == 0 {
            return Err(changed());
        }
        output.write_all(&buffer[..n]).map_err(target_error)?;
        remaining -= n as u64;
    }
    if file_version(input).map_err(source_open_error)? != before
        || current_version(source).map_err(source_open_error)? != before
    {
        return Err(changed());
    }
    Ok(())
}
