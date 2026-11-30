// 职责：管理预览输出暂存文件、限长写入和原子提交。
// 输入：缓存键、输出字节预算与安全的缓存分桶路径。
// 输出：可取消或提交的暂存文件及其预算保留。
use std::fs::FileTimes;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tempfile::NamedTempFile;

use super::{budget_error, disk, invalid_entry, lock, meta, ProxyKey};

#[derive(Debug)]
pub struct ProxyStage {
    pub(super) key: ProxyKey,
    path: PathBuf,
    payload: Option<NamedTempFile>,
    sidecar: Option<NamedTempFile>,
    limit: u64,
    written: u64,
}

impl ProxyStage {
    pub(super) fn new(shard: &Path, key: &ProxyKey, limit: u64) -> io::Result<Self> {
        let payload = tempfile::Builder::new()
            .prefix(".preview-")
            .suffix(&format!(".{}", key.kind.extension()))
            .tempfile_in(shard)?;
        Ok(Self {
            key: key.clone(),
            path: payload.path().to_owned(),
            payload: Some(payload),
            sidecar: None,
            limit,
            written: 0,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn validated(&self) -> io::Result<Vec<u8>> {
        let bytes = disk::plain_file(&self.path)?.len();
        if bytes > self.limit || !disk::valid_entry(&self.path, self.key.kind, bytes)? {
            return Err(invalid_entry());
        }
        let file = self.payload.as_ref().expect("live stage").as_file();
        file.sync_all()?;
        file.set_times(FileTimes::new().set_modified(SystemTime::now()))?;
        meta::encode(&self.key, bytes)
    }

    pub(super) fn commit(&mut self, output: &Path, data: &[u8]) -> io::Result<()> {
        self.sidecar = Some(
            tempfile::Builder::new()
                .prefix(".preview-")
                .suffix(".meta")
                .tempfile_in(output.parent().expect("cache shard"))?,
        );
        let sidecar = self.sidecar.as_mut().expect("live sidecar");
        sidecar.write_all(data)?;
        sidecar.as_file().sync_all()?;
        // Invalidate the old pair. The new JSON is the last, atomic commit marker.
        meta::remove_pair(output)?;
        persist(&mut self.payload, output)?;
        if let Err(error) = persist(&mut self.sidecar, &meta::sidecar(output)) {
            // If deletion fails, the unpaired payload remains visible to the budget scan.
            let _ = meta::remove(output);
            return Err(error);
        }
        Ok(())
    }
}

fn persist(temp: &mut Option<NamedTempFile>, output: &Path) -> io::Result<()> {
    if let Err(error) = temp.take().expect("live stage").persist(output) {
        *temp = Some(error.file);
        return Err(error.error);
    }
    Ok(())
}

impl Write for ProxyStage {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.limit - self.written {
            return Err(budget_error());
        }
        let count = self.payload.as_mut().expect("live stage").write(buf)?;
        self.written += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.payload.as_mut().expect("live stage").flush()
    }
}

impl Drop for ProxyStage {
    fn drop(&mut self) {
        let mut lock = lock();
        // Return quota only after both temporaries have been removed.
        for temp in [self.payload.take(), self.sidecar.take()]
            .into_iter()
            .flatten()
        {
            let path = temp.path().to_owned();
            if temp.close().is_err() && path.exists() {
                return;
            }
        }
        lock.retain(|(path, _)| path != &self.path);
    }
}
