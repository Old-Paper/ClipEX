// 职责：回归素材网归档、Pixabay 证书、目录记忆和同库整理。
// 输入：合成媒体及证书、临时库和 SQLite，不联网、不启动浏览器。
// 输出：守护暂停、来源区分、落盘位置、未分类数量和完整元数据断言。
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;

#[path = "support/stage4e_portal.rs"]
mod support;

use std::{fs, path::Path};

use clipex_lib::{
    cancel::CancelToken,
    folders::{inbox::UNCATEGORIZED_DIR, move_assets_recorded},
    models::{MediaType, PortalContentKind, CERTIFICATE_MAX_BYTES},
    portal::filing::{clear_directory_memory, directory_memory, FilingService, Ingest},
};
use stage1::Library;
use support::{certificate, force_guard_pause, inbox_count, media, request, MUSIC_URL, SOUND_URL};

const CERTIFICATE: &str = "\u{feff}PIXABAY LICENSE CERTIFICATE\r\nAudio File ID:\r\n98124017\r\n";
const AUTHOR: &str = "fixture-author";

#[test]
fn manual_and_quiet_filing_commit_while_guard_is_paused() {
    let lib = Library::new();
    let _stop = force_guard_pause(&lib);

    fs::create_dir(lib.root.join("Manual")).unwrap();
    let mut filing = FilingService::default();
    let sound = media(&lib, &mut filing, "manual-sound.mp3", SOUND_URL, "冲击");
    let manual = filing
        .archive_remembered(&lib.state, request(&lib, sound, "Manual"))
        .unwrap();
    let music = media(&lib, &mut filing, "quiet-music.mp3", MUSIC_URL, "旋律");
    let quiet = filing
        .archive_default(&lib.state, &music.id, &lib.root_id, &CancelToken::new())
        .unwrap();
    assert_eq!(lib.card("manual-sound.mp3").asset_id, manual);
    assert_eq!(lib.card("quiet-music.mp3").asset_id, quiet);
    assert_eq!(
        fs::read(lib.root.join("Manual/manual-sound.mp3")).unwrap(),
        b"manual-sound.mp3"
    );
    assert_eq!(
        fs::read(lib.root.join(UNCATEGORIZED_DIR).join("quiet-music.mp3")).unwrap(),
        b"quiet-music.mp3"
    );
    assert!(lib.state.guard.status().background_paused);
    assert!(filing.views().is_empty());
}

#[test]
fn short_bom_crlf_certificate_binds_both_ways_and_recovers_missing_fields() {
    for cert_first in [true, false] {
        let lib = Library::new();
        let mut filing = FilingService::default();
        let receive = |filing: &mut FilingService| {
            assert_eq!(
                certificate(&lib, filing, "fixture.txt", CERTIFICATE.as_bytes()).unwrap(),
                Ingest::CertificateStored
            );
        };
        if cert_first {
            receive(&mut filing);
        }
        let item = media(&lib, &mut filing, "two-lines.mp3", SOUND_URL, "旋风");
        assert_eq!(item.source_asset_id, "98124017");
        assert_eq!(item.has_certificate, cert_first);
        if !cert_first {
            receive(&mut filing);
        }
        let current = filing.views().remove(0);
        assert!(current.has_certificate);
        let id = filing
            .archive(&lib.state, request(&lib, current, ""))
            .unwrap();
        let rights = lib.state.db.get_asset_rights(&id).unwrap().unwrap();
        assert_eq!(rights.certificate_text, CERTIFICATE);
        assert!(rights.certificate_saved_at.is_some());
    }

    let lib = Library::new();
    let mut filing = FilingService::default();
    let item = media(
        &lib,
        &mut filing,
        "pixabay-98124017-recovery.mp3",
        "https://pixabay.com/zh/",
        "补全",
    );
    assert!(item.author_name.is_empty());
    assert_eq!(item.source_asset_id, "98124017");
    assert!(item.source_url.is_empty());
    let recovered = format!(
        "\u{feff}PIXABAY LICENSE CERTIFICATE\r\nAudio File Title:\r\n合成旋风\r\nLicensor's Username:\r\n{AUTHOR}\r\nAudio File URL:\r\n{SOUND_URL}\r\n"
    );
    assert_eq!(
        certificate(&lib, &mut filing, "fixture.txt", recovered.as_bytes()).unwrap(),
        Ingest::CertificateStored
    );
    let current = filing.views().remove(0);
    let id = filing
        .archive(&lib.state, request(&lib, current, ""))
        .unwrap();
    let rights = lib.state.db.get_asset_rights(&id).unwrap().unwrap();
    assert_eq!(rights.source_asset_id, "98124017");
    assert_eq!(rights.author_name, AUTHOR);
    assert_eq!(
        rights.source_url,
        url::Url::parse(SOUND_URL).unwrap().as_str()
    );
    assert_eq!(rights.certificate_text, recovered);
}

#[test]
fn certificate_failures_are_distinct_and_leave_no_queue_or_library_file() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    let oversized = vec![b'x'; CERTIFICATE_MAX_BYTES + 1];
    for (name, bytes, code, message) in [
        (
            "fixture.pdf",
            b"%PDF-1.7\n".as_slice(),
            "portal_certificate_pdf",
            "当前下载的是 PDF 证书，暂仅支持自动吸收 TXT 文本证书。",
        ),
        (
            "fixture.txt",
            b"<!DoCtYpE html><html>not a certificate</html>".as_slice(),
            "portal_certificate_html",
            "下载到的是网页而非授权证书，请确认已在内置浏览器登录 Pixabay 后重试。",
        ),
        (
            "fixture.txt",
            b"\xff\xfe\x00".as_slice(),
            "portal_certificate_utf8",
            "该文件不是有效 UTF-8 文本，无法作为文本证书导入。",
        ),
        (
            "fixture.txt",
            oversized.as_slice(),
            "portal_certificate_too_large",
            "证书文件超过 256 KiB 上限，未自动导入。",
        ),
        (
            "fixture.txt",
            b"Invalid heading\nAudio File ID: 98124017".as_slice(),
            "portal_invalid_certificate",
            "未识别为 Pixabay 授权证书格式，可在详情栏版权区手动粘贴保存。",
        ),
    ] {
        let err = certificate(&lib, &mut filing, name, bytes).unwrap_err();
        assert_eq!(err.code, code);
        assert_eq!(err.message, message);
        assert!(filing.views().is_empty());
    }
    assert_eq!(fs::read_dir(&lib.root).unwrap().count(), 0);
    assert_eq!(lib.page(Some(&lib.root_id), None, 0, 20).total, 0);
}

#[test]
fn audio_kind_memory_and_same_library_move_preserve_complete_metadata() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    fs::create_dir(lib.root.join("Effects")).unwrap();
    fs::create_dir(lib.root.join("Music")).unwrap();
    let sound = media(&lib, &mut filing, "sound.mp3", SOUND_URL, "独立冲击");
    let music = media(&lib, &mut filing, "music.mp3", MUSIC_URL, "独立旋律");
    assert_eq!(
        (sound.media_type, music.media_type),
        (MediaType::Audio, MediaType::Audio)
    );
    assert_eq!(
        (sound.content_kind, music.content_kind),
        (PortalContentKind::Sfx, PortalContentKind::Music)
    );
    assert!(directory_memory(&lib.state, &lib.root_id)
        .unwrap()
        .is_empty());
    let sound_id = filing
        .archive_remembered(&lib.state, request(&lib, sound, "Effects"))
        .unwrap();
    assert_eq!(
        fs::read(lib.root.join("Effects/sound.mp3")).unwrap(),
        b"sound.mp3"
    );
    assert!(!lib.root.join(UNCATEGORIZED_DIR).exists());
    assert_eq!(inbox_count(&lib), 0);
    let sound_tags = lib.state.db.get_asset_detail(&sound_id).unwrap().tags;
    assert!(sound_tags.iter().any(|tag| tag == "独立冲击"));
    assert!(sound_tags.iter().any(|tag| tag == "音效"));
    assert!(!sound_tags
        .iter()
        .any(|tag| tag == "独立旋律" || tag == "音乐"));
    let music_cert = "PIXABAY CONTENT LICENSE CERTIFICATE\nMusic ID: 98124018\n";
    assert_eq!(
        certificate(&lib, &mut filing, "fixture.txt", music_cert.as_bytes()).unwrap(),
        Ingest::CertificateStored
    );
    let repeat = media(&lib, &mut filing, "repeat.mp3", SOUND_URL, "独立冲击");
    let cancel = CancelToken::new();
    filing
        .archive_default(&lib.state, &repeat.id, &lib.root_id, &cancel)
        .unwrap();
    assert_eq!(
        fs::read(lib.root.join("Effects/repeat.mp3")).unwrap(),
        b"repeat.mp3"
    );
    let music_id = filing
        .archive_default(&lib.state, &music.id, &lib.root_id, &cancel)
        .unwrap();
    let memory = directory_memory(&lib.state, &lib.root_id).unwrap();
    assert_eq!(memory.len(), 1);
    assert_eq!(
        (memory[0].kind, memory[0].rel_dir.as_str()),
        (PortalContentKind::Sfx, "Effects")
    );
    assert_eq!(inbox_count(&lib), 1);

    let ids = std::slice::from_ref(&music_id);
    let db = &lib.state.db;
    db.upsert_note(&music_id, "合成备注".into(), None, &lib.state.device_id)
        .unwrap();
    db.set_asset_rating(ids.to_vec(), 4, &lib.state.device_id)
        .unwrap();
    let rights = db.get_asset_rights(&music_id).unwrap().unwrap();
    assert_eq!(rights.certificate_text, music_cert);
    let mut before = db.get_asset_detail(&music_id).unwrap();
    assert!(before.tags.iter().any(|tag| tag == "独立旋律"));
    assert!(before.tags.iter().any(|tag| tag == "音乐"));
    assert!(!before
        .tags
        .iter()
        .any(|tag| tag == "独立冲击" || tag == "音效"));
    assert_eq!(before.note_body, "合成备注");
    assert_eq!(before.card.rating, 4);
    let source = lib.root.join(UNCATEGORIZED_DIR).join("music.mp3");
    let destination = lib.root.join("Music/music.mp3");
    assert_eq!(fs::read(&source).unwrap(), b"music.mp3");

    fs::write(&destination, b"occupied").unwrap();
    let organize = || move_assets_recorded(&lib.state, &lib.root_id, ids, "Music", true);
    assert!(organize().is_err());
    assert_eq!(fs::read(&destination).unwrap(), b"occupied");
    assert_eq!(fs::read(&source).unwrap(), b"music.mp3");
    assert_eq!(inbox_count(&lib), 1);
    fs::remove_file(&destination).unwrap();
    let receipts = organize().unwrap();
    let [receipt] = receipts.as_slice() else { panic!("expected one move receipt") };
    assert_eq!(
        (&receipt.asset_id, receipt.after.as_str()),
        (&music_id, "Music/music.mp3")
    );
    assert_eq!(receipt.before, format!("{UNCATEGORIZED_DIR}/music.mp3"));
    assert!(!source.exists());
    assert_eq!(fs::read(&destination).unwrap(), b"music.mp3");
    let mut after = db.get_asset_detail(&music_id).unwrap();
    assert!(Path::new(after.abs_path.take().as_deref().unwrap()).ends_with("Music/music.mp3"));
    before.abs_path = None;
    assert_eq!(after, before);
    assert_eq!(db.get_asset_rights(&music_id).unwrap().unwrap(), rights);
    assert_eq!(inbox_count(&lib), 0);
}

#[test]
fn cleared_or_missing_remembered_folder_falls_back_to_inbox() {
    for clear in [true, false] {
        let lib = Library::new();
        let mut filing = FilingService::default();
        let folder = lib.root.join("Remembered");
        fs::create_dir(&folder).unwrap();
        let seed = media(&lib, &mut filing, "seed.mp3", SOUND_URL, "音效");
        filing
            .archive_remembered(&lib.state, request(&lib, seed, "Remembered"))
            .unwrap();
        if clear {
            clear_directory_memory(&lib.state, &lib.root_id, PortalContentKind::Sfx).unwrap();
            assert!(directory_memory(&lib.state, &lib.root_id)
                .unwrap()
                .is_empty());
        } else {
            // Simulate an external folder rename without updating the index or preferences.
            fs::rename(&folder, lib.root.join("PreviouslyRemembered")).unwrap();
        }
        let next = media(&lib, &mut filing, "next.mp3", SOUND_URL, "音效");
        filing
            .archive_default(&lib.state, &next.id, &lib.root_id, &CancelToken::new())
            .unwrap();
        assert_eq!(
            fs::read(lib.root.join(UNCATEGORIZED_DIR).join("next.mp3")).unwrap(),
            b"next.mp3"
        );
        assert!(!folder.join("next.mp3").exists());
        assert_eq!(inbox_count(&lib), 1);
    }
}
