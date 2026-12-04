// 职责：为显式隔离的 Phase 4 验收签发固定离线页面及媒体能力。
// 输入：已验证的一次性 smoke 根、固定 marker、合成 MP3/JPEG 及独立 Profile。
// 输出：内存中的有限资源表和固定归档目录；不接受目录枚举、任意 URL 或网络回退。
use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    sync::{atomic::{AtomicUsize, Ordering}, Arc},
    time::Duration,
};

use crate::{folders::paths::PinnedDir, media::paths::is_reparse_point};

pub(super) const SOUND_PAGE: &str = "https://www.myinstants.com/en/index/us/";
pub(super) const PIN_PAGE: &str = "https://www.pinterest.com/";
const SOUND: &str = "https://www.myinstants.com/media/sounds/phase4-chime.mp3";
const PIN_THUMB: &str = "https://i.pinimg.com/236x/12/34/56/1234567890abcdef1234567890abcdef.jpg";
const PIN_ORIGINAL: &str = "https://i.pinimg.com/originals/12/34/56/1234567890abcdef1234567890abcdef.jpg";
const MARKER: &[u8] = b"clipex-phase4-offline-v1";
const AUTOMATED_MARKER: &[u8] = b"clipex-phase4-deterministic-v1";
const MAX_SAMPLE: u64 = 1024 * 1024;
const GATE_TIMEOUT: Duration = Duration::from_secs(15);
const RELEASE: &[u8] = b"release";

#[derive(Default)]
struct Automated {
    sound_requests: AtomicUsize,
    pin_requests: AtomicUsize,
}

struct Attempt {
    requested: &'static str,
    release: &'static str,
    status: u16,
}

const SOUND_ATTEMPTS: [Attempt; 3] = [
    Attempt { requested: "phase4-sound-1.request", release: "phase4-sound-1.release", status: 503 },
    Attempt { requested: "phase4-sound-2.request", release: "phase4-sound-2.release", status: 200 },
    Attempt { requested: "phase4-sound-3.request", release: "phase4-sound-3.release", status: 200 },
];
const PIN_ATTEMPTS: [Attempt; 3] = [
    Attempt { requested: "phase4-pin-1.request", release: "phase4-pin-1.release", status: 503 },
    Attempt { requested: "phase4-pin-2.request", release: "phase4-pin-2.release", status: 200 },
    Attempt { requested: "phase4-pin-3.request", release: "phase4-pin-3.release", status: 200 },
];

pub(crate) struct Phase4Fixture {
    // Keep both path chains pinned against Windows rename/reparse races for the session.
    destination: PinnedDir,
    _root: PinnedDir,
    sound: Vec<u8>,
    pin: Vec<u8>,
    automated: Option<Automated>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "Invalid offline Phase 4 fixture")
}

pub(crate) fn requested() -> bool {
    env::var_os("CLIPEX_PORTAL_PHASE4").is_some()
}

pub(super) fn load(data: &Path, isolated: bool) -> io::Result<Option<Arc<Phase4Fixture>>> {
    if !requested() { return Ok(None); }
    if !isolated || env::var_os("CLIPEX_PORTAL_PHASE4").is_none_or(|v| v != "1")
        || ["CLIPEX_PORTAL_SMOKE_URL", "CLIPEX_PORTAL_SMOKE_PROXY_PORT", "CLIPEX_AI_SMOKE", "CLIPEX_MCP_SMOKE"].iter().any(|k| env::var_os(k).is_some())
    { return Err(invalid()); }
    // Revalidate the command-line flag, TEMP/UUID root, private data path and main WebView override.
    let isolation = crate::media_smoke::requested()?.ok_or_else(invalid)?;
    if isolation.data != data { return Err(invalid()); }
    let root = data.parent().ok_or_else(invalid)?;
    let pinned = PinnedDir::existing(root).map_err(|_| invalid())?;
    let fixture = Phase4Fixture::read(pinned)?;
    Ok(Some(Arc::new(fixture)))
}

fn read_sample(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).share_mode(FILE_SHARE_READ);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || is_reparse_point(&meta) || meta.len() == 0 || meta.len() > max { return Err(invalid()); }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() { return Err(invalid()); }
    Ok(bytes)
}

impl Phase4Fixture {
    fn read(root: PinnedDir) -> io::Result<Self> {
        let marker = read_sample(&root.path.join("phase4-fixture.marker"), AUTOMATED_MARKER.len() as u64)?;
        let automated = match marker.as_slice() {
            MARKER => None,
            AUTOMATED_MARKER => Some(Automated::default()),
            _ => return Err(invalid()),
        };
        let destination = PinnedDir::existing(&root.path.join("FixtureLibrary/Saved")).map_err(|_| invalid())?;
        let sound = read_sample(&root.path.join("phase4-chime.mp3"), MAX_SAMPLE)?;
        let pin = read_sample(&root.path.join("phase4-pin.jpg"), MAX_SAMPLE)?;
        let ready = root.path.join("phase4-fixture.ready");
        write!(fs::OpenOptions::new().write(true).create_new(true).open(ready)?, "{}", std::process::id())?;
        Ok(Self { _root: root, destination, sound, pin, automated })
    }

    pub(super) fn allows_automated_input(&self, raw: &str) -> bool {
        self.automated.is_some() && matches!(raw, SOUND_PAGE | PIN_PAGE)
    }

    pub(super) fn automated_quick_path(&self, raw: &str) -> io::Result<Option<&'static str>> {
        if self.automated.is_none() { return Ok(None); }
        match raw {
            SOUND => Ok(Some("/phase4-chime.mp3")),
            PIN_ORIGINAL => Ok(Some("/phase4-pin.jpg")),
            _ => Err(invalid()),
        }
    }

    // Only the route-checked quick download calls this, never browser image loads or previews.
    pub(super) async fn wait_download(&self, raw: &str) -> io::Result<u16> {
        let Some(automated) = &self.automated else { return Ok(200); };
        let attempt = match raw {
            SOUND => SOUND_ATTEMPTS.get(automated.sound_requests.fetch_add(1, Ordering::Relaxed)),
            PIN_ORIGINAL => PIN_ATTEMPTS.get(automated.pin_requests.fetch_add(1, Ordering::Relaxed)),
            _ => None,
        }.ok_or_else(invalid)?;
        fs::OpenOptions::new().write(true).create_new(true).open(self._root.path.join(attempt.requested))?;
        let release = self._root.path.join(attempt.release);
        let wait = async {
            loop {
                match read_sample(&release, RELEASE.len() as u64) {
                    Ok(bytes) if bytes == RELEASE => return Ok(attempt.status),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => (),
                    _ => return Err(invalid()),
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        };
        tokio::time::timeout(GATE_TIMEOUT, wait).await.map_err(|_| invalid())?
    }

    pub(super) fn allows_target(&self, target: &Path) -> bool {
        target == self.destination.path
    }

    pub(super) fn media(&self, url: &str) -> Option<(&'static str, &[u8])> {
        match url {
            SOUND => Some(("audio/mpeg", &self.sound)),
            PIN_ORIGINAL | PIN_THUMB => Some(("image/jpeg", &self.pin)),
            _ => None,
        }
    }

    pub(super) fn response(&self, raw: &str, document: bool) -> Option<(&'static str, &[u8])> {
        if document {
            let html = match raw {
                SOUND_PAGE => include_bytes!("phase4_sound.html").as_slice(),
                PIN_PAGE => include_bytes!("phase4_pin.html").as_slice(),
                _ => return None,
            };
            Some(("text/html; charset=utf-8", html))
        } else {
            self.media(raw)
        }
    }
}

#[cfg(test)]
#[path = "phase4_fixture_tests.rs"]
mod tests;
