// 职责：离线回归 Pixabay 列表页媒体、弹窗回填和证书配对。
// 输入：合成媒体、弹窗只读结果、TXT 证书及临时素材库。
// 输出：列表编号、刷新信号、精准配对、持久化及不覆盖断言。
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;
#[allow(dead_code)]
#[path = "support/stage4e_portal.rs"]
mod support;

use std::{fs, sync::Arc};

use clipex_lib::{
    cancel::CancelToken,
    models::{PortalContentKind, PortalDownloadView},
    portal::{
        filing::{FilingService, Ingest},
        pixabay_modal::PixabayDownload,
        sites,
        transfer::{FinishedDownload, PageMetadata},
    },
};
use serde_json::json;
use stage1::Library;
use url::Url;

const LIST: &str = "https://pixabay.com/music/";
const DETAIL: &str = "https://pixabay.com/music/sampleartist-winter-track-642079/";
const ROUTE: &str = "https://pixabay.com/music/downloads/license/opaque-token/";
const TEXT: &str = "PIXABAY LICENSE CERTIFICATE\nAudio File ID:\n642079\n\
    Licensor's Username:\ncert-account\n\
    Audio File URL:\nhttps://pixabay.com/music/sampleartist-winter-track-642079/\n";

fn staged(lib: &Library, filename: &str, body: &[u8]) -> FinishedDownload {
    let path = lib
        .state
        .data_dir
        .join(format!("{}.part", uuid::Uuid::new_v4()));
    fs::write(&path, body).unwrap();
    FinishedDownload {
        site: sites::normalize_builtin("pixabay").unwrap(),
        page_url: LIST.into(),
        suggested_name: filename.into(),
        path,
        metadata: PageMetadata::default(),
        mock: false,
    }
}

fn queue(
    lib: &Library,
    filing: &mut FilingService,
    filename: &str,
) -> (PortalDownloadView, Arc<PixabayDownload>) {
    let mut media = staged(lib, filename, filename.as_bytes());
    let original = clipex_lib::portal::metadata::derive(
        &media.site,
        &media.page_url,
        &media.suggested_name,
        &media.metadata,
        false,
    )
    .unwrap();
    let download = Arc::new(PixabayDownload::new(original.source_asset_id));
    media.metadata.pixabay_download = Some(download.clone());
    let Ingest::Queued(id) = filing.ingest(&lib.state, media).unwrap() else {
        panic!("expected queued media");
    };
    (
        filing
            .views()
            .into_iter()
            .find(|item| item.id == id)
            .unwrap(),
        download,
    )
}

#[test]
fn list_modal_refreshes_only_its_card_and_certificate_supplies_missing_detail() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    let (item, download) = queue(&lib, &mut filing, "sampleartist-winter-track-642079.mp3");
    let (other, _) = queue(&lib, &mut filing, "unrelated_764209.mp3");
    assert_eq!(item.content_kind, PortalContentKind::Music);
    assert_eq!(item.source_asset_id, "642079");
    assert_eq!(other.source_asset_id, "764209");
    assert!(item.author_name.is_empty() && item.source_url.is_empty());

    let modal = json!({
        "author": " Milosz   Pawski ",
        "routes": [{ "href": ROUTE, "dialog": true, "labeled": true }]
    })
    .to_string();
    let page = Url::parse(LIST).unwrap();
    assert_eq!(
        download
            .certificate_url(&page, &modal)
            .as_ref()
            .map(Url::as_str),
        Some(ROUTE)
    );
    for (route, dialog) in [
        (ROUTE, false),
        (
            "https://www.pixabay.com/music/downloads/license/opaque-token/",
            true,
        ),
        (
            "https://pixabay.com.example.org/license/opaque-token/",
            true,
        ),
        (
            "https://pixabay.com/license/opaque-token?audio_id=764209",
            true,
        ),
    ] {
        let probe = json!({ "routes": [{ "href": route, "dialog": dialog }] });
        assert!(download
            .certificate_url(&page, &probe.to_string())
            .is_none());
    }
    assert!(filing
        .apply_pixabay_modal(&lib.state, &download, &page, &modal)
        .unwrap()
        .is_some());
    assert!(filing
        .apply_pixabay_modal(&lib.state, &download, &page, &modal)
        .unwrap()
        .is_none());
    assert_eq!(filing.views()[0].author_name, "Milosz Pawski");
    assert!(filing.views()[1].author_name.is_empty());

    let mut wrong = staged(
        &lib,
        "wrong.txt",
        TEXT.replace("642079", "764209").as_bytes(),
    );
    wrong.metadata.automatic_certificate_asset_id = Some("642079".into());
    assert_eq!(
        filing.ingest(&lib.state, wrong).unwrap_err().code,
        "portal_invalid_certificate"
    );
    let mut cert = staged(&lib, "opaque.txt", TEXT.as_bytes());
    cert.metadata.automatic_certificate_asset_id = Some("642079".into());
    assert_eq!(
        filing.ingest(&lib.state, cert).unwrap(),
        Ingest::CertificateStored
    );
    let views = filing.views();
    assert!(!views[1].has_certificate);
    assert!(views[0].has_certificate);
    assert_eq!(views[0].source_url, DETAIL);
    let id = filing
        .archive(&lib.state, support::request(&lib, views[0].clone(), ""))
        .unwrap();
    let rights = lib.state.db.get_asset_rights(&id).unwrap().unwrap();
    assert_eq!(rights.author_name, "Milosz Pawski");
    assert_eq!(rights.source_url, DETAIL);
    assert_eq!(rights.certificate_text, TEXT);
}

#[test]
fn late_metadata_works_before_ingest_and_after_silent_filing() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    let page = Url::parse(LIST).unwrap();
    for (before_ingest, author) in [(true, "Before"), (false, "After")] {
        let download = Arc::new(PixabayDownload::new("642079".into()));
        let modal =
            json!({ "author": author, "source_url": format!("{DETAIL}?ref=modal") }).to_string();
        if before_ingest {
            assert!(filing
                .apply_pixabay_modal(&lib.state, &download, &page, &modal)
                .unwrap()
                .is_none());
        }
        let mut media = staged(&lib, &format!("{author}-642079.mp3"), author.as_bytes());
        media.metadata.pixabay_download = Some(download.clone());
        let Ingest::Queued(id) = filing.ingest(&lib.state, media).unwrap() else {
            panic!("expected queued media");
        };
        let asset = filing
            .archive_default(&lib.state, &id, &lib.root_id, &CancelToken::new())
            .unwrap();
        if !before_ingest {
            let change = filing
                .apply_pixabay_modal(&lib.state, &download, &page, &modal)
                .unwrap()
                .unwrap();
            assert_eq!(change.asset_id.as_deref(), Some(asset.as_str()));
        }
        let rights = lib.state.db.get_asset_rights(&asset).unwrap().unwrap();
        assert_eq!(rights.author_name, author);
        assert_eq!(rights.source_url, DETAIL);
    }
}

#[test]
fn manual_txt_falls_back_to_one_queued_pixabay_item_and_fills_missing_fields() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    let (item, _) = queue(&lib, &mut filing, "sampleartist-winter-track-642079.mp3");
    let text = "PIXABAY LICENSE CERTIFICATE\nLicensor's Username:\ncert-account\n";
    let artifact = staged(&lib, "license.txt", text.as_bytes());
    assert_eq!(
        filing.ingest(&lib.state, artifact).unwrap(),
        Ingest::CertificateStored
    );
    assert_eq!(filing.views()[0].id, item.id);
    assert_eq!(filing.views()[0].author_name, "cert-account");
    assert!(filing.views()[0].has_certificate);
}
