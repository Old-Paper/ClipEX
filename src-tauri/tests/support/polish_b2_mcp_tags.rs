// 职责：验证 MCP 标签锚点顺序、撤销与数据库错误边界。
// 输入：合成裸素材、可选主色和故障注入触发器。
// 输出：精确行状态、事务回滚和对外通用错误断言。
use super::{fixture::Fixture, support::seed, TAG, UNDO};
use serde_json::json;
use uuid::Uuid;

fn bare(f: &Fixture, device: &str) -> String {
    seed(&f.db, &f.library, &f.root_id, device, "bare.mp3", b"bare")
}

fn counts(f: &Fixture, id: &str) -> (u32, u32, u32, u32, u32) {
    let conn = rusqlite::Connection::open_with_flags(
        f.data_dir.join("library.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    conn.query_row(
        "SELECT (SELECT count(*) FROM label_sets WHERE asset_id=?1),
                (SELECT count(*) FROM asset_tags WHERE asset_id=?1),
                (SELECT count(*) FROM asset_colors WHERE asset_id=?1),
                (SELECT count(*) FROM notes WHERE asset_id=?1),
                (SELECT count(*) FROM asset_rights WHERE asset_id=?1)",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .unwrap()
}

#[test]
fn bare_tag_clear_and_undo_restore_exact_label_anchor() {
    let f = Fixture::new();
    let id = bare(&f, &Uuid::new_v4().to_string());
    let c = f.client(true);
    assert_eq!(counts(&f, &id), (0, 0, 0, 0, 0));
    let added = c.ok(TAG, json!({"asset_ids":[id],"add_tags":["裸素材"]}));
    assert_eq!(added["affected_count"], 1);
    assert_eq!(counts(&f, &id), (1, 1, 0, 0, 0));
    let cleared = c.ok(TAG, json!({"asset_ids":[id],"remove_tags":["裸素材"]}));
    assert_eq!(cleared["affected_count"], 1);
    assert_eq!(counts(&f, &id), (0, 0, 0, 0, 0));
    assert_eq!(
        c.ok(UNDO, json!({"batch_id":cleared["batch_id"]}))["undone"],
        true
    );
    assert_eq!(f.db.get_asset_detail(&id).unwrap().tags, ["裸素材"]);
    assert_eq!(counts(&f, &id), (1, 1, 0, 0, 0));
    assert_eq!(
        c.ok(UNDO, json!({"batch_id":added["batch_id"]}))["undone"],
        true
    );
    assert_eq!(counts(&f, &id), (0, 0, 0, 0, 0));
    assert_eq!(std::fs::read(f.library.join("bare.mp3")).unwrap(), b"bare");
}

#[test]
fn clearing_last_tag_preserves_palette_anchor() {
    let f = Fixture::new();
    let id = f.third.clone();
    f.db.writer()
        .execute(move |conn| {
            conn.execute(
                "INSERT INTO asset_colors(asset_id,slot,l,a,b) VALUES(?1,0,20,0,0)",
                [&id],
            )
        })
        .unwrap();
    let expected = f.db.get_asset_detail(&f.third).unwrap().colors;
    let c = f.client(true);
    let cleared = c.ok(
        TAG,
        json!({"asset_ids":[f.third],"remove_tags":["thriller"]}),
    );
    assert_eq!(counts(&f, &f.third), (1, 0, 1, 0, 0));
    c.ok(UNDO, json!({"batch_id":cleared["batch_id"]}));
    let after = f.db.get_asset_detail(&f.third).unwrap();
    assert_eq!(after.tags, ["thriller"]);
    assert_eq!(after.colors, expected);
}

#[test]
fn sqlite_tag_failure_is_redacted_and_rolls_back_anchor() {
    let f = Fixture::new();
    let id = bare(&f, &Uuid::new_v4().to_string());
    f.db.writer().execute(|conn| conn.execute_batch(
        r"CREATE TRIGGER fail_tag BEFORE INSERT ON asset_tags
          BEGIN SELECT RAISE(ABORT,'FOREIGN KEY constraint failed; asset_tags C:\fixture\private.db'); END;",
    )).unwrap();
    let c = f.client(true);
    let error = c.rpc(
        "tools/call",
        json!({"name":TAG,"arguments":{"asset_ids":[id],"add_tags":["fixture"]}}),
    );
    let structured = super::fixture::support::client::tool_result(&error, true);
    assert_eq!(structured["error"]["code"], "database_error");
    assert_eq!(structured["error"]["message"], "素材查询或整理未完成。");
    let wire = error.to_string();
    for secret in ["FOREIGN KEY", "asset_tags", "private.db"] {
        assert!(!wire.contains(secret));
    }
    assert_eq!(counts(&f, &id), (0, 0, 0, 0, 0));
    assert_eq!(
        c.ok("clipex_list_recent_batches", json!({}))["items"],
        json!([])
    );
}
