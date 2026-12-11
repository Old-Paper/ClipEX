// 职责：通过公开 MCP 回环服务验收新增工具的协议集成。
// 输入：临时挂载、合成素材与回环 JSON-RPC 请求。
// 输出：目录工具、补全、查重、排队的对外契约断言。
#![cfg(windows)]

#[allow(dead_code, unused_imports)]
#[path = "support/stage5c_mcp_fixture.rs"]
mod fixture;

use fixture::{Fixture, CERT};
use serde_json::json;

#[test]
fn b2_tools_public_catalog_and_dispatch() {
    let f = Fixture::new();
    let rights = "clipex_batch_fill_rights";
    let folders = "clipex_manage_folders";
    let duplicates = "clipex_find_duplicates";
    let ai = "clipex_enqueue_ai_analyze";
    let status = "clipex_ai_queue_status";
    let delete = "clipex_delete_assets";
    let disabled = f.client(false);
    let listed = disabled.rpc("tools/list", json!({}));
    let entries = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(entries.len(), 17);
    for name in [rights, folders, duplicates, ai, status, delete] {
        assert!(entries.iter().any(|tool| tool["name"] == name));
    }
    for name in [rights, folders, ai, delete] {
        let result = disabled.rpc(
            "tools/call",
            json!({"name":name,"arguments":{"dry_run":true}}),
        );
        assert_eq!(result["error"]["code"], -32001);
        assert_eq!(result["error"]["data"]["code"], "mcp_write_disabled");
    }
    let groups = disabled.ok(duplicates, json!({"mode":"hash","root_id":f.root_id}));
    assert!(groups["groups"].is_array());
    let enabled = f.client(true);
    let rights_result = enabled.ok(
        rights,
        json!({"items":[{"asset_id":f.first,"author":"Not the original"}]}),
    );
    assert_eq!(rights_result["affected_count"], 0);
    assert_eq!(
        rights_result["skipped_fields"][0]["reason"],
        "already_populated"
    );
    assert!(!rights_result.to_string().contains("SYNTHETIC_CERT_ONLY"));
    assert_eq!(
        f.db.get_asset_rights(&f.first)
            .unwrap()
            .unwrap()
            .certificate_text
            .as_bytes(),
        CERT.as_bytes()
    );
    let created = enabled.ok(
        folders,
        json!({"op":"create","root_id":f.root_id,"relative_path":"ordered/child"}),
    );
    assert!(f.library.join("ordered/child").is_dir());
    let undone = enabled.ok("clipex_undo_batch", json!({"batch_id":created["batch_id"]}));
    assert_eq!(undone["undone"], true);
    assert!(!f.library.join("ordered").exists());
    let result = enabled.rpc(
        "tools/call",
        json!({"name":ai,"arguments":{"asset_ids":[f.second]}}),
    );
    let error = fixture::support::client::tool_result(&result, true);
    assert_eq!(error["error"]["code"], "mcp_ai_not_configured");
}
