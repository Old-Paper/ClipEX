// 职责：验证工程/缓存剪枝、草稿上下文及 Windows 独占锁下的快速索引。
// 输入：临时挂载目录中的编辑器工程、真实素材、派生文件和独占文件句柄。
// 输出：可见卡片、误判反例、无原件读取及非删除断言。
use std::{fs, path::Path};

#[path = "support/stage1.rs"]
mod support;
use support::Library;

fn fixture(root: &Path, name: &str) {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, name.as_bytes()).unwrap();
}

const IGNORED: &[&str] = &[
    "adobe/seq.PrPrOj",
    "adobe/seq.AEP",
    "adobe/seq.aEPx",
    "adobe/clip.PeK",
    "adobe/clip.cFa",
    "adobe/data.ims",
    "adobe/project.prlock",
    "adobe/Adobe Premiere Pro Auto-Save/preview.mov",
    "adobe/Adobe Premiere Pro Video Previews/preview.mov",
    "adobe/Adobe Premiere Pro Audio Previews/sound.wav",
    "adobe/Adobe After Effects Auto-Save/image.png",
    "adobe/Adobe After Effects Disk Cache/nested/image.png",
    "adobe/media CACHE/cache.png",
    "adobe/Media Cache Files/cache.png",
    "adobe/Peak Files/cache.wav",
    "resolve/seq.DrP",
    "resolve/archive.dra",
    "resolve/archive2.DRA/MediaFiles/cache.mov",
    "resolve/seq.drt",
    "resolve/seq.drx",
    "resolve/seq.dvcc",
    "resolve/cacheCLIP/deep/cache.mov",
    "resolve/.Gallery/cache.png",
    "resolve/Resolve Project Backups/a.mov",
    "resolve/Resolve Disk Database/b.mp4",
    "cc/draft_content.json",
    "cc/draft_meta_info.json",
    "cc/draft_virtual_store.json",
    "cc/draft_agency_config.json",
    "cc/draft_settings",
    "cc/.JyBackup/part.png",
    "cc/.JYcache",
    "cc/deep/Timelines/cache.mp4",
    "cc/deep/adjust_mask/cache.png",
    "cc/deep/matting/cache.png",
    "cc/deep/SMART_CROP/cache.png",
    "cc/subdraft/cache.wav",
    "cc/deep/common_attachment/cache.png",
    "cc/deep/waveform/cache.wav",
    "CapCut Drafts/project/Timelines/cache.mov",
    "JianyingPro Drafts/project/adjust_mask/cache.png",
    "file.tmp",
    "file.temp",
    "file.lock",
    "file.lck",
    "file.crdownload",
    "file.part",
    "~$clip.mov",
    "project.db-wal",
    "project.db-shm",
];

const KEPT: &[&str] = &[
    "resolve/take.braw",
    "resolve/source.r3d",
    "real.mov",
    "real.mp4",
    "real.wav",
    "real.png",
    "adobe/My Media Cache Files/literal.png",
    "adobe/Adobe Premiere Pro Auto-Save-2/literal2.png",
    "resolve/CacheClip 2/nearby.png",
    "ordinary/Timelines/cut.png",
    "ordinary/adjust_mask/mask.png",
    "ordinary/matting/mat.png",
    "ordinary/smart_crop/crop.png",
    "ordinary/subdraft/sub.png",
    "ordinary/common_attachment/attach.png",
    "ordinary/waveform/wave.png",
    "cc/Resources/original.png",
    "CapCut Drafts/project/Resources/take.png",
    "ordinary/Timelines/draft_settings.png",
];

#[test]
fn full_scan_keeps_sources_even_when_names_resemble_editor_caches() {
    let lib = Library::new();
    for &path in IGNORED.iter().chain(KEPT) {
        fixture(&lib.root, path);
    }
    let summary = lib.scan(false);
    assert_eq!(summary.files_seen as usize, KEPT.len(), "{summary:?}");
    let page = lib.page(Some(&lib.root_id), None, 0, 100);
    assert_eq!(page.total as usize, KEPT.len());
    for name in KEPT.iter().map(|path| path.rsplit('/').next().unwrap()) {
        assert!(
            page.items
                .iter()
                .any(|card| card.file_name.as_deref() == Some(name)),
            "missing {name}"
        );
    }
    for &path in IGNORED {
        assert!(lib.root.join(path).is_file(), "source removed: {path}");
    }
    assert_eq!(lib.card("real.mov").ext.as_deref(), Some("mov"));
    let folders = clipex_lib::folders::list_folders(&lib.state, Some(lib.root_id.clone())).unwrap();
    let contains = |rel: &str| folders.iter().any(|folder| folder.rel_dir == rel);
    for hidden in [
        "adobe/Adobe Premiere Pro Video Previews",
        "resolve/cacheCLIP",
        "cc/deep/Timelines",
        "CapCut Drafts/project/Timelines",
    ] {
        assert!(!contains(hidden), "cached directory visible: {hidden}");
    }
    for shown in [
        "ordinary/Timelines",
        "resolve/CacheClip 2",
        "cc/Resources",
        "CapCut Drafts/project/Resources",
    ] {
        assert!(contains(shown), "ordinary directory hidden: {shown}");
    }
}

#[cfg(windows)]
#[test]
fn exclusive_media_is_visible_in_the_same_fast_pass_as_ordinary_material() {
    use clipex_lib::{cancel::CancelToken, media::scan_root_fast, models::MediaType};
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};

    let lib = Library::new();
    let locked = "capture/occupied.mov";
    for name in [
        locked,
        "capture/ordinary.mp4",
        "scene.prproj",
        "CacheClip/deep/render.mov",
        "draft/draft_content.json",
        "draft/Timelines/render.mp4",
        "draft/Resources/original.wav",
    ] {
        fixture(&lib.root, name);
    }
    let pins: Vec<_> = [locked, "scene.prproj", "CacheClip/deep/render.mov"]
        .map(|name| {
            OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(lib.root.join(name))
                .unwrap()
        })
        .into_iter()
        .collect();
    let error = fs::File::open(lib.root.join(locked)).unwrap_err();
    assert_eq!(
        error.raw_os_error(),
        Some(32),
        "test requires ERROR_SHARING_VIOLATION"
    );
    let summary = scan_root_fast(&lib.state, &lib.root_id, false, &CancelToken::new()).unwrap();
    assert_eq!(summary.files_hashed, 0, "{summary:?}");
    assert_eq!(summary.files_seen, 3, "{summary:?}");
    assert_eq!(lib.page(Some(&lib.root_id), None, 0, 20).total, 3);
    let card = lib.card("occupied.mov");
    assert_eq!(card.media_type, Some(MediaType::Video));
    assert_eq!(card.size_bytes, Some(locked.len().to_string()));
    assert_eq!(card.thumb_rel_path, None);
    assert_eq!(lib.card("ordinary.mp4").media_type, Some(MediaType::Video));
    assert_eq!(lib.card("original.wav").media_type, Some(MediaType::Audio));
    drop(pins);
    assert_eq!(fs::read(lib.root.join(locked)).unwrap(), locked.as_bytes());
}
