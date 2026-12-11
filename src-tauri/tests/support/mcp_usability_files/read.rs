// 职责：通过 MCP HTTP 检查查重证据、搜索游标与详情字段裁剪。
// 输入：同大小异内容、逐字节相同和批量合成素材。
// 输出：匹配置信度、分页连续性与详情边界断言。
use std::collections::BTreeSet;

use serde_json::{json, Value};
use uuid::Uuid;

use crate::fixture::{call, tool_result, Fixture};

const DUPES: &str = "clipex_find_duplicates";
const SEARCH: &str = "clipex_search_assets";
const DETAIL: &str = "clipex_get_assets_detail";

fn asset_ids(items: &Value) -> BTreeSet<&str> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["asset_id"].as_str().unwrap())
        .collect()
}

#[test]
fn duplicate_matches_distinguish_size_duration_candidates_from_exact_hashes() {
    let f = Fixture::new();
    let rain = f.seed("nature/rain.mp3", b"ID3 AAAAAAAAAAAAAA");
    let speech = f.seed("voice/speech.mp3", b"ID3 BBBBBBBBBBBBBB");
    let exact_bytes = b"ID3 CCCCCCCCCCCCCC";
    let original = f.seed("sound/knock.mp3", exact_bytes);
    let exact_copy = f.seed("backup/knock copy.mp3", exact_bytes);
    let c = f.client(false);

    let similar = call(
        &c,
        DUPES,
        json!({"root_id":f.root_id,"mode":"size_duration"}),
    );
    let similar = tool_result(&similar);
    assert_eq!(
        similar["total"], 1,
        "unrelated same-size and same-duration tracks appeared: {similar}"
    );
    let candidates = &similar["groups"][0];
    assert_eq!(
        asset_ids(&candidates["assets"]),
        BTreeSet::from([original.as_str(), exact_copy.as_str()])
    );
    assert_eq!(candidates["confidence"], "medium");
    let basis = candidates["basis"].as_array().unwrap();
    for token in ["size", "duration_within_50ms", "sampled_fingerprint"] {
        assert!(basis.contains(&json!(token)), "{candidates}");
    }
    assert!(!basis.contains(&json!("sha256")));

    // Force candidate hash collisions to exercise the full-content comparison.
    let collision_ids = [rain, speech, original.clone(), exact_copy.clone()];
    f.db.writer()
        .execute(move |conn| {
            conn.execute(
                "UPDATE assets SET fingerprint='fixture-collision'
                 WHERE asset_id IN (?1, ?2, ?3, ?4)",
                rusqlite::params_from_iter(collision_ids.iter()),
            )
        })
        .unwrap();
    let exact = call(&c, DUPES, json!({"root_id":f.root_id,"mode":"hash"}));
    let exact = tool_result(&exact);
    assert_eq!(exact["total"], 1);
    assert_eq!(
        asset_ids(&exact["groups"][0]["assets"]),
        BTreeSet::from([original.as_str(), exact_copy.as_str()])
    );
    assert_eq!(exact["groups"][0]["confidence"], "exact");
    assert!(exact["groups"][0]["basis"]
        .as_array()
        .unwrap()
        .contains(&json!("sha256")));

    let names = call(
        &c,
        DUPES,
        json!({"root_id":f.root_id,"mode":"name_pattern"}),
    );
    let names = tool_result(&names);
    assert_eq!(names["total"], 1);
    assert_eq!(
        asset_ids(&names["groups"][0]["assets"]),
        BTreeSet::from([original.as_str(), exact_copy.as_str()])
    );
    assert_eq!(names["groups"][0]["confidence"], "low");
    assert!(names["groups"][0]["basis"]
        .as_array()
        .unwrap()
        .contains(&json!("normalized_name")));
}

#[test]
fn projected_cursor_pages_match_full_search_and_legacy_offset() {
    let f = Fixture::new();
    for index in 0..105 {
        f.seed(&format!("results/sample-{index:03}.mp3"), b"ID3 fixture");
    }
    f.seed("results/unmatched.mp3", b"outside the filter");
    let c = f.client(false);
    let base = json!({"root_id":f.root_id, "filename_contains":"sample-", "fields":["file_name"]});
    let mut all_args = base.clone();
    all_args["limit"] = json!(500);
    let all = call(&c, SEARCH, all_args);
    let all = tool_result(&all);
    let expected = all["items"].as_array().unwrap();
    assert_eq!(all["total"], 105);
    assert_eq!(expected.len(), 105);
    assert!(all.get("next_cursor").unwrap().is_null());
    assert_eq!(asset_ids(&all["items"]).len(), 105);
    for item in expected {
        assert_eq!(item.as_object().unwrap().len(), 2);
        assert!(item["file_name"].as_str().unwrap().starts_with("sample-"));
    }

    let mut args = base.clone();
    args["limit"] = json!(40);
    let first = call(&c, SEARCH, args.clone());
    let first = tool_result(&first);
    assert_eq!(
        first["items"].as_array().unwrap().as_slice(),
        &expected[..40]
    );
    let cursor = first["next_cursor"].as_str().unwrap();
    assert!(!cursor.is_empty());
    args["cursor"] = json!(cursor);
    let second = call(&c, SEARCH, args.clone());
    let second = tool_result(&second);
    assert_eq!(second["total"], 105);
    assert_eq!(
        second["items"].as_array().unwrap().as_slice(),
        &expected[40..80]
    );
    args["cursor"] = second["next_cursor"].clone();
    args["fields"] = json!(["relative_path"]);
    let third = call(&c, SEARCH, args);
    let third = tool_result(&third);
    let items = third["items"].as_array().unwrap();
    assert_eq!(items.len(), 25);
    for (actual, full) in items.iter().zip(&expected[80..]) {
        assert_eq!(actual["asset_id"], full["asset_id"]);
        assert_eq!(
            actual["relative_path"],
            format!("results/{}", full["file_name"].as_str().unwrap())
        );
        assert_eq!(actual.as_object().unwrap().len(), 2);
    }
    assert!(third.get("next_cursor").unwrap().is_null());

    let mut with_offset = base.clone();
    with_offset["limit"] = json!(40);
    with_offset["offset"] = json!(40);
    let offset = call(&c, SEARCH, with_offset.clone());
    assert_eq!(tool_result(&offset)["items"], second["items"]);
    with_offset["cursor"] = json!(cursor);
    let mixed = call(&c, SEARCH, with_offset);
    assert_eq!(mixed["error"]["code"], -32602, "{mixed}");

    let mut changed_filter = base;
    changed_filter["cursor"] = json!(cursor);
    changed_filter["filename_contains"] = json!("unmatched");
    let mismatch = call(&c, SEARCH, changed_filter);
    assert_eq!(mismatch["error"]["code"], -32602, "{mismatch}");
}

#[test]
fn detail_accepts_500_ids_and_projects_only_requested_fields() {
    let f = Fixture::new();
    let online = (0..51)
        .map(|index| f.seed(&format!("items/item-{index:02}.mp3"), b"ID3 sample"))
        .collect::<Vec<_>>();
    f.db.upsert_note(&online[0], "fixture note".into(), None, &f.device)
        .unwrap();
    let c = f.client(false);
    let missing = (0..449)
        .map(|_| Uuid::new_v4().to_string())
        .collect::<Vec<_>>();
    let mut ids = online.clone();
    ids.extend(missing.clone());
    let response = call(&c, DETAIL, json!({"asset_ids":ids, "fields":["note_body"]}));
    let page = tool_result(&response);
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), online.len());
    assert_eq!(page["missing"], json!(missing));
    assert_eq!(
        items[0],
        json!({"asset_id":online[0], "note_body":"fixture note"})
    );
    for (item, expected) in items.iter().skip(1).zip(&online[1..]) {
        assert_eq!(item, &json!({"asset_id":expected, "note_body":""}));
    }

    ids.push(Uuid::new_v4().to_string());
    let oversized = call(&c, DETAIL, json!({"asset_ids":ids, "fields":["note_body"]}));
    assert_eq!(oversized["error"]["code"], -32602, "{oversized}");
}
