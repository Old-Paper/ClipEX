// 职责：验证从裸素材到可查询的完整公开 MCP 工作流。
// 输入：缺少标签、备注、版权行的合成音频和暂停的 AI 队列。
// 输出：成功写入、精确过滤命中及只读工具结果。
use super::{snapshot::Snapshot, Case, Registry, AI, AI_STATUS, RECENT, RIGHTS, TAG, UPDATE};
use serde_json::{json, Value};

pub(crate) fn run(reg: &mut Registry) {
    let case = Case::new();
    let c = case.connect(reg, true);
    let id = &case.bare;
    let conn = super::snapshot::connection(&case);
    for table in ["asset_tags", "notes", "asset_rights", "asset_ai"] {
        let n: i64 = conn
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE asset_id=?"),
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0, "fixture should lack a {table} row");
    }
    drop(conn);
    let tag = reg.ok(&c, TAG, json!({"asset_ids":[id],"add_tags":["matrix-new"]}));
    assert_eq!(tag["affected_count"], 1);
    let update = reg.ok(
        &c,
        UPDATE,
        json!({"items":[{"asset_id":id,"rating":4,"note":"matrix notes"}]}),
    );
    assert_eq!(update["affected_count"], 1);
    let rights = reg.ok(&c, RIGHTS, json!({"items":[{"asset_id":id,"rights_status":"royalty_free","author":"Matrix Author","source_platform":"Pixabay","source_url":"https://pixabay.com/music/matrix-901/"}]}));
    assert_eq!(rights["affected_count"], 1);

    let before = Snapshot::capture(&case);
    reg.denied(&c, AI, json!({"asset_ids":[id]}), "mcp_ai_not_configured");
    before.same(&case);
    case.configure_ai();
    let queued = reg.ok(&c, AI, json!({"asset_ids":[id]}));
    assert_eq!(
        queued,
        json!({"dry_run":false,"batch_id":null,"affected_count":1,"queued":1,"skipped":0,"skipped_assets":[]})
    );
    assert_ne!(Snapshot::capture(&case).queue, before.queue);

    let read_only = case.connect(reg, false);
    let status = reg.ok(&read_only, AI_STATUS, json!({"recent_failures_limit":0}));
    assert_eq!(status["queue_available"], true);
    assert_eq!(status["counts"]["pending"], 1);
    assert_eq!(status["counts"]["running"], 0);
    assert_eq!(status["counts"]["succeeded"], 1);
    assert_eq!(status["items"], json!([]));
    let detail = reg.ok(
        &read_only,
        "clipex_get_assets_detail",
        json!({"asset_ids":[id]}),
    );
    assert_eq!(detail["missing"], json!([]));
    assert_eq!(detail["items"].as_array().unwrap().len(), 1);
    let item = &detail["items"][0];
    assert_eq!(item["asset_id"], *id);
    assert_eq!(item["root_id"], case.f.root_id);
    assert_eq!(item["relative_path"], "bare/matrix.mp3");
    assert_eq!(item["rating"], 4);
    assert_eq!(item["tags"], json!(["matrix-new"]));
    assert_eq!(item["note_body"], "matrix notes");
    assert_eq!(item["has_note"], true);
    assert_eq!(item["rights"]["rights_status"], "royalty_free");
    assert_eq!(item["rights"]["source_platform"], "Pixabay");
    assert_eq!(item["rights"]["author"], "Matrix Author");
    assert_eq!(
        item["rights"]["source_url"],
        "https://pixabay.com/music/matrix-901/"
    );
    assert_eq!(item["rights"]["has_certificate"], false);
    assert_eq!(item["ai"], Value::Null, "queued is not analyzed");

    let search = reg.ok(&read_only, "clipex_search_assets", json!({"root_id":case.f.root_id,"note_contains":"matrix notes","filename_contains":"matrix","has_note":true,"has_ai":false,"has_certificate":false,"rights_status":"royalty_free"}));
    assert_eq!(search["items"].as_array().unwrap().len(), 1);
    assert_eq!(search["items"][0]["asset_id"], *id);
    let libs = reg.ok(&read_only, "clipex_list_libraries", json!({}));
    assert_eq!(libs["items"].as_array().unwrap().len(), 1);
    assert_eq!(libs["items"][0]["root_id"], case.f.root_id);
    let dirs = reg.ok(
        &read_only,
        "clipex_list_folders",
        json!({"root_id":case.f.root_id}),
    );
    assert!(dirs.to_string().contains("bare"));
    let tags = reg.ok(
        &read_only,
        "clipex_list_tags",
        json!({"root_id":case.f.root_id}),
    );
    assert!(tags.to_string().contains("matrix-new"));
    let batches = reg.ok(&read_only, RECENT, json!({}));
    assert_eq!(
        batches["items"].as_array().unwrap().len(),
        3,
        "AI should not create an undo batch"
    );
    assert_eq!(batches["items"][0]["batch_id"], rights["batch_id"]);
    let dupes = reg.ok(
        &read_only,
        "clipex_find_duplicates",
        json!({"root_id":case.f.root_id,"mode":"hash"}),
    );
    assert_eq!(dupes["groups"], json!([]));
    assert_eq!(dupes["skipped_no_hash"], 0);
}
