// 职责：离线验证素材网来源推断、即时索引、安全归档与证书绑定顺序。
// 输入：合成下载、临时挂载库与 SQLite，不联网、不启动浏览器。
// 输出：来源、无覆盖及无越界、索引可见性、版权和失败回滚断言。
#[path = "support/stage4d_portal_safety.rs"]
mod safety;
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;

use std::{fs, path::PathBuf};

use clipex_lib::{
    cancel::CancelToken,
    models::{LicenseStatus, MediaType, PortalArchiveRequest, PortalDestination, PortalSite},
    portal::{
        filing::{FilingService, Ingest},
        metadata, sites,
        transfer::{FinishedDownload, PageMetadata},
    },
};
use stage1::Library;

const URL: &str = "https://pixabay.com/sound-effects/cinematic-whoosh-248192/";
const CERT: &str =
    "PIXABAY CONTENT LICENSE CERTIFICATE\n\nSound Effect ID: 248192\n\n离线授权样本。\n";

fn stage(lib: &Library, name: &str, bytes: &[u8]) -> PathBuf {
    let stage = lib.state.data_dir.join("portal-fixtures");
    fs::create_dir_all(&stage).unwrap();
    let path = stage.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn download(name: &str, url: &str, path: PathBuf) -> FinishedDownload {
    FinishedDownload {
        site: sites::normalize_builtin("pixabay").unwrap(),
        page_url: url.into(),
        suggested_name: name.into(),
        path,
        metadata: PageMetadata {
            author: "Fixture Author".into(),
            tags: vec!["Rain".into(), "rain".into(), "sound effects".into()],
            ..Default::default()
        },
        mock: false,
    }
}

fn enqueue(filing: &mut FilingService, lib: &Library, staged: PathBuf) {
    let media = download("pixabay-248192-cinematic-whoosh.mp3", URL, staged);
    assert!(matches!(
        filing.ingest(&lib.state, media).unwrap(),
        Ingest::Queued(_)
    ));
}

fn request(filing: &FilingService, lib: &Library) -> PortalArchiveRequest {
    let item = filing.views().into_iter().next().unwrap();
    PortalArchiveRequest {
        id: item.id,
        stem: item.stem,
        destination: PortalDestination {
            root_id: lib.root_id.clone(),
            rel_dir: String::new(),
        },
        tags: item.tags,
        author_name: item.author_name,
        license_status: item.license_status,
        license_label: item.license_label,
    }
}

fn certificate(filing: &mut FilingService, lib: &Library) -> Ingest {
    let path = stage(lib, "certificate", CERT.as_bytes());
    let result = filing
        .ingest(&lib.state, download("certificate.txt", URL, path.clone()))
        .unwrap();
    assert!(!path.exists());
    result
}

#[test]
fn trusted_sites_have_stable_asset_keys_and_conservative_rights() {
    assert_eq!(sites::builtins().len(), 9);
    for (id, url) in [
        ("myinstants", "https://www.myinstants.com/en/index/us/"),
        ("pinterest", "https://www.pinterest.com/"),
    ] {
        let site = sites::normalize_builtin(id).unwrap();
        assert_eq!(site.url, url);
        let view =
            metadata::derive(&site, url, "sample.mp3", &PageMetadata::default(), false).unwrap();
        assert_eq!(view.source_url, url);
        assert_eq!(view.license_status, LicenseStatus::Unverified);
        assert!(!view.has_certificate);
    }
    for (site, url, id) in [
        ("pixabay", URL, "248192"),
        (
            "pexels",
            "https://www.pexels.com/video/mountain-1324/",
            "1324",
        ),
        (
            "mixkit",
            "https://mixkit.co/free-stock-music/river-in-the-rain-321/",
            "river-in-the-rain-321",
        ),
        (
            "freesound",
            "https://freesound.org/people/user/sounds/4930/",
            "4930",
        ),
        (
            "freepd",
            "https://freepd.com/music/Example%20Track.mp3",
            "Example Track",
        ),
        (
            "unsplash",
            "https://unsplash.com/photos/tree-A7HABCdEFg0",
            "A7HABCdEFg0",
        ),
        (
            "openverse",
            "https://openverse.org/audio/4681e257-a814-4633-8fc7-ac2a27f5865e",
            "4681e257-a814-4633-8fc7-ac2a27f5865e",
        ),
    ] {
        let site = sites::normalize_builtin(site).unwrap();
        let meta = PageMetadata {
            license_url: "https://creativecommons.org/licenses/by/4.0/".into(),
            ..Default::default()
        };
        let view = metadata::derive(&site, url, "asset.mp3", &meta, false).unwrap();
        assert_eq!(view.source_asset_id, id, "{}", site.id);
        assert_eq!(view.extension, ".mp3");
        let expected = if matches!(site.id.as_str(), "openverse" | "freesound") {
            LicenseStatus::AttributionRequired
        } else {
            LicenseStatus::RoyaltyFree
        };
        assert_eq!(view.license_status, expected);
    }
    let site = sites::normalize_builtin("freesound").unwrap();
    let meta = PageMetadata {
        license_url: "https://creativecommons.org/licenses/by-nc/4.0/".into(),
        ..Default::default()
    };
    let view = metadata::derive(
        &site,
        "https://freesound.org/sounds/42/",
        "sample.wav",
        &meta,
        false,
    )
    .unwrap();
    assert_eq!(view.license_status, LicenseStatus::Unverified);
    let custom = PortalSite {
        id: "custom-example".into(),
        name: "Example".into(),
        url: "https://media.example.com/".into(),
    };
    let view = metadata::derive(
        &custom,
        "https://media.example.com/audio/123?secret=redacted#fragment",
        "sample.wav",
        &meta,
        false,
    )
    .unwrap();
    assert!(view.source_asset_id.is_empty());
    assert_eq!(view.source_url, "https://media.example.com/audio/123");
    assert_eq!(view.license_status, LicenseStatus::Unverified);
}

#[test]
fn archive_does_not_overwrite_and_is_immediately_queryable() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    let staged = stage(&lib, "media", b"fresh-media");
    enqueue(&mut filing, &lib, staged.clone());
    let view = filing.views().remove(0);
    assert_eq!(view.stem, "cinematic-whoosh");
    assert!(!serde_json::to_string(&view)
        .unwrap()
        .contains("portal-fixtures"));
    let dir = lib.root.join("Sound");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("cinematic-whoosh.mp3"), b"existing").unwrap();
    let mut req = request(&filing, &lib);
    req.destination.rel_dir = "Sound".into();
    req.author_name = "Edited Author".into();
    let id = filing.archive(&lib.state, req).unwrap();
    assert!(!staged.exists());
    assert_eq!(
        fs::read(dir.join("cinematic-whoosh.mp3")).unwrap(),
        b"existing"
    );
    assert_eq!(
        fs::read(dir.join("cinematic-whoosh (1).mp3")).unwrap(),
        b"fresh-media"
    );
    let card = lib.card("cinematic-whoosh (1).mp3");
    assert_eq!(card.asset_id, id);
    assert_eq!(card.media_type, Some(MediaType::Audio));
    assert_eq!(card.ext.as_deref(), Some("mp3"));
    let rights = lib.state.db.get_asset_rights(&id).unwrap().unwrap();
    assert_eq!(rights.source_asset_id, "248192");
    assert_eq!(rights.author_name, "Edited Author");
    assert!(rights.downloaded_at.is_some());
    assert_eq!(lib.state.db.list_tags().unwrap().len(), 3);
}

#[test]
fn certificate_binds_in_all_three_arrival_orders_and_refuses_ambiguity() {
    for order in 0..3 {
        let lib = Library::new();
        let mut filing = FilingService::default();
        if order == 0 {
            assert_eq!(certificate(&mut filing, &lib), Ingest::CertificateStored);
        }
        enqueue(&mut filing, &lib, stage(&lib, "media", b"sample"));
        if order == 1 {
            assert_eq!(certificate(&mut filing, &lib), Ingest::CertificateStored);
        }
        assert_eq!(filing.views()[0].has_certificate, order != 2);
        let id = filing.archive(&lib.state, request(&filing, &lib)).unwrap();
        if order == 2 {
            assert_eq!(
                certificate(&mut filing, &lib),
                Ingest::CertificateBound {
                    root_id: Some(lib.root_id.clone()),
                    asset_id: id.clone()
                }
            );
        }
        let rights = lib.state.db.get_asset_rights(&id).unwrap().unwrap();
        assert_eq!(rights.certificate_text, CERT);
        assert!(rights.certificate_saved_at.is_some());
    }
    let lib = Library::new();
    let mut filing = FilingService::default();
    for name in ["media1", "media2"] {
        enqueue(&mut filing, &lib, stage(&lib, name, name.as_bytes()));
    }
    let error = |filing: &mut FilingService| {
        let path = stage(&lib, "certificate", CERT.as_bytes());
        let err = filing
            .ingest(&lib.state, download("certificate.txt", URL, path.clone()))
            .unwrap_err();
        assert_eq!(err.code, "rights_source_ambiguous");
        assert!(!path.exists());
    };
    error(&mut filing);
    for _ in 0..2 {
        filing.archive(&lib.state, request(&filing, &lib)).unwrap();
    }
    error(&mut filing);
}

#[test]
fn invalid_targets_and_failed_transactions_leave_no_published_file() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    let staged = stage(&lib, "media", b"sample");
    enqueue(&mut filing, &lib, staged.clone());
    for rel_dir in ["../", ".clipex_trash", "missing", "C:/Windows"] {
        let mut req = request(&filing, &lib);
        req.destination.rel_dir = rel_dir.into();
        assert_eq!(
            filing.archive(&lib.state, req).unwrap_err().code,
            "portal_invalid_target"
        );
    }
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(filing
        .archive_with_cancel(&lib.state, request(&filing, &lib), &cancel)
        .is_err());
    lib.state.db.writer().execute(|conn| {
        conn.execute_batch("CREATE TRIGGER reject_portal BEFORE INSERT ON asset_rights BEGIN SELECT RAISE(ABORT,'test rollback'); END;")
    }).unwrap();
    assert!(filing.archive(&lib.state, request(&filing, &lib)).is_err());
    assert_eq!(fs::read_dir(&lib.root).unwrap().count(), 0);
    assert_eq!(lib.page(Some(&lib.root_id), None, 0, 20).total, 0);
    assert!(lib.state.db.list_tags().unwrap().is_empty());
    assert!(staged.exists());
    filing.discard(&request(&filing, &lib).id).unwrap();
    assert!(!staged.exists());
}
