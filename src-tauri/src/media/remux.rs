// 职责：为符合条件的本地音视频生成有限、可分页的 MP4 缓存。
// 输入：取消世代、已验证源版本、探测流索引及私有缓存。
// 输出：仅完整成功的 MP4 缓存路径，失败由调用方降级。
#[path = "audio_proxy.rs"]
pub(super) mod audio;

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::cancel::CancelToken;

use super::proxy_cache::{ProxyCache, ProxyKey, ProxyStage};
use super::stream_slot::{self, Lease, Output};
use super::transcode::{argv, input, remux_video_args};
use super::video_probe::{SourceStamp, VideoProbe};

const OUTPUT_MAX: u64 = 256 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(12);

pub(super) async fn prepare(
    cache: Arc<ProxyCache>,
    key: ProxyKey,
    ffmpeg: Option<PathBuf>,
    source: PathBuf,
    stamp: SourceStamp,
    probe: VideoProbe,
    generation: CancelToken,
) -> io::Result<PathBuf> {
    let cached = {
        let cache = cache.clone();
        let key = key.clone();
        tokio::task::spawn_blocking(move || cache.hit(&key)).await?
    };
    if generation.is_cancelled() {
        return Err(stream_slot::cancelled());
    }
    if let Some(path) = cached {
        return Ok(path);
    }
    let ffmpeg = ffmpeg.ok_or_else(|| io::Error::other("preview FFmpeg unavailable"))?;
    let work = stream_slot::enqueue(generation, CancelToken::new(), move |lease| {
        if SourceStamp::read(&source)? != stamp {
            return Err(io::Error::other("preview source changed"));
        }
        let mut stage = cache.stage(&key, OUTPUT_MAX)?;
        let mut args = input(&source, 0.0)?;
        if probe.audio_only {
            audio::finite_args(&mut args, &probe);
        } else {
            remux_video_args(&mut args, &probe);
        }
        mux(lease, &ffmpeg, args, &mut stage)?;
        lease.check()?;
        if SourceStamp::read(&source)? != stamp {
            return Err(io::Error::other("preview source changed"));
        }
        cache.publish(&key, stage)
    })
    .await?;
    work.await?
}

#[cfg(windows)]
fn mux(
    lease: &Lease,
    ffmpeg: &Path,
    mut args: Vec<OsString>,
    stage: &mut ProxyStage,
) -> io::Result<()> {
    let target = super::probe::local_file_arg(stage.path())
        .ok_or_else(|| io::Error::other("expected absolute preview cache path"))?;
    let _limit = lock_beyond_limit(stage.path(), OUTPUT_MAX)?;
    args.extend(argv(&["-y", "-movflags", "+faststart", "-f", "mp4"]));
    args.push(target);
    if !lease
        .run(ffmpeg, &args, DEADLINE, Output::Discard)?
        .success()
    {
        return Err(io::Error::other("preview remux failed"));
    }
    verify_faststart(stage.path())
}

#[cfg(windows)]
fn verify_faststart(path: &Path) -> io::Result<()> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = std::fs::File::open(path)?;
    let length = file.metadata()?.len();
    let malformed = || io::Error::new(io::ErrorKind::InvalidData, "invalid faststart MP4");
    if length > OUTPUT_MAX {
        return Err(malformed());
    }
    let (mut position, mut found_moov, mut found_mdat) = (0, false, false);
    // FFmpeg's finite MP4 below this size uses 32-bit atom sizes. Bound both bytes and seeks.
    for _ in 0..32 {
        if position == length {
            if found_moov && found_mdat {
                return Ok(());
            }
            break;
        }
        file.seek(SeekFrom::Start(position))?;
        let mut atom = [0; 8];
        file.read_exact(&mut atom)?;
        let size = u32::from_be_bytes([atom[0], atom[1], atom[2], atom[3]]) as u64;
        let kind = &atom[4..];
        if size < 8 || size > length - position || (position == 0 && kind != b"ftyp") {
            break;
        }
        match kind {
            b"moov" if !found_moov && !found_mdat && size > 8 => found_moov = true,
            b"mdat" if found_moov && !found_mdat && size > 8 => found_mdat = true,
            b"moov" | b"mdat" | b"moof" => break,
            _ => {}
        }
        position += size;
    }
    Err(malformed())
}

#[cfg(not(windows))]
fn mux(
    lease: &Lease,
    ffmpeg: &Path,
    mut args: Vec<OsString>,
    stage: &mut ProxyStage,
) -> io::Result<()> {
    // Non-Windows has no mandatory range lock; keep the hard bound via a sequential fMP4 sink.
    args.extend(argv(&[
        "-movflags",
        "+empty_moov+default_base_moof+frag_keyframe",
        "-f",
        "mp4",
        "pipe:1",
    ]));
    if lease
        .run(ffmpeg, &args, DEADLINE, Output::File(stage))?
        .success()
    {
        Ok(())
    } else {
        Err(io::Error::other("preview remux failed"))
    }
}

#[cfg(windows)]
fn lock_beyond_limit(path: &Path, limit: u64) -> io::Result<std::fs::File> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;

    // Rust's default Windows sharing includes reads, writes, and deletion, so FFmpeg
    // can reopen the same staged path for the second faststart pass. No handle is inherited.
    let file = std::fs::OpenOptions::new().write(true).open(path)?;
    let mut offset = OVERLAPPED::default();
    offset.Anonymous.Anonymous.Offset = limit as u32;
    offset.Anonymous.Anonymous.OffsetHigh = (limit >> 32) as u32;
    let len = i64::MAX as u64 - limit;
    // SAFETY: the synchronous file handle and OVERLAPPED are live for the call. Windows byte
    // locks may extend past EOF; the FFmpeg file protocol uses ordinary writes, which cannot
    // overlap this range from its independent handle. Closing our handle releases the lock.
    if unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            len as u32,
            (len >> 32) as u32,
            &mut offset,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}
