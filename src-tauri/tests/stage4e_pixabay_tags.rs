// 职责：离线回归 Pixabay 标签锁行、多信号与详情兜底回填。
// 输入：单进程 Node DOM 双语样本、随机环回端口和隔离的临时素材库。
// 输出：行归属、清洗、请求次数、主窗刷新与标签持久化断言。
#![cfg(windows)]

#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;
#[allow(dead_code)]
#[path = "support/stage4e_portal.rs"]
mod support;

use std::{fs, path::Path, process::Command, sync::Arc};

use clipex_lib::{
    cancel::CancelToken,
    models::PortalDownloadView,
    portal::{
        filing::{FilingService, Ingest},
        pixabay_modal::PixabayDownload,
        pixabay_tags::clean,
        sites,
        transfer::{FinishedDownload, PageMetadata},
    },
};
use serde::Deserialize;
use stage1::Library;
use url::Url;

#[derive(Deserialize)]
struct Scan {
    tags: Vec<String>,
    tag_source_url: String,
}

#[derive(Deserialize)]
struct LocaleFixture {
    locale: String,
    page: String,
    row: Scan,
    unrelated: Scan,
    detail: Scan,
    compact: Scan,
    fetched: Vec<String>,
    gets: u32,
}

fn ingest(
    lib: &Library,
    filing: &mut FilingService,
    page: &Url,
    id: &str,
    mock: bool,
) -> (String, Arc<PixabayDownload>) {
    let path = lib.state.data_dir.join(format!("{id}.part"));
    fs::write(&path, format!("synthetic audio {id}")).unwrap();
    let media = Arc::new(PixabayDownload::new(id.into()));
    let artifact = FinishedDownload {
        site: sites::normalize_builtin("pixabay").unwrap(),
        page_url: page.to_string(),
        suggested_name: format!("track-{id}.mp3"),
        path,
        metadata: PageMetadata {
            pixabay_download: Some(media.clone()),
            ..PageMetadata::default()
        },
        mock,
    };
    let Ingest::Queued(item) = filing.ingest(&lib.state, artifact).unwrap() else {
        panic!("expected queued audio");
    };
    (item, media)
}

fn card(filing: &FilingService, id: &str) -> PortalDownloadView {
    filing
        .views()
        .into_iter()
        .find(|item| item.id == id)
        .unwrap()
}

fn count(lib: &Library, tag: &str) -> u32 {
    lib.state
        .db
        .list_tags()
        .unwrap()
        .into_iter()
        .find(|entry| entry.tag == tag)
        .map_or(0, |entry| entry.asset_count)
}

#[test]
fn real_dom_is_scoped_and_bounded_fallback_refreshes_queue_and_silent_assets() {
    let output = Command::new("node.exe")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/pixabay_tags_browser.mjs"))
        .output()
        .expect("Node.js 22+ is required for the offline DOM fixture");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let fixtures: [LocaleFixture; 2] = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        fixtures.each_ref().map(|sample| sample.locale.as_str()),
        ["en", "zh"]
    );
    for fixture in fixtures {
        verify_locale(fixture);
    }
}

fn verify_locale(fixture: LocaleFixture) {
    let page = Url::parse(&fixture.page).unwrap();
    let (list_path, row, unrelated, [festive, christmas, holiday]) = match fixture.locale.as_str() {
        "en" => (
            "/music/",
            ["christmas", "festive"],
            ["cyberpunk", "dark"],
            ["festive", "christmas", "holiday"],
        ),
        "zh" => (
            "/zh/music/",
            ["圣诞", "节日"],
            ["赛博朋克", "黑暗"],
            ["节日", "圣诞", "假日"],
        ),
        other => panic!("Unexpected fixture locale: {other}"),
    };
    assert_eq!(page.host_str(), Some("127.0.0.1"));
    assert_eq!(page.path(), list_path);
    assert_eq!(clean(&fixture.row.tags), row);
    assert_eq!(clean(&fixture.unrelated.tags), unrelated);
    assert_eq!(
        fixture.row.tag_source_url,
        page.join("winter-642079/").unwrap().as_str()
    );
    assert!(fixture.compact.tags.is_empty());
    let (first, breadcrumb, keyword, detail_tags) = if fixture.locale == "en" {
        (
            "Christmas",
            "Acoustic",
            "snow",
            [
                "christmas",
                "festive",
                "winter",
                "jazz",
                "cozy",
                "piano",
                "holiday",
                "orchestral",
            ],
        )
    } else {
        (
            "圣诞",
            "原声",
            "雪",
            [
                "圣诞",
                "节日",
                "冬季",
                "爵士",
                "温馨",
                "钢琴",
                "假日",
                "管弦乐",
            ],
        )
    };
    assert_eq!(fixture.detail.tags.first().map(String::as_str), Some(first));
    assert!(fixture.detail.tags.iter().any(|tag| tag == breadcrumb));
    assert!(fixture.detail.tags.iter().any(|tag| tag == keyword));
    assert!(!fixture
        .detail
        .tags
        .iter()
        .any(|tag| ["navigation", "footer", "next", "site wide"].contains(&tag.as_str())));
    assert_eq!(clean(&fixture.detail.tags), detail_tags);
    assert_eq!(
        clean(
            &[
                " Pixabay ",
                "free-download",
                "Royalty Free",
                "no copyright",
                "sound effect",
                "Music",
                " SOUND ",
                "免费下载",
                "免版税",
                "无版权",
                "<b>Markup</b>",
                "Warm   Strings",
                "warm strings"
            ]
            .map(String::from)
        ),
        ["warm strings"]
    );
    assert_eq!(fixture.gets, 1);
    assert_eq!(clean(&fixture.fetched), [festive, christmas, holiday]);

    let lib = Library::new();
    let mut filing = FilingService::default();
    let (item, media) = ingest(&lib, &mut filing, &page, "777001", true);
    let (other, _) = ingest(&lib, &mut filing, &page, "999001", true);
    assert!(media
        .claim_tag_detail(&page, &fixture.row.tag_source_url, true)
        .is_none());
    assert!(media
        .claim_tag_detail(
            &page,
            &format!("http://127.0.0.1:1{list_path}compact-777001/"),
            true,
        )
        .is_none());
    assert_eq!(
        media
            .claim_tag_detail(&page, &fixture.compact.tag_source_url, true)
            .unwrap()
            .as_str(),
        fixture.compact.tag_source_url
    );
    assert!(media
        .claim_tag_detail(&page, &fixture.compact.tag_source_url, true)
        .is_none());
    assert!(filing
        .apply_pixabay_tags(
            &lib.state,
            &media,
            &page,
            &fixture.compact.tag_source_url,
            &fixture.fetched[..2],
            true
        )
        .unwrap()
        .is_some());
    assert_eq!(card(&filing, &item).tags, ["音乐", festive, christmas]);
    assert_eq!(card(&filing, &other).tags, ["音乐"]);

    // The card submits its draft over the latest snapshot: remove one old tag, keep the manual
    // addition, and accept the newly arrived tag before committing the edited request.
    let mut request = support::request(&lib, card(&filing, &item), "");
    request.tags.retain(|tag| tag != festive);
    request.tags.push("manual".into());
    assert!(filing
        .apply_pixabay_tags(&lib.state, &media, &page, "", &fixture.fetched, true)
        .unwrap()
        .is_some());
    let latest = card(&filing, &item);
    assert_eq!(latest.tags, ["音乐", festive, christmas, holiday]);
    request
        .tags
        .extend(latest.tags.into_iter().filter(|tag| tag == holiday));
    filing.archive(&lib.state, request).unwrap();
    assert_eq!(count(&lib, festive), 0);
    assert_eq!(count(&lib, "manual"), 1);
    assert_eq!(count(&lib, christmas), 1);
    assert_eq!(count(&lib, holiday), 1);

    let lib = Library::new();
    let mut filing = FilingService::default();
    let (item, media) = ingest(&lib, &mut filing, &page, "777001", true);
    let asset = filing
        .archive_default(&lib.state, &item, &lib.root_id, &CancelToken::new())
        .unwrap();
    lib.state
        .db
        .batch_update_tags(
            vec![asset.clone()],
            vec!["manual".into()],
            Vec::new(),
            &lib.state.device_id,
        )
        .unwrap();
    let refresh = filing
        .apply_pixabay_tags(
            &lib.state,
            &media,
            &page,
            &fixture.compact.tag_source_url,
            &fixture.fetched,
            true,
        )
        .unwrap()
        .unwrap();
    assert_eq!(refresh.asset_id.as_deref(), Some(asset.as_str()));
    assert_eq!(refresh.root_id.as_deref(), Some(lib.root_id.as_str()));
    for tag in [festive, christmas, holiday, "manual", "音乐"] {
        assert_eq!(count(&lib, tag), 1, "{tag}");
    }
    assert!(filing
        .apply_pixabay_tags(&lib.state, &media, &page, "", &fixture.fetched, true)
        .unwrap()
        .is_none());
}
