// 职责：验证备注双路检索、标签规范化与在线标签统计。
// 输入：临时扫描库、本机写者、中英文文件名和多级标签。
// 输出：可复现的读写、FK、FTS 和标签层级隔离断言。
#[path = "support/stage1.rs"]
mod fixture;

use clipex_lib::models::{AssetCardQuery, NoteWriteResult, TagSummary};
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
fn note_search_routes_literal_unicode_and_clears_fts_without_deleting_row() {
    let lib = library();
    let db = &lib.state.db;
    let device = &lib.state.device_id;
    let first = lib.card("爆炸-MiXeD.txt").asset_id;
    let second = lib.card("other.txt").asset_id;
    assert_eq!(db.get_asset_detail(&first).unwrap().note_updated_at, None);
    assert_eq!(
        db.upsert_note(&first.to_uppercase(), "invalid".into(), None, device)
            .unwrap_err()
            .code,
        "invalid_id"
    );
    assert_eq!(
        db.upsert_note(&uuid::Uuid::new_v4().to_string(), "unknown".into(), None, device)
            .unwrap_err()
            .code,
        "asset_not_found"
    );
    assert_eq!(
        db.upsert_note(&first, "火".repeat(90_000), None, device)
            .unwrap_err()
            .code,
        "note_too_large"
    );
    let body = "  爆炸火焰 \"猛\" OR [a+b] Xy\n下一行  ";
    let NoteWriteResult::Saved(saved) = db.upsert_note(&first, body.into(), None, device).unwrap()
    else {
        panic!("initial note unexpectedly conflicted");
    };
    assert!(saved.has_note);
    let detail = db.get_asset_detail(&first).unwrap();
    assert_eq!(detail.note_body, body);
    assert_eq!(detail.note_updated_at, Some(saved.updated_at));
    assert_eq!(detail.size_bytes, "5");
    let path = detail.abs_path.unwrap();
    assert!(!path.starts_with(r"\\?\"));
    assert!(path.ends_with("爆炸-MiXeD.txt"));
    let search = |text: &str| {
        ids(
            &lib,
            AssetCardQuery {
                search_text: Some(text.into()),
                ..Default::default()
            },
        )
    };
    for term in [
        "  爆炸火  ",
        "火",
        "爆炸",
        "\"猛\" OR",
        "[a+b]",
        "xy",
        "mIxEd",
        "-m",
        "oThEr",
    ] {
        let expected = if term == "oThEr" { &second } else { &first };
        assert_eq!(search(term), [expected.clone()], "{term}");
    }
    assert!(search("炸*火").is_empty());
    let row_id = |id: String| {
        db.writer()
            .execute(move |c| {
                c.query_row("SELECT note_row FROM notes WHERE asset_id=?1", [&id], |r| {
                    r.get::<_, i64>(0)
                })
            })
            .unwrap()
    };
    let before = row_id(first.clone());
    let NoteWriteResult::Saved(cleared) = db
        .upsert_note(&first, " \u{3000} \n".into(), Some(saved.updated_at), device)
        .unwrap()
    else {
        panic!("matching note unexpectedly conflicted");
    };
    assert!(!cleared.has_note);
    assert!(cleared.updated_at > saved.updated_at);
    assert_eq!(before, row_id(first.clone()));
    let detail = db.get_asset_detail(&first).unwrap();
    assert_eq!(detail.note_body, "");
    assert_eq!(detail.note_updated_at, Some(cleared.updated_at));
    assert!(!detail.card.has_note);
    for term in ["爆炸火", "火", "\"猛\" OR", "xy"] {
        assert!(search(term).is_empty());
    }
    assert_eq!(search("爆炸"), [first]); // filename still matches
    assert!(ids(
        &lib,
        AssetCardQuery {
            only_with_notes: Some(true),
            ..Default::default()
        }
    )
    .is_empty());
}

#[test]
fn nested_tags_are_nfc_boundary_checked_and_count_only_live_locations() {
    let lib = library();
    let db = &lib.state.db;
    let device = &lib.state.device_id;
    let first = lib.card("爆炸-MiXeD.txt").asset_id;
    let second = lib.card("other.txt").asset_id;
    assert_eq!(
        db.set_asset_tags(
            &first,
            vec![
                " 特效 // 火焰 / ".into(),
                "特效/火焰".into(),
                " / ".into(),
                "Cafe\u{301}".into(),
                "Café".into()
            ],
            device
        )
        .unwrap(),
        ["Café", "特效/火焰"]
    );
    assert_eq!(
        db.set_asset_tags(&first, vec!["a\u{0085}b".into()], device)
            .unwrap_err()
            .code,
        "invalid_tag"
    );
    db.set_asset_tags(&second, vec!["特效师".into()], device)
        .unwrap();
    let query = |tag: &str| AssetCardQuery {
        tag_prefix: Some(tag.into()),
        ..Default::default()
    };
    assert_eq!(ids(&lib, query(" / 特效 ")), [first.clone()]);
    assert_eq!(ids(&lib, query("Cafe\u{301}")), [first.clone()]);
    assert!(ids(&lib, query("café")).is_empty());
    let batch = vec![first.clone(), second.clone(), first.clone()];
    assert_eq!(
        db.batch_update_tags(
            batch.clone(),
            vec![" 特效 ".into(), "冲突".into()],
            vec!["Café".into(), "冲突".into()],
            device
        )
        .unwrap(),
        2
    );
    assert_eq!(
        db.batch_update_tags(batch, vec!["特效".into()], Vec::new(), device)
            .unwrap(),
        0
    );
    assert_eq!(ids(&lib, query("特效")).len(), 2); // parent + child still counts once per asset
    assert_eq!(
        db.list_tags().unwrap(),
        [
            TagSummary {
                tag: "特效".into(),
                asset_count: 2
            },
            TagSummary {
                tag: "特效/火焰".into(),
                asset_count: 1
            },
            TagSummary {
                tag: "特效师".into(),
                asset_count: 1
            }
        ]
    );
    fs::remove_file(lib.root.join("other.txt")).unwrap();
    assert_eq!(lib.scan(false).marked_missing, 1);
    assert_eq!(
        db.get_asset_detail(&second).unwrap().tags,
        ["特效", "特效师"]
    );
    assert_eq!(ids(&lib, query("特效")), [first.clone()]);
    assert_eq!(
        db.list_tags().unwrap(),
        [
            TagSummary {
                tag: "特效".into(),
                asset_count: 1
            },
            TagSummary {
                tag: "特效/火焰".into(),
                asset_count: 1
            },
            TagSummary {
                tag: "特效师".into(),
                asset_count: 0
            }
        ]
    );
    assert!(db
        .set_asset_tags(&first, vec![], device)
        .unwrap()
        .is_empty());
    let parent = db
        .writer()
        .execute(move |c| {
            c.query_row(
                "SELECT device_id FROM label_sets WHERE asset_id=?1",
                [&first],
                |r| r.get::<_, String>(0),
            )
        })
        .unwrap();
    assert_eq!(&parent, device);
}
