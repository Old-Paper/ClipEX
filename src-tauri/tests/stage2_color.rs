// 职责：验证扫描提色、快照往返、存量补提及组合分页。
// 输入：临时资料库、临时挂载及合成 PNG / WebP 样本。
// 输出：CIELAB 保真、标签保护、取消、颜色筛选及分页回归断言。
#[path = "support/stage1.rs"]
mod fixture;

use clipex_lib::{
    cancel::CancelToken,
    models::{AssetCardQuery, LabColor, MediaType},
};
use fixture::Library;
use image::{Rgb, RgbImage};
use std::{fs, path::Path};

const RED: LabColor = LabColor {
    l: 53.24,
    a: 80.09,
    b: 67.20,
};
const BLUE: LabColor = LabColor {
    l: 32.30,
    a: 79.19,
    b: -107.86,
};

fn image(path: &Path, rgb: [u8; 3], edge: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    RgbImage::from_pixel(edge, edge, Rgb(rgb))
        .save(path)
        .unwrap();
}

fn assert_color(actual: LabColor, expected: LabColor) {
    assert!((actual.l - expected.l).abs() < 1.0, "{actual:?}");
    assert!((actual.a - expected.a).abs() < 1.0, "{actual:?}");
    assert!((actual.b - expected.b).abs() < 1.0, "{actual:?}");
}

#[test]
fn scan_hook_writes_lab_and_color_filter_separates_red_blue() {
    let mut lib = Library::new();
    lib.state.register_color_hook();
    image(&lib.root.join("red.png"), [255, 0, 0], 480);
    image(&lib.root.join("blue.png"), [0, 0, 255], 480);
    assert_eq!(lib.scan(false).indexed, 2);
    let red = lib.card("red.png");
    let blue = lib.card("blue.png");
    for (card, expected) in [(&red, RED), (&blue, BLUE)] {
        let detail = lib.state.db.get_asset_detail(&card.asset_id).unwrap();
        assert_eq!(detail.colors.len(), 1);
        assert_color(detail.colors[0], expected);
    }
    let color = |lab, tolerance| {
        lib.state.db.list_asset_cards(AssetCardQuery {
            color_lab: Some(lab),
            color_tolerance: tolerance,
            limit: 10,
            ..Default::default()
        })
    };
    let page = color(RED, None).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].asset_id, red.asset_id);
    assert_eq!(color(RED, Some(0.0)).unwrap().total, 1);
    assert_eq!(color(RED, Some(900.0)).unwrap().total, 1); // blue passes L prefilter but not ΔE76
    assert_eq!(
        color(LabColor { l: f64::NAN, ..RED }, None)
            .unwrap_err()
            .code,
        "invalid_color"
    );
    assert_eq!(
        lib.state
            .backfill_missing_colors(None, &CancelToken::new())
            .unwrap(),
        0
    );
}

#[test]
fn scanned_monochrome_palette_survives_snapshot_round_trip() {
    use clipex_lib::sync::merge::{export_metadata_snapshot, merge_metadata_snapshot};

    let mut source = Library::new();
    source.state.register_color_hook();
    image(&source.root.join("solid.png"), [255, 0, 0], 480);
    assert_eq!(source.scan(false).indexed, 1);
    let id = source.card("solid.png").asset_id;
    let original = source.state.db.get_asset_detail(&id).unwrap();
    assert_eq!(original.colors.len(), 1);
    assert!(original.tags.is_empty());

    let target = Library::new();
    let staging = tempfile::tempdir().unwrap();
    let path = staging.path().join("snapshot.json");
    let library = "21111111-1111-4111-8111-111111111111";
    export_metadata_snapshot(
        &source.state.db,
        library,
        &source.state.device_id,
        "23333333-3333-4333-8333-333333333333",
        &path,
    )
    .unwrap();
    let bytes = fs::read(path).unwrap();
    let snapshot: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let now = snapshot["exported_at"].as_i64().unwrap();
    let conflicts = staging.path().join("conflicts");
    let apply =
        || merge_metadata_snapshot(&target.state.db, library, &bytes, &conflicts, now).unwrap();
    assert_eq!(apply().applied, 2);
    let restored = target.state.db.get_asset_detail(&id).unwrap();
    assert_eq!(restored.colors, original.colors);
    assert!(restored.tags.is_empty());
    assert_eq!(apply().unchanged, 2);
    assert!(!conflicts.exists());
}

#[test]
fn backfill_retries_skipped_thumbnails_preserves_tags_and_honors_cancel() {
    let lib = Library::new();
    for name in ["a.png", "b.png", "c.png", "d.png"] {
        image(&lib.root.join(name), [255, 0, 0], 40);
    }
    lib.scan(false);
    let a = lib.card("a.png");
    let b = lib.card("b.png");
    let c = lib.card("c.png");
    let d = lib.card("d.png");
    let thumb = |card: &clipex_lib::models::AssetCardView| {
        lib.state
            .data_dir
            .join("thumbs")
            .join(card.thumb_rel_path.as_ref().unwrap())
    };
    fs::write(thumb(&b), b"malformed WebP").unwrap();
    fs::remove_file(thumb(&c)).unwrap();
    image(&thumb(&d), [255, 0, 0], 321);
    let db = &lib.state.db;
    let device = &lib.state.device_id;
    let a_id = a.asset_id.clone();
    let audio = lib.card("d.png").asset_id;
    db.set_asset_tags(&a_id, vec!["保留/标签".into()], device)
        .unwrap();
    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert_eq!(
        lib.state.backfill_missing_colors(None, &cancelled).unwrap(),
        0
    );
    assert!(db.get_asset_detail(&a_id).unwrap().colors.is_empty());
    let cancel = CancelToken::new();
    assert_eq!(
        lib.state.backfill_missing_colors(Some(0), &cancel).unwrap(),
        0
    );
    assert_eq!(
        lib.state
            .backfill_missing_colors(Some(2000), &cancel)
            .unwrap(),
        1
    );
    let detail = db.get_asset_detail(&a_id).unwrap();
    assert_color(detail.colors[0], RED);
    assert_eq!(detail.tags, ["保留/标签"]);
    for asset in [&b, &c, &d] {
        assert!(db
            .get_asset_detail(&asset.asset_id)
            .unwrap()
            .colors
            .is_empty());
    }
    // Audio exclusion is independent of file format; use a valid WebP with indexed audio type.
    db.writer()
        .execute(move |c| {
            c.execute(
                "UPDATE media_meta SET media_type='audio' WHERE asset_id=?1",
                [&audio],
            )
        })
        .unwrap();
    for asset in [&b, &c, &d] {
        image(&thumb(asset), [0, 0, 255], 32);
    }
    assert_eq!(
        (0..3)
            .map(|_| lib.state.backfill_missing_colors(Some(1), &cancel).unwrap())
            .sum::<u32>(),
        2
    );
    assert!(db.get_asset_detail(&d.asset_id).unwrap().colors.is_empty());
    for asset in [&b, &c] {
        assert_color(
            db.get_asset_detail(&asset.asset_id).unwrap().colors[0],
            BLUE,
        );
    }
}

#[test]
fn combined_filters_keep_the_same_result_set_across_pages() {
    let mut lib = Library::new();
    lib.state.register_color_hook();
    let entries = [
        ("Branch/one.png", true, true, true, true),
        ("Branch/Nested/two.png", true, true, true, true),
        ("Branchish/prefix.png", true, true, true, true),
        ("Branch/other-color.png", false, true, true, true),
        ("Branch/other-tag.png", true, false, true, true),
        ("Branch/other-rating.png", true, true, false, true),
        ("Branch/other-note.png", true, true, true, false),
        ("Branch/爆炸火.png", true, true, true, false),
    ];
    for (path, red, ..) in entries {
        image(
            &lib.root.join(path),
            if red { [255, 0, 0] } else { [0, 0, 255] },
            42,
        );
    }
    lib.scan(false);
    for (path, _, tag, rating, note) in entries {
        let name = Path::new(path).file_name().unwrap().to_str().unwrap();
        let id = lib.card(name).asset_id;
        let db = &lib.state.db;
        let device = &lib.state.device_id;
        db.set_asset_tags(
            &id,
            vec![if tag { "特效/火焰" } else { "特效师" }.into()],
            device,
        )
        .unwrap();
        db.set_asset_rating(vec![id.clone()], if rating { 5 } else { 2 }, device)
            .unwrap();
        if note {
            db.upsert_note(&id, "爆炸火焰".into(), None, device).unwrap();
        }
    }
    let query = AssetCardQuery {
        root_id: Some(lib.root_id.clone()),
        media_type: Some(MediaType::Image),
        folder_rel_path: Some("Branch".into()),
        include_subfolders: Some(true),
        search_text: Some("爆炸火".into()),
        tag_prefix: Some("特效".into()),
        min_rating: Some(4),
        color_lab: Some(RED),
        color_tolerance: Some(10.0),
        sort_field: Some(clipex_lib::models::AssetSortField::Name),
        sort_dir: Some(clipex_lib::models::AssetSortDir::Asc),
        only_with_notes: Some(true),
        offset: 0,
        limit: 1,
        ..AssetCardQuery::default()
    };
    let mut found = Vec::new();
    for offset in 0..3 {
        let page = lib
            .state
            .db
            .list_asset_cards(AssetCardQuery {
                offset,
                ..query.clone()
            })
            .unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.items.len(), usize::from(offset < 2));
        found.extend(page.items.into_iter().map(|item| item.asset_id));
    }
    let direct = lib
        .state
        .db
        .list_asset_cards(AssetCardQuery {
            include_subfolders: Some(false),
            ..query.clone()
        })
        .unwrap();
    let one = lib.card("one.png").asset_id;
    assert_eq!(direct.total, 1);
    assert_eq!(direct.items[0].asset_id, one);
    assert_eq!(found, vec![one, lib.card("two.png").asset_id]);
    let count_only = lib
        .state
        .db
        .list_asset_cards(AssetCardQuery { limit: 0, ..query })
        .unwrap();
    assert_eq!(count_only.total, 2);
    assert!(count_only.items.is_empty());
}
