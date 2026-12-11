// 职责：验证旧授权记录与新素材网回执自动点亮音视频版权标识。
// 输入：临时库、历史来源、合成下载与选中的版权筛选条件。
// 输出：卡片、详情和筛选一致，证书与人工覆盖可独立修改。
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;

use std::fs;

use clipex_lib::{
    cancel::CancelToken,
    models::{
        AssetCardQuery, CopyrightStatus, LicenseStatus, SaveAssetRightsRequest,
        SetAssetCopyrightStatusesRequest,
    },
    portal::{
        filing::{FilingService, Ingest},
        sites,
        transfer::{FinishedDownload, PageMetadata},
    },
};
use stage1::Library;

use CopyrightStatus::*;

fn query(lib: &Library, statuses: Option<Vec<Option<CopyrightStatus>>>) -> Vec<String> {
    let page = lib
        .state
        .db
        .list_asset_cards(AssetCardQuery {
            root_id: Some(lib.root_id.clone()),
            copyright_statuses: statuses,
            limit: 50,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total as usize, page.items.len());
    page.items.into_iter().map(|card| card.asset_id).collect()
}

#[test]
fn historical_pixabay_source_and_certificate_drive_effective_badge_without_copying_metadata() {
    let lib = Library::new();
    for file in ["sound.wav", "neutral.mp4", "picture.png"] {
        fs::write(lib.root.join(file), file).unwrap();
    }
    lib.scan(false);
    let sound = lib.card("sound.wav").asset_id;
    let neutral = lib.card("neutral.mp4").asset_id;
    let image = lib.card("picture.png").asset_id;
    let db = &lib.state.db;
    let request = SaveAssetRightsRequest {
        asset_id: sound.clone(),
        source_platform: "pixabay".into(),
        source_url: "https://pixabay.com/zh/sound-effects/recording-1234/".into(),
        license_status: LicenseStatus::RoyaltyFree,
        ..Default::default()
    };
    let save = |draft| db.save_asset_rights(draft, &lib.state.device_id).unwrap();
    save(request.clone());
    let view = || db.get_asset_detail(&sound).unwrap().card;
    assert_eq!(view().copyright_status, Some(LicensedMissingCert));
    assert_eq!(view().copyright_status_manual, None);
    assert_eq!(view().copyright_source.as_deref(), Some("pixabay"));
    assert_eq!(query(&lib, Some(vec![Some(LicensedMissingCert)])), [sound.as_str()]);
    assert_eq!(query(&lib, Some(vec![None])), [neutral.as_str()]);

    save(SaveAssetRightsRequest {
        certificate_text: Some("stored license proof".into()),
        ..request.clone()
    });
    save(SaveAssetRightsRequest {
        asset_id: image.clone(),
        certificate_text: Some("image proof".into()),
        ..Default::default()
    });
    assert_eq!(view().copyright_status, Some(LicensedWithCert));
    assert_eq!(
        db.get_asset_detail(&image).unwrap().card.copyright_status,
        None
    );
    assert_eq!(query(&lib, Some(vec![Some(LicensedWithCert)])), [sound.as_str()]);
    assert!(query(&lib, Some(vec![Some(LicensedMissingCert)])).is_empty());

    let override_badge = |status| {
        db.set_asset_copyright_statuses(
            SetAssetCopyrightStatusesRequest {
                asset_ids: vec![sound.clone()],
                copyright_status: status,
            },
            &lib.state.device_id,
        )
        .unwrap()
    };
    override_badge(Some(Copyrighted));
    assert_eq!(view().copyright_status, Some(Copyrighted));
    assert_eq!(view().copyright_status_manual, Some(Copyrighted));
    override_badge(None);
    assert_eq!(view().copyright_status, Some(LicensedWithCert));
    assert_eq!(view().copyright_status_manual, None);
    save(SaveAssetRightsRequest {
        certificate_text: Some(String::new()),
        ..request
    });
    assert_eq!(view().copyright_status, Some(LicensedMissingCert));
    assert_eq!(lib.card("sound.wav"), view());
    let spoofed = SaveAssetRightsRequest {
        asset_id: sound.clone(),
        source_platform: "pixabay".into(),
        source_url: "https://pixabay.com.example.org/sound-effects/recording-1234/".into(),
        source_asset_id: "1234".into(),
        license_status: LicenseStatus::RoyaltyFree,
        license_label: "Pixabay Content License".into(),
        downloaded_at: Some(1_700_000_000_000),
        ..Default::default()
    };
    save(spoofed);
    assert_eq!(view().copyright_status, Some(UnknownPending));
}

#[test]
fn browser_filing_uses_material_level_source_and_keeps_uncertain_downloads_pending() {
    let lib = Library::new();
    let mut filing = FilingService::default();
    let archive =
        |filing: &mut FilingService, site: &str, url: &str, filename: &str, license_url: &str| {
            let path = lib.state.data_dir.join(filename);
            fs::write(&path, url).unwrap();
            let download = FinishedDownload {
                site: sites::normalize_builtin(site).unwrap(),
                page_url: url.into(),
                suggested_name: filename.into(),
                path,
                metadata: PageMetadata {
                    license_url: String::from(license_url),
                    ..Default::default()
                },
                mock: false,
            };
            let Ingest::Queued(id) = filing.ingest(&lib.state, download).unwrap() else {
                panic!("expected queued download")
            };
            let asset = filing
                .archive_default(&lib.state, &id, &lib.root_id, &CancelToken::new())
                .unwrap();
            let card = lib.state.db.get_asset_detail(&asset).unwrap().card;
            assert_eq!(card.copyright_status_manual, None);
            (asset, card.copyright_status)
        };
    for (site, url, name, license, expected) in [
        (
            "pexels",
            "https://www.pexels.com/video/falls-1234/",
            "falls.mp4",
            "",
            CopyrightFree,
        ),
        (
            "freepd",
            "https://freepd.com/music/Sample.mp3",
            "sample.mp3",
            "",
            CopyrightFree,
        ),
        (
            "freesound",
            "https://freesound.org/people/a/sounds/1234/",
            "zap.wav",
            "https://creativecommons.org/publicdomain/zero/1.0/",
            CopyrightFree,
        ),
        (
            "mixkit",
            "https://mixkit.co/free-stock-video/day-12/",
            "day.mp4",
            "",
            UnknownPending,
        ),
        (
            "pexels",
            "https://www.pexels.com/search/video/",
            "search.mp4",
            "",
            UnknownPending,
        ),
        (
            "pixabay",
            "https://pixabay.com/sound-effects/hit-1234/",
            "hit.wav",
            "",
            LicensedMissingCert,
        ),
    ] {
        let (asset, badge) = archive(&mut filing, site, url, name, license);
        assert_eq!(badge, Some(expected), "{url}");
        assert!(query(&lib, Some(vec![Some(expected)])).contains(&asset));
    }
}
