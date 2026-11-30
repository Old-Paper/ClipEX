// 职责：验证多素材撤销的冲突回滚和准确旧值。
// 输入：互相独立的临时图片与标签、评分操作。
// 输出：原子修改、撤销及重做的数据库断言。
#[path = "support/stage1.rs"]
mod stage1;
use clipex_lib::models::AssetEdit;
use stage1::Library;

#[test]
fn replay_rolls_back_earlier_edits_on_late_conflict() {
    let lib = Library::new();
    for (name, red) in [("first.png", 10), ("second.png", 20)] {
        image::RgbImage::from_pixel(8, 8, image::Rgb([red, 0, 0]))
            .save(lib.root.join(name))
            .unwrap();
    }
    lib.scan(false);
    let ids = vec![
        lib.card("first.png").asset_id,
        lib.card("second.png").asset_id,
    ];
    let db = &lib.state.db;
    let device = &lib.state.device_id;
    db.set_asset_rating(vec![ids[0].clone()], 1, device)
        .unwrap();
    let edits = db
        .edit_assets_recorded(ids.clone(), AssetEdit::Rating { rating: 4 }, device)
        .unwrap();
    db.set_asset_rating(vec![ids[1].clone()], 3, device)
        .unwrap();
    assert!(db.replay_asset_edits(edits.clone(), true, device).is_err());
    assert_eq!(lib.card("first.png").rating, 4);
    assert_eq!(lib.card("second.png").rating, 3);
    db.set_asset_rating(vec![ids[1].clone()], 4, device)
        .unwrap();
    db.replay_asset_edits(edits.clone(), true, device).unwrap();
    assert_eq!(lib.card("first.png").rating, 1);
    assert_eq!(lib.card("second.png").rating, 0);
    db.replay_asset_edits(edits, false, device).unwrap();
    assert_eq!(lib.card("first.png").rating, 4);
    db.set_asset_tags(&ids[0], vec!["original".into()], device)
        .unwrap();
    let tags = db
        .edit_assets_recorded(
            ids.clone(),
            AssetEdit::Tags {
                add: vec!["shared".into()],
                remove: vec![],
            },
            device,
        )
        .unwrap();
    db.replay_asset_edits(tags, true, device).unwrap();
    assert_eq!(db.get_asset_detail(&ids[0]).unwrap().tags, ["original"]);
    assert!(db.get_asset_detail(&ids[1]).unwrap().tags.is_empty());
}
