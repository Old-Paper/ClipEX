// 职责：覆盖应用身份、扫描中断和分页上限的回归情形。
// 输入：临时根、离线根及小批量生成的本机素材。
// 输出：确认重启身份不变、异常扫描保留旧索引及分页限制正确。
use std::fs;

use clipex_lib::{cancel::CancelToken, media::scan_root, models::AssetCardQuery, state::AppState};

#[test]
fn device_id_persists_and_corruption_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data");
    let expected = AppState::open(path.clone(), None).unwrap().device_id;
    let uuid = uuid::Uuid::parse_str(&expected).unwrap();
    assert_eq!(uuid.get_version(), Some(uuid::Version::Random));
    assert_eq!(uuid.get_variant(), uuid::Variant::RFC4122);
    assert_eq!(uuid.to_string(), expected);
    assert_eq!(
        AppState::open(path.clone(), None).unwrap().device_id,
        expected
    );
    fs::write(path.join("device_id"), "not-a-valid-uuid").unwrap();
    let err = AppState::open(path.clone(), None).err().unwrap();
    assert_eq!(err.code, "invalid_device_id");
    assert_eq!(
        fs::read_to_string(path.join("device_id")).unwrap(),
        "not-a-valid-uuid"
    );
}

#[test]
fn offline_and_cancelled_scans_do_not_mark_existing_locations_missing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("media");
    let offline = dir.path().join("offline");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("file.txt"), b"keep its identity").unwrap();
    let state = AppState::open(dir.path().join("data"), None).unwrap();
    let id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
    assert_eq!(
        scan_root(&state, &id, false, &CancelToken::new())
            .unwrap()
            .indexed,
        1
    );
    fs::rename(&root, &offline).unwrap();
    assert!(scan_root(&state, &id, false, &CancelToken::new()).is_err());
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        scan_root(&state, &id, false, &cancel).unwrap_err().code,
        "cancelled"
    );
    let count = state
        .db
        .list_asset_cards(AssetCardQuery {
            root_id: Some(id),
            media_type: None,
            folder_rel_path: None,
            include_subfolders: None,
            offset: 0,
            limit: 1,
            ..Default::default()
        })
        .unwrap()
        .total;
    assert_eq!(count, 1);
}

#[test]
fn page_limit_is_clamped_to_two_hundred_and_zero_counts_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("media");
    fs::create_dir(&root).unwrap();
    for i in 0u32..202 {
        fs::write(root.join(format!("{i}.txt")), i.to_le_bytes()).unwrap();
    }
    let state = AppState::open(dir.path().join("data"), None).unwrap();
    let id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
    assert_eq!(
        scan_root(&state, &id, false, &CancelToken::new())
            .unwrap()
            .indexed,
        202
    );
    for (offset, limit, expected) in [(0, u32::MAX, 200), (200, u32::MAX, 2), (0, 0, 0)] {
        let page = state
            .db
            .list_asset_cards(AssetCardQuery {
                root_id: Some(id.clone()),
                media_type: None,
                folder_rel_path: None,
                include_subfolders: None,
                offset,
                limit,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total, 202);
        assert_eq!(page.items.len(), expected);
    }
}
