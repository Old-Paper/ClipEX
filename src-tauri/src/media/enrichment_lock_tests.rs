// 职责：验证剪辑软件活跃且一项被独占时，同批索引与补齐仍然逐项进行。
// 输入：临时数据库、两张真实 16×16 PNG 及 Windows 独占写句柄。
// 输出：检查快速扫描占位、已锁项保留待处理，以及解锁后原 UUID 的缩略图。
use std::{fs, os::windows::fs::OpenOptionsExt};

use crate::{
    cancel::CancelToken,
    media::{
        enrichment_work::{self, Outcome},
        fast_index::scan_root_fast,
    },
    models::{AssetCardQuery, AssetCardView, ThumbStatus},
    state::AppState,
};

fn assert_ready(state: &AppState, id: &str, cancel: &CancelToken) {
    let Outcome::Published(event) = enrichment_work::run(state, id, cancel) else {
        panic!("expected a readable image to publish its thumbnail");
    };
    assert_eq!(event.asset_id, id);
    assert_eq!(event.thumb_status, ThumbStatus::Ready);
    assert_eq!((event.width, event.height), (Some(16), Some(16)));
    let resolved = state.db.resolve_asset_path(id, &state.data_dir).unwrap();
    assert_eq!(resolved.card.thumb_status, Some(ThumbStatus::Ready));
    assert!(std::path::Path::new(&resolved.thumb_abs_path.unwrap()).is_file());
}

fn card_for<'a>(cards: &'a [AssetCardView], name: &str) -> &'a AssetCardView {
    cards
        .iter()
        .find(|row| row.file_name.as_deref() == Some(name))
        .unwrap()
}

#[test]
fn premiere_active_fast_scan_keeps_locked_image_pending_until_release() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let library = base.join("library");
    fs::create_dir(&library).unwrap();
    let state = AppState::open(base.join("data"), None).unwrap();
    let root = state.db.add_root(&library, &state.data_dir).unwrap();
    let busy = library.join("busy.png");
    for (name, pixel) in [("busy.png", [92, 0, 0]), ("ordinary.png", [0, 20, 64])] {
        image::RgbImage::from_pixel(16, 16, image::Rgb(pixel))
            .save(library.join(name))
            .unwrap();
    }
    let exclusive = fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(&busy)
        .unwrap();
    state
        .guard
        .observe_editor_for_test("Adobe Premiere Pro.exe");
    assert!(state.guard.status().editor_active);
    let cancel = CancelToken::new();
    let scan = scan_root_fast(&state, &root.root_id, false, &cancel).unwrap();
    assert!(scan.complete);
    assert_eq!((scan.indexed, scan.thumbs_pending), (2, 2));

    let cards = || {
        state
            .db
            .list_asset_cards(AssetCardQuery {
                root_id: Some(root.root_id.clone()),
                limit: 10,
                ..Default::default()
            })
            .unwrap()
    };
    let before = cards();
    assert_eq!(before.total, 2);
    assert!(before
        .items
        .iter()
        .all(|row| row.thumb_status == Some(ThumbStatus::Pending)));
    let busy_id = &card_for(&before.items, "busy.png").asset_id;
    let ready_id = &card_for(&before.items, "ordinary.png").asset_id;
    assert_ne!(busy_id, ready_id);
    assert!(matches!(
        enrichment_work::run(&state, busy_id, &cancel),
        Outcome::Locked
    ));
    assert_ready(&state, ready_id, &cancel);
    assert_eq!(
        card_for(&cards().items, "busy.png").thumb_status,
        Some(ThumbStatus::Pending)
    );
    assert!(state.db.work_for_enrichment(busy_id).unwrap().is_some());

    drop(exclusive);
    assert!(state.guard.status().editor_active);
    assert_ready(&state, busy_id, &cancel);
    let after = cards();
    assert_eq!(after.total, 2);
    assert_eq!(&card_for(&after.items, "busy.png").asset_id, busy_id);
    assert!(after
        .items
        .iter()
        .all(|row| row.thumb_status == Some(ThumbStatus::Ready)));
    assert!(state.db.pending_enrichment("", 10).unwrap().is_empty());
}
