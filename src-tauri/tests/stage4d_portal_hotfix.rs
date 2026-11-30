// 职责：验证素材网浏览器 URL 与 STEP 12-B 版权校验使用不同边界。
// 输入：不联网的合成 URL、下载文件和临时挂载库。
// 输出：浏览器 URL 上限及媒体可归档而未验证链接不入库的断言。
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;

use std::fs;

use clipex_lib::{
    models::{PortalArchiveRequest, PortalDestination},
    portal::{
        filing::{FilingService, Ingest},
        sites,
        transfer::{FinishedDownload, PageMetadata},
    },
};
use stage1::Library;

#[test]
fn browser_urls_accept_escaped_spaces_and_enforce_byte_limit() {
    let base = "https://cdn.example.org/Audio%20Track.mp3?signature=";
    let exact = format!("{base}{}", "x".repeat(16_384 - base.len()));
    assert_eq!(sites::validate_custom_url(&exact).unwrap().as_str(), exact);
    assert!(sites::validate_custom_url(&format!("{exact}x")).is_err());
    let unicode = format!("{base}{}", "文".repeat(5_462));
    assert!(unicode.chars().count() < 16_384);
    assert!(sites::validate_custom_url(&unicode).is_err());
}

#[test]
fn browser_urls_reject_unsafe_schemes_user_info_and_raw_whitespace() {
    for raw in [
        "https:///example.org/",
        "https://@example.org/",
        "https://user:pass@example.org/",
        "https://example.org/a b",
        "https://example.org/a\tb",
        "https://example.org/a\nb",
        "https://example.org/a\u{0085}b",
        "https://example.org/a\u{00a0}b",
        "https://example.org/a\\b",
        " https://example.org/audio",
        "https://example.org/audio\0",
        "https://example.org/audio\x7f",
        "http://example.org/",
        "file:///C:/media.mp3",
        "data:audio/mpeg;base64,AA==",
        "javascript:window.close()",
    ] {
        assert!(sites::validate_custom_url(raw).is_err(), "{raw:?}");
    }
}

#[test]
fn browser_valid_rights_invalid_downloads_are_still_archived() {
    let library = Library::new();
    let mut service = FilingService::default();
    let detail_url = "https://pixabay.com/music/sample-42/";
    let query_url = format!("{detail_url}?q={}", "x".repeat(3_000));
    for (platform, raw, filename, expected_source_id, expected_source_url) in [
        (
            "freepd",
            "https://freepd.com/music/Example%20Track.mp3",
            "Example Track.mp3",
            "Example Track",
            "",
        ),
        ("pixabay", query_url.as_str(), "sample.mp3", "42", ""),
    ] {
        assert!(sites::validate_custom_url(raw).is_ok());
        let staged = library.state.data_dir.join("portal-hotfix.part");
        fs::write(&staged, b"synthetic offline media").unwrap();
        let download = FinishedDownload {
            site: sites::normalize_builtin(platform).unwrap(),
            page_url: raw.into(),
            suggested_name: filename.into(),
            path: staged.clone(),
            metadata: PageMetadata::default(),
            mock: false,
        };
        let Ingest::Queued(id) = service.ingest(&library.state, download).unwrap() else {
            panic!("media must enter the filing queue");
        };
        let item = service.views().remove(0);
        assert_eq!(item.id, id);
        assert_eq!(item.source_url, expected_source_url);
        assert_eq!(item.source_asset_id, expected_source_id);
        let request = PortalArchiveRequest {
            id,
            stem: item.stem,
            destination: PortalDestination {
                root_id: library.root_id.clone(),
                rel_dir: String::new(),
            },
            tags: item.tags,
            author_name: item.author_name,
            license_status: item.license_status,
            license_label: item.license_label,
        };
        let asset_id = service.archive(&library.state, request).unwrap();
        assert!(!staged.exists());
        assert_eq!(library.card(filename).asset_id, asset_id);
        assert_eq!(
            fs::read(library.root.join(filename)).unwrap(),
            b"synthetic offline media"
        );
        let rights = library
            .state
            .db
            .get_asset_rights(&asset_id)
            .unwrap()
            .unwrap();
        assert_eq!(rights.source_url, expected_source_url);
        assert_eq!(rights.source_asset_id, expected_source_id);
        assert!(rights.downloaded_at.is_some());
    }
}
