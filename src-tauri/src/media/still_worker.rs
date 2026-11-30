// 职责：调度独立静帧子进程，管理取消、限时与代理原子发布。
// 输入：受信任的源文件、素材身份、共享缓存、档位及取消令牌。
// 输出：经过回验的 WebP 路径或不泄露本机路径的结构化错误。
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use uuid::Uuid;

use crate::cancel::CancelToken;

use super::{
    paths::is_reparse_point,
    proxy_cache::{CacheKind, ProxyCache, ProxyKey},
    still_contract::{StillError, StillTier},
    video_probe::SourceStamp,
};

const ARG: &str = "--internal-still-worker";
const TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(15);
static THUMB: Mutex<()> = Mutex::new(());
static DISPLAY: Mutex<()> = Mutex::new(());

pub(super) fn key(asset: Uuid, stamp: SourceStamp, tier: StillTier) -> ProxyKey {
    ProxyKey::new(asset, stamp, CacheKind::WebP, tier.variant())
}

pub fn prepare(
    cache: &ProxyCache,
    asset: Uuid,
    source: &Path,
    stamp: SourceStamp,
    tier: StillTier,
    cancel: &CancelToken,
) -> Result<PathBuf, StillError> {
    let executable = std::env::current_exe().map_err(|_| StillError::Unavailable)?;
    prepare_with_executable(&executable, cache, asset, source, stamp, tier, cancel)
}

#[doc(hidden)]
pub fn prepare_with_executable(
    executable: &Path,
    cache: &ProxyCache,
    asset: Uuid,
    source: &Path,
    stamp: SourceStamp,
    tier: StillTier,
    cancel: &CancelToken,
) -> Result<PathBuf, StillError> {
    if cancel.is_cancelled() {
        return Err(StillError::Busy);
    }
    let key = key(asset, stamp, tier);
    if let Some(path) = cache.hit(&key) {
        return Ok(path);
    }
    // At most one background decode plus one explicitly requested display decode.
    // A scan or repeated IPC cannot enqueue unbounded waiting subprocesses.
    let _permit = match tier {
        StillTier::Thumb => &THUMB,
        StillTier::Display => &DISPLAY,
    }
    .try_lock()
    .map_err(|_| StillError::Busy)?;
    if let Some(path) = cache.hit(&key) {
        return Ok(path);
    }
    if stamp.file_size > 512 * 1024 * 1024 {
        return Err(StillError::TooLarge);
    }
    let stage = cache.stage(&key, tier.reservation()).map_err(|_| StillError::Unavailable)?;
    run(executable, source, stage.path(), tier, cancel)?;
    if cancel.is_cancelled() {
        return Err(StillError::Busy);
    }
    if SourceStamp::read(source).ok() != Some(stamp) {
        return Err(StillError::Unavailable);
    }
    cache.publish(&key, stage).map_err(|_| StillError::Decode)
}

#[cfg(windows)]
fn run(exe: &Path, from: &Path, to: &Path, tier: StillTier, cancel: &CancelToken) -> Result<(), StillError> {
    let args = [OsStr::new(ARG), from.as_os_str(), to.as_os_str(), OsStr::new(match tier {
        StillTier::Thumb => "360",
        StillTier::Display => "2048",
    })];
    if cancel.is_cancelled() {
        return Err(StillError::Busy);
    }
    let mut child = crate::guard::job::spawn(exe, args).map_err(|_| StillError::Unavailable)?;
    // Worker writes nothing to stdout; no unbounded pipes or IPC payloads.
    drop(child.stdout.take());
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().map_err(|_| StillError::Unavailable)? {
            return if status.success() { Ok(()) } else { Err(StillError::from_exit(status.code())) };
        }
        if cancel.is_cancelled() || Instant::now() >= deadline {
            child.kill();
            // Closing the Job requests termination; wait briefly before dropping staging.
            let reap = Instant::now() + Duration::from_secs(1);
            while Instant::now() < reap && child.try_wait().is_ok_and(|status| status.is_none()) {
                thread::sleep(POLL);
            }
            return Err(if cancel.is_cancelled() { StillError::Busy } else { StillError::Decode });
        }
        thread::sleep(POLL);
    }
}

#[cfg(not(windows))]
fn run(_: &Path, _: &Path, _: &Path, _: StillTier, _: &CancelToken) -> Result<(), StillError> {
    Err(StillError::Unavailable)
}

pub(super) fn open_plain(path: &Path, writable: bool) -> Result<File, StillError> {
    let mut options = File::options();
    options.read(!writable).write(writable);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    if !path.is_absolute() || fs::symlink_metadata(path).ok().is_none_or(|m| !m.is_file() || is_reparse_point(&m)) {
        return Err(StillError::Unavailable);
    }
    let file = options.open(path).map_err(|_| StillError::Unavailable)?;
    let meta = file.metadata().map_err(|_| StillError::Unavailable)?;
    if !meta.is_file() || is_reparse_point(&meta) {
        return Err(StillError::Unavailable);
    }
    Ok(file)
}

fn valid_stage(path: &Path) -> bool {
    let Some(bucket) = path.parent() else { return false };
    let Some(root) = bucket.parent() else { return false };
    let name = path.file_name().and_then(OsStr::to_str).unwrap_or("");
    let shard = bucket.file_name().and_then(OsStr::to_str).unwrap_or("");
    name.starts_with(".preview-") && name.ends_with(".webp")
        && shard.len() == 2 && shard.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && root.ends_with(Path::new("cache/media_preview"))
        && [Some(bucket), Some(root), root.parent()].into_iter().all(|dir| {
            dir.and_then(|dir| dir.symlink_metadata().ok())
                .is_some_and(|m| m.is_dir() && !is_reparse_point(&m))
        })
}

#[cfg(all(test, windows))]
#[test]
fn editor_cancels_background_but_not_explicit_display() {
    let temp = tempfile::tempdir().unwrap();
    let cache = ProxyCache::new(temp.path()).unwrap();
    let source = temp.path().join("source.psd");
    fs::write(&source, b"fixture").unwrap();
    let stamp = SourceStamp::read(&source).unwrap();
    let id = Uuid::new_v4();
    let guard = crate::guard::Guard::new(crate::models::AppSettings::default());
    let work = guard.begin_work().unwrap();
    guard.observe_editor_for_test("Adobe Premiere Pro.exe");
    assert!(guard.status().editor_active);
    assert_eq!(guard.begin_work().err().unwrap().code, "guard_paused");
    let exe = temp.path().join("nonexistent.exe");
    assert_eq!(prepare_with_executable(&exe, &cache, id, &source, stamp, StillTier::Thumb, &work.cancel), Err(StillError::Busy));
    let mut webp = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .encode(&[0, 0, 0, 255], 1, 1, image::ExtendedColorType::Rgba8).unwrap();
    let display = cache.store(&key(id, stamp, StillTier::Display), &webp).unwrap();
    assert_eq!(prepare_with_executable(&exe, &cache, id, &source, stamp, StillTier::Display, &CancelToken::new()), Ok(display));
}

pub fn run_if_requested() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(ARG)) {
        return None;
    }
    let rest: Vec<OsString> = args.collect();
    Some(match rest.as_slice() {
        [from, to, tier] if valid_stage(Path::new(to)) => {
            let edge = match tier.to_str() {
                Some("360") => 360,
                Some("2048") => 2048,
                _ => return Some(StillError::Decode.exit_code()),
            };
            std::panic::catch_unwind(|| super::still_decode::encode(Path::new(from), Path::new(to), edge))
                .unwrap_or(Err(StillError::Decode))
                .map_or_else(StillError::exit_code, |_| 0)
        }
        _ => StillError::Unavailable.exit_code(),
    })
}
