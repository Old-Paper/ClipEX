// 职责：用真实 SQLite 索引装配回环服务，并严格校验 MP4 文件与流。
// 输入：临时素材库、播放协商请求及实际 HTTP 响应。
// 输出：播放会话、HTTP 客户端、容器与缓存分桶断言。
use super::fixtures::Library;
use clipex_lib::{
    media::{
        proxy_cache::ProxyCache,
        stream_server::PreviewEngine,
        video_contract::{PreviewMode, VideoPreviewRequest, VideoPreviewSession},
        video_probe::{probe_cached, SourceStamp},
    },
    models::MediaType,
};
use reqwest::Client;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;

pub struct Playback<'a> {
    pub library: &'a Library,
    pub engine: Arc<PreviewEngine>,
    pub cache: Arc<ProxyCache>,
    pub client: Client,
}

impl<'a> Playback<'a> {
    pub async fn new(library: &'a Library) -> Self {
        let db = library.state.db.clone();
        let data = library.state.data_dir.clone();
        let cache = Arc::new(ProxyCache::new(&data).unwrap());
        let resolve = Arc::new(move |id: Uuid| {
            let info = db.resolve_asset_path(&id.to_string(), &data).ok()?;
            (info.card.media_type == Some(MediaType::Video)).then(|| PathBuf::from(info.abs_path))
        });
        let engine =
            PreviewEngine::start(Some(library.tools.ffmpeg.clone()), cache.clone(), resolve)
                .await
                .unwrap();
        let client = Client::builder()
            .no_proxy()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap();
        Self {
            library,
            engine,
            cache,
            client,
        }
    }

    pub async fn begin(&self, name: &str, mode: PreviewMode, epoch: u64) -> VideoPreviewSession {
        let id = self.library.id(name);
        let request = VideoPreviewRequest {
            asset_id: id.to_string(),
            mode,
            start_sec: 0.0,
            epoch,
        };
        let cancel = self.engine.advance(epoch).expect("expected a newer epoch");
        let original = self
            .library
            .state
            .db
            .resolve_asset_path(&request.asset_id, &self.library.state.data_dir)
            .unwrap();
        let path = PathBuf::from(original.abs_path);
        let stamp = SourceStamp::read(&path).unwrap();
        let probe = probe_cached(&self.cache, id, &path, stamp, None, &cancel)
            .expect("FFprobe should identify the generated video");
        self.engine
            .authorize(request, path, probe, stamp)
            .await
            .unwrap()
    }
}

pub fn cache_entries(data: &Path, ext: &str) -> Vec<PathBuf> {
    let root = data.join("cache/media_preview");
    let mut entries = Vec::new();
    for shard in fs::read_dir(root).unwrap() {
        let shard = shard.unwrap();
        assert!(shard.file_type().unwrap().is_dir());
        for entry in fs::read_dir(shard.path()).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().and_then(|value| value.to_str()) != Some(ext) {
                continue;
            }
            let shard_name = shard.file_name().into_string().unwrap();
            let file_name = entry.file_name().into_string().unwrap();
            let (digest, _) = file_name.split_once('.').unwrap();
            assert_eq!(shard_name.len(), 2);
            assert_eq!(digest.len(), 64);
            assert!(digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
            assert!(digest.ends_with(&shard_name));
            assert!(entry.file_type().unwrap().is_file());
            entries.push(entry.path());
        }
    }
    entries
}

fn mp4_box_types(bytes: &[u8]) -> Vec<[u8; 4]> {
    let mut offset = 0;
    let mut boxes = Vec::new();
    while offset < bytes.len() {
        let rest = &bytes[offset..];
        assert!(rest.len() >= 8, "incomplete MP4 box at {offset}");
        let short = u32::from_be_bytes(rest[..4].try_into().unwrap());
        let kind: [u8; 4] = rest[4..8].try_into().unwrap();
        let size = match short {
            0 => rest.len(),
            1 => {
                assert!(rest.len() >= 16, "incomplete extended MP4 box at {offset}");
                usize::try_from(u64::from_be_bytes(rest[8..16].try_into().unwrap())).unwrap()
            }
            value => value as usize,
        };
        let header = if short == 1 { 16 } else { 8 };
        assert!(
            (header..=rest.len()).contains(&size),
            "invalid {kind:?} box at {offset}"
        );
        boxes.push(kind);
        offset += size;
    }
    assert_eq!(boxes.first(), Some(b"ftyp"), "{boxes:?}");
    boxes
}

#[cfg(windows)]
pub fn assert_faststart(bytes: &[u8]) {
    let boxes = mp4_box_types(bytes);
    let moov = boxes
        .iter()
        .position(|kind| kind == b"moov")
        .expect("no movie box");
    let mdat = boxes
        .iter()
        .position(|kind| kind == b"mdat")
        .expect("no media data box");
    assert!(
        moov < mdat,
        "faststart requires moov before mdat: {boxes:?}"
    );
    assert!(
        !boxes.contains(b"moof"),
        "cached faststart MP4 is not fragmented: {boxes:?}"
    );
}

pub fn assert_fragmented(bytes: &[u8]) {
    let boxes = mp4_box_types(bytes);
    let moov = boxes
        .iter()
        .position(|kind| kind == b"moov")
        .expect("no init movie box");
    let moof = boxes
        .iter()
        .position(|kind| kind == b"moof")
        .expect("no movie fragment");
    assert!(0 < moov && moov < moof, "{boxes:?}");
    assert_eq!(boxes.get(moof + 1), Some(b"mdat"), "{boxes:?}");
}
