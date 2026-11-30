// 职责：验证批量星级的上下限、去重、取消星级及原子失败。
// 输入：临时索引库与两条真实素材记录。
// 输出：写入计数、分页星级筛选和 IpcError 的断言。
#[path = "support/stage1.rs"]
mod fixture;

use clipex_lib::models::AssetCardQuery;
use fixture::Library;
use std::fs;

fn library() -> Library {
    let lib = Library::new();
    for (name, body) in [("爆炸-MiXeD.txt", "first"), ("other.txt", "second")] {
        fs::write(lib.root.join(name), body).unwrap();
    }
    assert_eq!(lib.scan(false).indexed, 2);
    lib
}

fn ids(lib: &Library, query: AssetCardQuery) -> Vec<String> {
    let page = lib
        .state
        .db
        .list_asset_cards(AssetCardQuery { limit: 20, ..query })
        .unwrap();
    assert_eq!(page.total as usize, page.items.len());
    page.items.into_iter().map(|card| card.asset_id).collect()
}

#[test]
fn batch_ratings_are_deduped_bounded_and_atomic_on_unknown_id() {
    let lib = library();
    let db = &lib.state.db;
    let device = &lib.state.device_id;
    let first = lib.card("爆炸-MiXeD.txt").asset_id;
    let other = lib.card("other.txt").asset_id;
    let batch = vec![first.clone(), other, first.clone()];
    for rating in 1..=5 {
        assert_eq!(
            db.set_asset_rating(batch.clone(), rating, device).unwrap(),
            2
        );
        assert_eq!(db.get_asset_detail(&first).unwrap().card.rating, rating);
        assert_eq!(
            ids(
                &lib,
                AssetCardQuery {
                    min_rating: Some(rating),
                    ..Default::default()
                }
            )
            .len(),
            2
        );
    }
    assert_eq!(db.set_asset_rating(batch.clone(), 5, device).unwrap(), 0);
    assert_eq!(
        db.set_asset_rating(batch.clone(), 6, device)
            .unwrap_err()
            .code,
        "invalid_rating"
    );
    assert_eq!(
        db.list_asset_cards(AssetCardQuery {
            min_rating: Some(6),
            ..Default::default()
        })
        .unwrap_err()
        .code,
        "invalid_rating"
    );
    assert_eq!(
        db.set_asset_rating(vec![first.clone(); 201], 0, device)
            .unwrap_err()
            .code,
        "invalid_batch"
    );
    assert_eq!(
        db.set_asset_rating(vec![], 0, device).unwrap_err().code,
        "invalid_batch"
    );
    let unknown = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        db.set_asset_rating(vec![first.clone(), unknown.clone()], 0, device)
            .unwrap_err()
            .code,
        "asset_not_found"
    );
    assert_eq!(
        db.batch_update_tags(
            vec![first.clone(), unknown],
            vec!["new".into()],
            vec![],
            device
        )
        .unwrap_err()
        .code,
        "asset_not_found"
    );
    let detail = db.get_asset_detail(&first).unwrap();
    assert_eq!(detail.card.rating, 5);
    assert!(detail.tags.is_empty());
    assert_eq!(db.set_asset_rating(batch, 0, device).unwrap(), 2);
    assert_eq!(db.get_asset_detail(&first).unwrap().card.rating, 0);
}
