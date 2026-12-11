// 职责：流式导出一致的 v1 元数据快照并原子发布。
// 输入：库身份、选中镜像根、文件夹排序及 AppDb 一致读事务。
// 输出：大小有界的便携快照或未发布的错误结果。
use std::{
    collections::BTreeMap,
    io::{self, BufWriter, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::db::{sync_meta, AppDb};

use super::super::{conflicts, copyright_badge, rights};
use super::{Header, MergeError, Record, SyncedFolderOrderGroup, MAX_BYTES, MAX_RECORDS};

pub fn export_metadata_snapshot(
    db: &AppDb,
    library_id: &str,
    device_id: &str,
    snapshot_id: &str,
    destination: &Path,
) -> Result<(), MergeError> {
    export_with_extensions(
        db,
        library_id,
        device_id,
        snapshot_id,
        destination,
        &[],
        &BTreeMap::new(),
    )
}

pub(in crate::sync) fn export_with_extensions(
    db: &AppDb,
    library_id: &str,
    device_id: &str,
    snapshot_id: &str,
    destination: &Path,
    orders: &[SyncedFolderOrderGroup],
    roots: &BTreeMap<String, String>,
) -> Result<(), MergeError> {
    let header = export_header(library_id, device_id, snapshot_id)?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    db.read(|conn| {
        Ok(write_snapshot(
            conn,
            &header,
            orders,
            roots,
            temporary.as_file_mut(),
        ))
    })??;
    temporary.as_file().sync_all()?;
    conflicts::publish(temporary, destination)?;
    Ok(())
}

fn export_header(
    library_id: &str,
    device_id: &str,
    snapshot_id: &str,
) -> Result<Header, MergeError> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .ok_or(MergeError::Invalid("invalid local clock"))?;
    let header = Header {
        schema_version: 1,
        library_id: library_id.to_owned(),
        device_id: device_id.to_owned(),
        snapshot_id: snapshot_id.to_owned(),
        exported_at: Some(now_ms),
    };
    header.validate(library_id, now_ms)?;
    Ok(header)
}

fn write_snapshot(
    conn: &rusqlite::Connection,
    header: &Header,
    orders: &[SyncedFolderOrderGroup],
    roots: &BTreeMap<String, String>,
    output: impl Write,
) -> Result<(), MergeError> {
    let mut writer = LimitedWriter {
        inner: BufWriter::new(output),
        left: MAX_BYTES,
        exceeded: false,
    };
    let tx = conn.unchecked_transaction()?;
    let rights = rights::encode(&tx, roots, header.exported_at.unwrap_or_default())?;
    let result = stream_records(&tx, header, orders, rights.as_deref(), &mut writer);
    if writer.exceeded {
        Err(MergeError::SizeLimit)
    } else {
        result?;
        tx.commit()?;
        Ok(())
    }
}

fn stream_records(
    conn: &rusqlite::Connection,
    header: &Header,
    orders: &[SyncedFolderOrderGroup],
    rights: Option<&[u8]>,
    mut writer: impl Write,
) -> Result<(), MergeError> {
    let header = serde_json::to_vec(header)?;
    writer.write_all(&header[..header.len() - 1])?;
    if !orders.is_empty() {
        writer.write_all(b",\"folder_orders\":")?;
        serde_json::to_writer(&mut writer, orders)?;
    }
    if let Some(rights) = rights {
        writer.write_all(b",\"asset_rights\":")?;
        writer.write_all(rights)?;
    }
    writer.write_all(b",\"records\":[")?;
    let mut count = 0;
    sync_meta::visit_records_in(conn, |row| -> Result<(), MergeError> {
        if count == MAX_RECORDS {
            return Err(MergeError::RecordLimit);
        }
        let record = Record::from_local(row)?;
        if count != 0 {
            writer.write_all(b",")?;
        }
        let with_badge = record.badge.as_ref().map(|badge| {
            let mut data = record.data.clone();
            data["extra_json"][copyright_badge::KEY] = badge.raw.clone();
            data
        });
        serde_json::to_writer(
            &mut writer,
            &record.value(with_badge.as_ref().unwrap_or(&record.data)),
        )
        .map_err(|err| {
            if let Some(kind) = err.io_error_kind() {
                MergeError::Io(io::Error::new(kind, err))
            } else {
                MergeError::Json(err)
            }
        })?;
        count += 1;
        Ok(())
    })?;
    writer.write_all(b"]}")?;
    writer.flush()?;
    Ok(())
}

struct LimitedWriter<W> {
    inner: W,
    left: usize,
    exceeded: bool,
}

impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if input.len() > self.left {
            self.exceeded = true;
            return Err(io::Error::other("snapshot exceeds 64 MiB"));
        }
        let written = self.inner.write(input)?;
        self.left -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
