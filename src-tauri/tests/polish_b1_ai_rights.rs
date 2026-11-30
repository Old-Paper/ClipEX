// 职责：验证模型夹带的版权字段不会造成版权写入。
// 输入：合成图片、手写版权与证书，以及返回夹带字段的回环 Mock。
// 输出：正常识别结果落库，既有版权各列不变，且无新增版权行。
#[allow(dead_code)]
#[path = "support/stage5a_ai_mock.rs"]
mod mock;
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use clipex_lib::{
    ai::AiService,
    bootstrap::DB_FILE_NAME,
    db::connection::open_reader,
    models::{
        AiConfigUpdate, AiProviderKind, AiQueuePhase, AiStatus, LicenseStatus,
        SaveAssetRightsRequest,
    },
};
use mock::{Mock, Reply};
use rusqlite::types::Value as SqlValue;
use serde_json::json;
use stage1::Library;

fn rights_rows(library: &Library) -> Vec<Vec<SqlValue>> {
    let conn = open_reader(&library.state.data_dir.join(DB_FILE_NAME)).unwrap();
    let mut stmt = conn
        .prepare("SELECT * FROM asset_rights ORDER BY asset_id")
        .unwrap();
    let columns = stmt.column_count();
    let rows = stmt
        .query_map([], |row| {
            (0..columns)
                .map(|index| row.get::<_, SqlValue>(index))
                .collect()
        })
        .unwrap();
    rows.map(Result::unwrap).collect()
}

#[test]
fn model_rights_fields_neither_overwrite_nor_create_rights_rows() {
    let summary = "合成图片中的蓝色方块";
    let model_reply = json!({
        "asset_category": "平面图片",
        "summary": summary,
        "moods": ["平静"],
        "keywords": ["方块"],
        "media_traits": "纯蓝色块",
        "license_status": "royalty_free",
        "author_name": "模型编造的作者",
        "certificate_text": "模型编造的许可证书",
        "asset_rights": {
            "license_status": "royalty_free",
            "source_url": "https://example.test/model-invented",
            "certificate_text": "嵌套的虚假许可证书"
        }
    });
    let mock = Mock::new(vec![
        Reply::Expand(model_reply.clone()),
        Reply::Expand(model_reply),
    ]);
    let library = Library::new();
    let certified = "manually-licensed.png";
    let unknown = "no-rights-record.png";
    for (name, color) in [(certified, [4u8, 28, 150]), (unknown, [5, 29, 151])] {
        image::RgbImage::from_pixel(48, 48, image::Rgb(color))
            .save(library.root.join(name))
            .unwrap();
    }
    assert_eq!(library.scan(false).indexed, 2);
    let certified = library.card(certified).asset_id;
    let unknown = library.card(unknown).asset_id;
    assert_ne!(certified, unknown);
    let db = &library.state.db;
    db.save_asset_rights(
        SaveAssetRightsRequest {
            asset_id: certified.clone(),
            license_status: LicenseStatus::PaidCommercial,
            source_platform: "测试授权平台".into(),
            author_name: "手工填写的作者".into(),
            source_url: "https://example.test/manual-license".into(),
            source_asset_id: "manual-proof-001".into(),
            license_label: "手工登记的付费许可".into(),
            downloaded_at: Some(1_700_000_000_000),
            certificate_text: Some("手写证书\r\n保留原文\r\n".into()),
        },
        &library.state.device_id,
    )
    .unwrap();
    let before = rights_rows(&library);
    assert_eq!(before.len(), 1);

    let mut service = AiService::new(db.clone(), library.state.data_dir.clone(), None, || false);
    service.restrict_to_local(library.state.data_dir.join("offline-ai-rights"));
    let service = Arc::new(service);
    service
        .save_config(AiConfigUpdate {
            enabled: true,
            provider_kind: AiProviderKind::Local,
            base_url: format!("{}/v1", mock.url),
            model_id: "synthetic-rights-test".into(),
            ..Default::default()
        })
        .unwrap();

    for asset in [certified, unknown] {
        service
            .recognize(asset.clone(), Some(library.root_id.clone()))
            .unwrap();
        assert_eq!(mock.request().path, "/v1/chat/completions");
        let deadline = Instant::now() + Duration::from_secs(20);
        while service.queue_view().phase != AiQueuePhase::Idle {
            assert!(Instant::now() < deadline, "recognition did not finish");
            thread::sleep(Duration::from_millis(25));
        }
        let result = service
            .get_asset(&asset, Some(&library.root_id))
            .unwrap()
            .expect("recognition result was not stored");
        assert!(matches!(result.status, AiStatus::Ready), "{result:?}");
        assert_eq!(result.error_code, None);
        assert_eq!(result.asset_category, "平面图片");
        assert_eq!(result.summary, summary);
        assert_eq!(result.moods, ["平静"]);
        assert_eq!(result.keywords, ["方块"]);
        assert_eq!(result.media_traits, "纯蓝色块");
        assert_eq!(rights_rows(&library), before, "rights changed for {asset}");
    }
}
