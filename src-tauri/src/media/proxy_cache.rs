// 职责：管理应用私有媒体预览缓存及字节硬上限。
// 输入：素材 UUID、原件时间戳、生成规格和有界媒体产物。
// 输出：按键分桶且原子发布的有效缓存路径，或未命中／写入错误。
#[path = "proxy_cache_fs.rs"]
mod disk;
#[path = "proxy_cache_meta.rs"]
mod meta;
#[path = "proxy_cache_stage.rs"]
mod staging;
#[cfg(test)]
#[path = "proxy_cache_tests.rs"]
mod tests;

use std::fs::{self, File, FileTimes};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use uuid::Uuid;

pub use staging::ProxyStage;

use super::video_probe::SourceStamp;

pub const PROXY_CACHE_MAX_BYTES: u64 = 512 * 1024 * 1024;
pub(super) const MAX_PROBE_BYTES: usize = 8 * 1024;
const GENERATOR_VERSION: u32 = 1;
static CACHE_IO: Mutex<Vec<(PathBuf, u64)>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheKind {
    Probe,
    Mp4,
    WebP,
}

impl CacheKind {
    fn extension(self) -> &'static str {
        match self {
            Self::Probe => "json",
            Self::Mp4 => "mp4",
            Self::WebP => "webp",
        }
    }

    fn mime(self) -> &'static str {
        match self {
            Self::Probe => "application/json",
            Self::Mp4 => "video/mp4",
            Self::WebP => "image/webp",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyKey {
    digest: [u8; 32],
    kind: CacheKind,
    source: SourceStamp,
}

impl ProxyKey {
    pub fn new(asset_id: Uuid, source: SourceStamp, kind: CacheKind, variant: u64) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(GENERATOR_VERSION.to_le_bytes());
        hasher.update(asset_id.as_bytes());
        hasher.update(source.file_size.to_le_bytes());
        hasher.update(source.modified_nanos().to_le_bytes());
        hasher.update(kind.extension().as_bytes());
        hasher.update(variant.to_le_bytes());
        Self {
            digest: hasher.finalize().into(),
            kind,
            source,
        }
    }

    fn shard(&self) -> String {
        format!("{:02x}", self.digest[31])
    }

    fn filename(&self) -> String {
        let mut name = String::with_capacity(69);
        use std::fmt::Write as _;
        for ch in self.digest {
            write!(name, "{ch:02x}").expect("write to string");
        }
        name.push('.');
        name.push_str(self.kind.extension());
        name
    }
}

#[derive(Debug)]
pub struct ProxyCache {
    root: PathBuf,
    budget: u64,
}

impl ProxyCache {
    pub fn new(app_data: &Path) -> io::Result<Self> {
        Self::with_budget(app_data, PROXY_CACHE_MAX_BYTES)
    }

    pub fn with_budget(app_data: &Path, budget: u64) -> io::Result<Self> {
        if !app_data.is_absolute() || budget == 0 || budget > PROXY_CACHE_MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid cache root or budget",
            ));
        }
        let lock = lock();
        let cache = Self::at(app_data, budget)?;
        cache.ensure_root()?;
        let reserved = reserved_bytes(&lock, &cache.root);
        disk::cleanup_staging(&cache.root, &lock)?;
        disk::make_room(
            &cache.root,
            budget.checked_sub(reserved).ok_or_else(budget_error)?,
        )?;
        Ok(cache)
    }

    /// Cheap handle for scans; stage() still enforces the same shared quota.
    pub(crate) fn for_scan(app_data: &Path) -> io::Result<Self> {
        let cache = Self::at(app_data, PROXY_CACHE_MAX_BYTES)?;
        cache.ensure_root()?;
        Ok(cache)
    }

    fn at(app_data: &Path, budget: u64) -> io::Result<Self> {
        let root = fs::canonicalize(app_data)?.join("cache/media_preview");
        Ok(Self { root, budget })
    }

    fn still_thumb_path(&self, relative: &str) -> Option<PathBuf> {
        let (bucket, file) = relative.split_once('/')?;
        let digest = file.strip_suffix(".webp")?;
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || bucket != &digest[62..]
        {
            return None;
        }
        Some(self.root.join(relative))
    }

    pub(crate) fn open_still_thumb(&self, relative: &str) -> Option<File> {
        self.open_still(&self.still_thumb_path(relative)?, 360)
    }

    pub(super) fn discard_still_thumb(&self, relative: &str) -> Option<()> {
        let _lock = lock();
        self.ensure_root().ok()?;
        let path = self.still_thumb_path(relative)?;
        disk::plain_dir(path.parent()?, false).ok()?;
        meta::remove_pair(&path).ok()
    }

    pub(super) fn open_still(&self, path: &Path, edge: u32) -> Option<File> {
        let _lock = lock();
        self.ensure_root().ok()?;
        let bucket = path.parent()?;
        if bucket.parent()? != self.root {
            return None;
        }
        disk::plain_dir(bucket, false).ok()?;
        let bytes = disk::plain_file(path).ok()?.len();
        if bytes > 4 * u64::from(edge).pow(2) + 64 * 1024
            || !meta::valid(path, CacheKind::WebP, bytes, None)
        {
            return None;
        }
        let file = super::still_worker::open_plain(path, false).ok()?;
        if let Ok(touch) = File::options().write(true).open(path) {
            let _ = touch.set_times(FileTimes::new().set_modified(SystemTime::now()));
        }
        Some(file)
    }

    pub fn hit(&self, key: &ProxyKey) -> Option<PathBuf> {
        self.hit_with(key, |path| Some(path.to_owned()))
    }

    pub(super) fn hit_with<T>(
        &self,
        key: &ProxyKey,
        read: impl FnOnce(&Path) -> Option<T>,
    ) -> Option<T> {
        let _lock = lock();
        let path = self.shard(key, false).ok()?.join(key.filename());
        let valid = disk::plain_file(&path).is_ok_and(|payload| {
            disk::plain_file(&meta::sidecar(&path)).is_ok_and(|sidecar| {
                payload.len().saturating_add(sidecar.len()) <= self.budget
                    && meta::valid(&path, key.kind, payload.len(), Some(key))
            })
        });
        if valid {
            if let Some(value) = read(&path) {
                // Touch only valid hits. A read-only filesystem still permits cache reads.
                if let Ok(file) = File::options().write(true).open(&path) {
                    let _ = file.set_times(FileTimes::new().set_modified(SystemTime::now()));
                }
                return Some(value);
            }
        }
        let _ = meta::remove_pair(&path);
        None
    }

    pub fn store(&self, key: &ProxyKey, bytes: &[u8]) -> io::Result<PathBuf> {
        if bytes.len() as u64 > self.budget
            || !disk::valid_header(bytes, key.kind, bytes.len() as u64)
        {
            return Err(invalid_entry());
        }
        let mut stage = self.stage(key, bytes.len() as u64)?;
        stage.write_all(bytes)?;
        self.publish(key, stage)
    }

    /// Evict in LRU order before allocating a staged-output reservation.
    pub fn stage(&self, key: &ProxyKey, reservation: u64) -> io::Result<ProxyStage> {
        if reservation == 0 {
            return Err(invalid_entry());
        }
        // Only byte_size changes between reservation and publication; a smaller number
        // cannot make its JSON longer. Count the metadata temporary before writing it.
        let charge = reservation
            .checked_add(meta::encode(key, reservation)?.len() as u64)
            .ok_or_else(budget_error)?;
        let mut lock = lock();
        let available = self
            .budget
            .checked_sub(reserved_bytes(&lock, &self.root))
            .and_then(|room| room.checked_sub(charge))
            .ok_or_else(budget_error)?;
        let shard = self.shard(key, true)?;
        disk::make_room(&self.root, available)?;
        let stage = ProxyStage::new(&shard, key, reservation)?;
        lock.push((stage.path().to_owned(), charge));
        Ok(stage)
    }

    pub fn publish(&self, key: &ProxyKey, mut stage: ProxyStage) -> io::Result<PathBuf> {
        // Lock is dropped before ProxyStage's destructor releases the reservation.
        let mut lock = lock();
        let shard = self.shard(key, false)?;
        if stage.path().parent() != Some(shard.as_path()) || stage.key != *key {
            return Err(invalid_entry());
        }
        let data = stage.validated()?;
        let available = self.budget.checked_sub(reserved_bytes(&lock, &self.root));
        disk::make_room(&self.root, available.ok_or_else(budget_error)?)?;
        let output = shard.join(key.filename());
        stage.commit(&output, &data)?;
        lock.retain(|(path, _)| path != stage.path());
        Ok(output)
    }

    fn ensure_root(&self) -> io::Result<()> {
        let cache = self.root.parent().expect("fixed cache root");
        let app_data = cache.parent().expect("fixed application data path");
        disk::plain_dir(app_data, false)?;
        disk::plain_dir(cache, true)?;
        disk::plain_dir(&self.root, true)
    }

    fn shard(&self, key: &ProxyKey, create: bool) -> io::Result<PathBuf> {
        self.ensure_root()?;
        let shard = self.root.join(key.shard());
        disk::plain_dir(&shard, create)?;
        Ok(shard)
    }
}

fn lock() -> MutexGuard<'static, Vec<(PathBuf, u64)>> {
    CACHE_IO.lock().unwrap_or_else(|error| error.into_inner())
}

fn reserved_bytes(entries: &[(PathBuf, u64)], root: &Path) -> u64 {
    entries
        .iter()
        .filter(|(path, _)| path.starts_with(root))
        .map(|(_, bytes)| *bytes)
        .sum()
}

fn budget_error() -> io::Error {
    io::Error::other("preview cache byte budget exhausted")
}

fn invalid_entry() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid preview cache entry")
}
