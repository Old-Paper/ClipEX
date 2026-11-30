// 职责：提供素材网离线集成测试使用的本地下载与守护夹具。
// 输入：合成文件名、来源 URI、字节或临时 AppState。
// 输出：即时索引前的下载、归档请求、未分类计数和可逆的守护暂停。
use std::{env, fs};

use clipex_lib::{
    folders::inbox::list_inbox,
    guard::Guard,
    models::{IpcError, PortalArchiveRequest, PortalDestination, PortalDownloadView},
    portal::{
        filing::{FilingService, Ingest},
        sites,
        transfer::{FinishedDownload, PageMetadata},
    },
};

use super::stage1::Library;

pub const SOUND_URL: &str = "https://pixabay.com/zh/sound-effects/合成旋风-98124017/";
pub const MUSIC_URL: &str = "https://pixabay.com/zh/music/合成乐段-98124018/";

fn download(lib: &Library, name: &str, url: &str, bytes: &[u8]) -> FinishedDownload {
    let stage = lib.state.data_dir.join("portal-fixtures");
    fs::create_dir_all(&stage).unwrap();
    let path = stage.join(format!("{}.part", uuid::Uuid::new_v4()));
    fs::write(&path, bytes).unwrap();
    FinishedDownload {
        site: sites::normalize_builtin("pixabay").unwrap(),
        page_url: url.into(),
        suggested_name: name.into(),
        path,
        metadata: PageMetadata::default(),
        mock: false,
    }
}

pub fn media(
    lib: &Library,
    filing: &mut FilingService,
    name: &str,
    url: &str,
    tag: &str,
) -> PortalDownloadView {
    // Distinct fixture bytes identify each file without invoking media decoders.
    let mut download = download(lib, name, url, name.as_bytes());
    download.metadata.tags.push(tag.into());
    let Ingest::Queued(id) = filing.ingest(&lib.state, download).unwrap() else {
        panic!("expected a queued media file: {name}");
    };
    filing
        .views()
        .into_iter()
        .find(|view| view.id == id)
        .unwrap()
}

pub fn certificate(
    lib: &Library,
    filing: &mut FilingService,
    name: &str,
    input: &[u8],
) -> Result<Ingest, IpcError> {
    let artifact = download(lib, name, "https://pixabay.com/zh/", input);
    let path = artifact.path.clone();
    let result = filing.ingest(&lib.state, artifact);
    assert!(!path.exists(), "certificate candidate remained on disk");
    result
}

pub fn request(lib: &Library, item: PortalDownloadView, rel_dir: &str) -> PortalArchiveRequest {
    PortalArchiveRequest {
        id: item.id,
        stem: item.stem,
        destination: PortalDestination {
            root_id: lib.root_id.clone(),
            rel_dir: rel_dir.into(),
        },
        tags: item.tags,
        author_name: item.author_name,
        license_status: item.license_status,
        license_label: item.license_label,
    }
}

pub fn inbox_count(lib: &Library) -> u32 {
    list_inbox(&lib.state)
        .unwrap()
        .into_iter()
        .find(|row| row.root_id == lib.root_id)
        .unwrap()
        .count
}

pub struct StopGuard<'a>(&'a Guard);

impl Drop for StopGuard<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

pub fn force_guard_pause(lib: &Library) -> StopGuard<'_> {
    // The sampler's initial process read is synchronous; blacklist this test executable.
    let exe = env::current_exe().unwrap();
    let mut settings = lib.state.settings.read().unwrap().clone();
    settings
        .blacklist_processes
        .push(exe.file_name().unwrap().to_string_lossy().into_owned());
    lib.state.guard.reconfigure(settings);
    let stop = StopGuard(&lib.state.guard);
    lib.state.guard.start(lib.state.hooks.clone()).unwrap();
    assert!(lib.state.guard.status().background_paused);
    assert_eq!(
        lib.state.guard.begin_work().err().unwrap().code,
        "guard_paused"
    );
    stop
}
