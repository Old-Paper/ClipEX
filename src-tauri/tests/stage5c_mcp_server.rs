// 职责：离线验证 MCP 鉴权、作用域、可逆整理和文件系统约束。
// 输入：隔离临时库、合成标签/版权/AI 数据和真实回环 HTTP。
// 输出：安全拒绝、精确预览、数据库和原件撤销回归断言。
#![cfg(windows)]

#[path = "support/stage5c_mcp_fixture.rs"]
mod fixture;

use std::fs;

use fixture::*;
use serde_json::{json, Value};

const MERGE: &str = "clipex_merge_or_rename_tags";
const MOVE: &str = "clipex_batch_move_assets";
const UPDATE: &str = "clipex_batch_update_assets";
const SEARCH: &str = "clipex_search_assets";
const UNDO: &str = "clipex_undo_batch";

#[test]
fn authentication_and_loopback_guards() {
    let f = Fixture::new();
    let status = f.service.status();
    assert!(
        !status.config.enabled && !status.config.allow_writes && status.listening_port.is_none()
    );
    assert!(!f.data_dir.join("mcp-private").exists());
    let client = f.client(false);
    let ping = request("ping", json!({}));
    for (auth, origin, host) in [
        (None, None, None),
        (Some("Bearer wrong"), None, None),
        (
            Some(client.auth.as_str()),
            Some("https://evil.example"),
            None,
        ),
        (Some(client.auth.as_str()), None, Some("evil.example")),
    ] {
        let (code, body) = client.post(&ping, auth, origin, host);
        assert_eq!(code, 401);
        assert!(body.is_empty());
    }
    for version in ["2025-03-26", "2024-11-05"] {
        assert_eq!(
            client.rpc(
                "initialize",
                json!({"protocolVersion":version,"capabilities":{},
            "clientInfo":{"name":"test","version":"1"}})
            )["result"]["protocolVersion"],
            version
        );
    }
    assert_eq!(
        client
            .post(
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                Some(&client.auth),
                None,
                None
            )
            .0,
        202
    );
    let list = client.rpc("tools/list", json!({}));
    let names: Vec<_> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "clipex_list_libraries",
            "clipex_list_folders",
            "clipex_list_tags",
            SEARCH,
            "clipex_get_assets_detail",
            "clipex_batch_tag_assets",
            MOVE,
            UPDATE,
            "clipex_list_recent_batches",
            UNDO,
            MERGE,
            "clipex_batch_fill_rights",
            "clipex_find_duplicates",
            "clipex_manage_folders",
            "clipex_enqueue_ai_analyze",
            "clipex_ai_queue_status",
            "clipex_delete_assets",
        ]
    );
    for name in [MERGE, MOVE, UNDO] {
        let failure = client.rpc("tools/call", json!({"name":name,"arguments":{}}));
        assert_eq!(failure["error"]["code"], -32001);
        assert_eq!(failure["error"]["data"]["code"], "mcp_write_disabled");
    }
    let large = request("ping", json!({"padding":"x".repeat(256*1024)}));
    assert_eq!(client.post(&large, Some(&client.auth), None, None).0, 413);
    f.service.rotate_token().unwrap();
    assert_eq!(client.post(&ping, Some(&client.auth), None, None).0, 401);
    let rotated = f.client(false);
    assert_ne!(rotated.auth, client.auth);
    f.assert_token_not_persisted(&rotated.auth);
    f.assert_token_not_persisted(&client.auth);
}

fn merge_args(dry_run: bool) -> Value {
    json!({"mode":"merge","source_tags":["scary","creepy","thriller"],"target_tag":"恐怖","dry_run":dry_run})
}

#[test]
fn search_merge_move_rename_and_exact_undo() {
    let f = Fixture::new();
    let c = f.client(true);
    let libs = c.ok("clipex_list_libraries", json!({}));
    assert_eq!(libs["items"].as_array().unwrap().len(), 1);
    assert_eq!(libs["items"][0]["root_id"], f.root_id);
    let tree = c.ok("clipex_list_folders", json!({"root_id":f.root_id}));
    assert!(tree.to_string().contains("未分类"));
    let tags = c.ok(
        "clipex_list_tags",
        json!({"root_id":f.root_id,"sort":"frequency"}),
    );
    assert!(tags.to_string().contains("thriller"));
    let searched = c.ok(SEARCH, json!({"root_id":f.root_id,"folder_rel":"未分类",
        "missing_certificate_only":true,"ai_category":"音效SFX","ai_mood":"悬疑","media_kind":"audio","limit":100}));
    let hits = searched["items"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{searched}");
    assert_eq!(hits[0]["asset_id"], f.second);
    assert!(!searched.to_string().contains(CERT));
    let before = f.db.get_asset_rights(&f.first).unwrap().unwrap();
    let unchanged = f.db.get_asset_detail(&f.first).unwrap().tags;
    let preview = c.ok(MERGE, merge_args(true));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["affected_count"], 3);
    assert_eq!(preview["preview"]["assets"].as_array().unwrap().len(), 3);
    assert_eq!(f.db.get_asset_detail(&f.first).unwrap().tags, unchanged);
    assert!(!f.data_dir.join("mcp-private/mcp_undo.json").exists());
    let merged = c.ok(MERGE, merge_args(false));
    for id in [&f.first, &f.second, &f.third] {
        assert_eq!(f.db.get_asset_detail(id).unwrap().tags, ["恐怖"]);
    }
    let moved = c.ok(
        MOVE,
        json!({"asset_ids":[f.first],"target_rel_dir":DEST,"create_dir_if_missing":true}),
    );
    assert!(!f.library.join(SOURCE).exists());
    assert_eq!(fs::read(f.library.join(MOVED)).unwrap(), ORIGINAL);
    let renamed = c.ok(
        UPDATE,
        json!({"items":[{"asset_id":f.first,"new_name":"恐怖音效.mp3",
        "rating":5,"note":"补充","note_mode":"append"}]}),
    );
    assert_eq!(fs::read(f.library.join(RENAMED)).unwrap(), ORIGINAL);
    let detail = f.db.get_asset_detail(&f.first).unwrap();
    assert_eq!(detail.card.rating, 5);
    assert_eq!(detail.note_body, format!("{NOTE}\n补充"));
    assert_eq!(detail.tags, ["恐怖"]);
    assert_eq!(
        f.db.get_asset_rights(&f.first)
            .unwrap()
            .unwrap()
            .certificate_text,
        before.certificate_text
    );
    for batch in [renamed, moved, merged] {
        assert_eq!(
            c.ok(UNDO, json!({"batch_id":batch["batch_id"]}))["undone"],
            true
        );
    }
    assert_eq!(fs::read(f.library.join(SOURCE)).unwrap(), ORIGINAL);
    assert_eq!(fs::read(f.library.join(SECOND)).unwrap(), b"ID3-creepy");
    assert!(!f.library.join(RENAMED).exists());
    let restored = f.db.get_asset_detail(&f.first).unwrap();
    assert_eq!(restored.card.rating, 2);
    assert_eq!(restored.note_body, NOTE);
    assert_eq!(restored.tags, unchanged);
    assert_eq!(
        f.db.get_asset_detail(&f.second).unwrap().tags,
        ["creepy", "thriller"]
    );
    assert_eq!(f.db.get_asset_detail(&f.third).unwrap().tags, ["thriller"]);
    assert_eq!(
        f.db.get_asset_rights(&f.first)
            .unwrap()
            .unwrap()
            .certificate_text,
        before.certificate_text
    );
    f.assert_token_not_persisted(&c.auth);
}

#[test]
fn rejects_traversal_bad_names_large_batches_and_undo_collisions() {
    let f = Fixture::new();
    let c = f.client(true);
    for dest in ["../escape", "CON", "out\\bad", ".clipex_trash"] {
        c.refused(
            MOVE,
            json!({"asset_ids":[f.first],"target_rel_dir":dest,"create_dir_if_missing":true}),
        );
    }
    for name in ["CON.mp3", "../new.mp3", "danger.exe"] {
        c.refused(
            UPDATE,
            json!({"items":[{"asset_id":f.first,"new_name":name}]}),
        );
    }
    c.refused(MOVE, json!({"asset_ids":vec![f.first.clone();201],"target_rel_dir":DEST,"create_dir_if_missing":true}));
    let plan = c.ok(MOVE, json!({"asset_ids":[f.first],"target_rel_dir":DEST,"create_dir_if_missing":true,"dry_run":true}));
    assert_eq!(plan["preview"]["assets"][0]["to"], MOVED);
    assert!(!f.library.join(DEST).exists());
    let moved = c.ok(
        MOVE,
        json!({"asset_ids":[f.first],"target_rel_dir":DEST,"create_dir_if_missing":true}),
    );
    fs::write(f.library.join(SOURCE), b"external conflict").unwrap();
    let refusal = c.rpc(
        "tools/call",
        json!({"name":UNDO,"arguments":{"batch_id":moved["batch_id"]}}),
    );
    let error = support::client::tool_result(&refusal, true);
    assert_eq!(error["error"]["code"], "mcp_undo_conflict");
    assert_eq!(
        fs::read(f.library.join(SOURCE)).unwrap(),
        b"external conflict"
    );
    assert_eq!(fs::read(f.library.join(MOVED)).unwrap(), ORIGINAL);
    f.assert_token_not_persisted(&c.auth);
}
