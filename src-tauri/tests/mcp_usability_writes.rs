// 职责：通过实际回环服务验收 MCP 整理与计数契约。
// 输入：隔离挂载、合成素材和已认证的 MCP 请求。
// 输出：限流、默认补全、显式覆盖、标签治理、跳过与数字类型断言。
#![cfg(windows)]

#[path = "support/mcp_usability_ai.rs"]
mod ai;
#[path = "support/mcp_usability_counts.rs"]
mod counts;
#[allow(dead_code)]
#[path = "support/mcp_usability.rs"]
mod fixture;

use std::fs;

use clipex_lib::models::{LicenseStatus, SaveAssetRightsRequest};
use fixture::{call, tool_error, tool_result, Fixture};
use serde_json::json;

const RIGHTS: &str = "clipex_batch_fill_rights";
const GOVERNANCE: &str = "clipex_merge_or_rename_tags";
const TAG: &str = "clipex_batch_tag_assets";
const UNDO: &str = "clipex_undo_batch";

#[test]
fn ordinary_write_burst_succeeds_before_rate_limit() {
    let f = Fixture::new();
    let id = f.seed("initial/sample.mp3", b"ID3-rate");
    fs::create_dir(f.library.join("alternate")).unwrap();
    let client = f.client(true);
    for index in 0..13 {
        let (source, target) = if index % 2 == 0 {
            ("initial", "alternate")
        } else {
            ("alternate", "initial")
        };
        let response = call(
            &client,
            "clipex_batch_move_assets",
            json!({"asset_ids":[id],"target_rel_dir":target}),
        );
        let result = tool_result(&response);
        assert_eq!(result["affected_count"].as_u64(), Some(1), "move {index}");
        assert!(result["batch_id"].is_string());
        assert!(!f.library.join(source).join("sample.mp3").exists());
        assert_eq!(
            fs::read(f.library.join(target).join("sample.mp3")).unwrap(),
            b"ID3-rate"
        );
    }
    let args = json!({"asset_ids":[id],"add_tags":["preview"],"dry_run":true});
    for _ in 0..64 {
        let response = call(&client, TAG, args.clone());
        if response["result"]["isError"] == true {
            let error = tool_error(&response, "rate_limited");
            assert!(error["retry_after_ms"].as_u64().is_some_and(|ms| ms > 0));
            assert_eq!(f.service.list_batches().unwrap().len(), 13);
            return;
        }
        assert_eq!(tool_result(&response)["affected_count"].as_u64(), Some(1));
    }
    panic!("no rate limit encountered after thirteen moves and sixty-four rapid previews");
}

#[test]
fn rights_overwrite_is_explicit_previewable_and_undoable() {
    let f = Fixture::new();
    let id = f.seed("sample.mp3", b"ID3-rights");
    let certificate = "SYNTHETIC_CERTIFICATE\r\n";
    f.db.save_asset_rights(
        SaveAssetRightsRequest {
            asset_id: id.clone(),
            license_status: LicenseStatus::RoyaltyFree,
            source_platform: "Fixture platform".into(),
            author_name: "Original author".into(),
            source_url: "https://example.com/original".into(),
            source_asset_id: "fixture-1".into(),
            license_label: "Fixture license".into(),
            downloaded_at: Some(1_770_000_000_000),
            certificate_text: Some(certificate.into()),
        },
        &f.device,
    )
    .unwrap();
    let client = f.client(true);
    let rights = || f.db.get_asset_rights(&id).unwrap().unwrap();
    let args = json!({"items":[{"asset_id":id,"author":"Updated author","rights_status":"paid_commercial"}]});
    let response = call(&client, RIGHTS, args.clone());
    let result = tool_result(&response);
    assert_eq!(result["affected_count"].as_u64(), Some(0));
    assert_eq!(result["skipped_fields"].as_array().unwrap().len(), 2);
    assert!(result["skipped_fields"]
        .as_array()
        .unwrap()
        .iter()
        .all(|field| field["reason"] == "already_populated"));
    assert_eq!(rights().author_name, "Original author");
    assert!(f.service.list_batches().unwrap().is_empty());

    let mut args = args;
    args["overwrite"] = json!(true);
    args["dry_run"] = json!(true);
    let response = call(&client, RIGHTS, args.clone());
    let preview = tool_result(&response);
    assert_eq!(preview["affected_count"].as_u64(), Some(1));
    assert_eq!(
        preview["preview"]["filled_fields"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(rights().author_name, "Original author");
    assert_eq!(rights().license_status, LicenseStatus::RoyaltyFree);
    assert!(f.service.list_batches().unwrap().is_empty());

    args["dry_run"] = json!(false);
    let response = call(&client, RIGHTS, args);
    let result = tool_result(&response);
    assert_eq!(result["affected_count"].as_u64(), Some(1));
    assert_eq!(result["filled_fields"], preview["preview"]["filled_fields"]);
    assert!(!response.to_string().contains(certificate.trim()));
    let updated = rights();
    assert_eq!(updated.author_name, "Updated author");
    assert_eq!(updated.license_status, LicenseStatus::PaidCommercial);
    assert_eq!(updated.source_url, "https://example.com/original");
    assert_eq!(updated.certificate_text, certificate);
    let undo = call(&client, UNDO, json!({"batch_id":result["batch_id"]}));
    assert_eq!(tool_result(&undo)["undone"], true);
    let restored = rights();
    assert_eq!(restored.author_name, "Original author");
    assert_eq!(restored.license_status, LicenseStatus::RoyaltyFree);
    assert_eq!(restored.certificate_text, certificate);
}

#[test]
fn governance_schema_and_dispatch_accept_three_distinct_modes() {
    let f = Fixture::new();
    let first = f.seed("first.mp3", b"ID3-first");
    let second = f.seed("second.mp3", b"ID3-second");
    f.db.set_asset_tags(&first, vec!["original".into()], &f.device)
        .unwrap();
    f.db.set_asset_tags(&second, vec!["alternate".into()], &f.device)
        .unwrap();
    let client = f.client(true);
    let list = client.rpc("tools/list", json!({}));
    let tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == GOVERNANCE)
        .unwrap();
    let alternatives = tool["inputSchema"]["oneOf"].as_array().unwrap();
    assert_eq!(alternatives.len(), 3);
    for (mode, required) in [
        ("merge", &["source_tags", "target_tag"][..]),
        ("rename", &["source_tag", "target_tag"][..]),
        ("cleanup", &["tags"][..]),
    ] {
        let branch = alternatives
            .iter()
            .find(|branch| {
                branch["properties"]["mode"]["const"] == mode
                    || branch["properties"]["mode"]["enum"] == json!([mode])
            })
            .unwrap_or_else(|| panic!("missing {mode} branch: {alternatives:?}"));
        let fields = branch["required"].as_array().unwrap();
        assert!(required.iter().all(|field| fields.contains(&json!(field))));
    }
    for args in [
        json!({"mode":"rename","source_tags":["original"],"target_tag":"renamed"}),
        json!({"mode":"merge","source_tag":"original","target_tag":"merged"}),
        json!({"mode":"cleanup","tags":["original"],"target_tag":"mixed"}),
    ] {
        let response = call(&client, GOVERNANCE, args);
        assert_eq!(response["error"]["code"], -32602, "{response}");
        assert_eq!(response["error"]["data"]["code"], "invalid_args");
    }
    let missing = call(&client, GOVERNANCE, json!({"mode":"cleanup","tags":["missing-source"]}));
    let missing = tool_error(&missing, "mcp_tag_missing");
    assert!(missing["message"].as_str().unwrap().contains("missing-source"));
    assert!(f.service.list_batches().unwrap().is_empty());
    for (args, count) in [
        (
            json!({"mode":"rename","source_tag":"original","target_tag":"renamed"}),
            1,
        ),
        (
            json!({"mode":"merge","source_tags":["renamed","alternate"],"target_tag":"merged"}),
            2,
        ),
        (json!({"mode":"cleanup","tags":["merged"]}), 2),
    ] {
        let response = call(&client, GOVERNANCE, args);
        assert_eq!(
            tool_result(&response)["affected_count"].as_u64(),
            Some(count)
        );
    }
    let tags = call(&client, "clipex_list_tags", json!({"root_id":f.root_id}));
    assert_eq!(tool_result(&tags)["items"], json!([]));
    assert!(f.library.join("first.mp3").is_file());
    assert!(f.library.join("second.mp3").is_file());
}

#[test]
fn skip_offline_reports_requested_ids_and_preserves_merge_bindings() {
    let f = Fixture::new();
    let online = f.seed("online.mp3", b"ID3-online");
    let removable = f.library.with_file_name("removable");
    fs::create_dir(&removable).unwrap();
    let offline_root = f.db.add_root(&removable, &f.data_dir).unwrap().root_id;
    let offline = f.seed_at(&removable, &offline_root, "offline.mp3", b"ID3-offline");
    let missing = f.seed("missing.mp3", b"ID3-missing");
    f.mark_missing(&missing, "missing.mp3");
    for id in [&offline, &online] {
        f.db.set_asset_tags(id, vec!["source".into()], &f.device)
            .unwrap();
    }
    let moved = removable.with_file_name("unavailable");
    fs::rename(&removable, &moved).unwrap();
    let client = f.client(true);
    tool_error(
        &call(
            &client,
            TAG,
            json!({"asset_ids":[online,offline],"add_tags":["selected"]}),
        ),
        "root_offline",
    );
    let mut ids = json!({"asset_ids":[online,offline,missing],"add_tags":["selected"]});
    ids["skip_offline"] = json!(true);
    ids["dry_run"] = json!(true);
    let response = call(&client, TAG, ids.clone());
    let preview = tool_result(&response);
    let skipped = &preview["preview"]["skipped_assets"];
    assert_eq!(preview["affected_count"].as_u64(), Some(1));
    let entries = skipped.as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.contains(&json!({"asset_id":offline,"reason":"root_offline"})));
    assert!(entries.contains(&json!({"asset_id":missing,"reason":"asset_missing"})));
    assert!(f.service.list_batches().unwrap().is_empty());
    ids["dry_run"] = json!(false);
    let response = call(&client, TAG, ids);
    assert_eq!(tool_result(&response)["skipped_assets"], *skipped);

    let mut merge = json!({"mode":"merge","source_tags":["source"],"target_tag":"destination"});
    tool_error(&call(&client, GOVERNANCE, merge.clone()), "root_offline");
    merge["skip_offline"] = json!(true);
    let response = call(&client, GOVERNANCE, merge);
    let result = tool_result(&response);
    assert_eq!(result["affected_count"].as_u64(), Some(1));
    assert_eq!(
        result["skipped_assets"],
        json!([{"asset_id":offline,"reason":"root_offline"}])
    );
    let tags = |root: &str| {
        let response = call(
            &client,
            "clipex_list_tags",
            json!({"root_id":root,"sort":"name"}),
        );
        tool_result(&response)["items"].clone()
    };
    assert_eq!(
        tags(&f.root_id),
        json!([{"tag":"destination","asset_count":1},{"tag":"selected","asset_count":1}])
    );
    fs::rename(&moved, &removable).unwrap();
    assert_eq!(
        tags(&offline_root),
        json!([{"tag":"source","asset_count":1}])
    );
    let undo = call(&client, UNDO, json!({"batch_id":result["batch_id"]}));
    assert_eq!(tool_result(&undo)["undone"], true);
    assert_eq!(
        tags(&f.root_id),
        json!([{"tag":"selected","asset_count":1},{"tag":"source","asset_count":1}])
    );
    assert_eq!(
        tags(&offline_root),
        json!([{"tag":"source","asset_count":1}])
    );
}
