// 职责：验证新增 MCP 写工具及 AI 排队的可逆性和边界。
// 输入：临时数据库、真实目录和不连接任何端点的 AI 队列。
// 输出：版权证据、目录补偿、Guard 避让和重入断言。
use super::*;
use crate::{
    ai::AiService,
    models::{AiConfigUpdate, AiProviderKind},
};

#[test]
fn rights_preview_fill_and_undo_leave_evidence_untouched() {
    let f = Fixture::new();
    let (id, device) = (f.ids[0].clone(), Uuid::new_v4().to_string());
    f.engine.db.writer().execute(move |c| {
        c.execute("INSERT INTO asset_rights(asset_id,source_platform,author_name,license_status,certificate_text,certificate_saved_at,updated_at,device_id) VALUES(?,'Original','   ','unknown',?,1,1,?)",params![id,CERT,device])
    }).unwrap();
    let id = f.ids[0].clone();
    let read = || {
        f.engine.db.read(|c| Ok(c.query_row(
        "SELECT source_platform,author_name,source_url,license_status,CAST(certificate_text AS BLOB),updated_at FROM asset_rights WHERE asset_id=?",
        [&id], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?, r.get::<_,Option<String>>(2)?,
            r.get::<_,String>(3)?, r.get::<_,Vec<u8>>(4)?, r.get::<_,i64>(5)?)))?)).unwrap()
    };
    let original = read();
    let before = f.snapshot();
    let mut args = json!({"items":[{"asset_id":id,"source_platform":"Other","author":"New author","source_url":"https://example.invalid/item","rights_status":"royalty_free"}],"dry_run":true});
    let preview = f.call(RIGHTS, args.clone());
    assert_eq!(preview["affected_count"], 1);
    assert_eq!(
        preview["preview"]["filled_fields"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        preview["preview"]["skipped_fields"][0]["field"],
        "source_platform"
    );
    assert_eq!(f.snapshot(), before);
    let empty = f.call(RIGHTS, json!({"asset_ids":[id]}));
    assert_eq!(empty["affected_count"], 0);
    assert_eq!(empty["skipped_fields"].as_array().unwrap().len(), 4);
    assert_eq!(f.snapshot(), before);
    args["dry_run"] = json!(false);
    let result = f.call(RIGHTS, args);
    let applied = read();
    assert_eq!(applied.0, original.0);
    assert_eq!(applied.1, "New author");
    assert_eq!(applied.2.as_deref(), Some("https://example.invalid/item"));
    assert_eq!(applied.3, "royalty_free");
    assert_eq!(applied.4, CERT.as_bytes());
    assert!(applied.5 > original.5);
    assert_eq!(f.undo(&result)["undone"], true);
    let restored = read();
    assert_eq!(
        (
            &restored.0,
            &restored.1,
            &restored.2,
            &restored.3,
            &restored.4
        ),
        (
            &original.0,
            &original.1,
            &original.2,
            &original.3,
            &original.4
        )
    );
    assert!(restored.5 > applied.5, "undo must be visible to sync");
    assert_eq!(tree(&f.library), before.1);
    let new = f.call(
        RIGHTS,
        json!({"items":[{"asset_id":f.ids[1],"author":"New"}]}),
    );
    assert!(f.engine.db.get_asset_rights(&f.ids[1]).unwrap().is_some());
    f.undo(&new);
    assert!(f.engine.db.get_asset_rights(&f.ids[1]).unwrap().is_none());
}

#[test]
fn folders_preview_safety_undo_and_nonempty_compensation() {
    let f = Fixture::new();
    let create = json!({"op":"create","root_id":f.root,"relative_path":"a/b"});
    let folder = |op: &str, path: &str| json!({"op":op,"root_id":f.root,"relative_path":path});
    let before = f.snapshot();
    for path in [
        "../outside",
        "C:/outside",
        "/outside",
        "\\\\server\\share",
        "a/NUL.txt",
        "a/trailing. ",
    ] {
        let err = f
            .engine
            .tool(FOLDERS, folder("create", path), true)
            .unwrap_err();
        assert!(!err.base.message.contains(f.library.to_str().unwrap()));
    }
    assert!(f
        .engine
        .tool(FOLDERS, folder("remove_empty", "sound"), true)
        .is_err());
    let mut dry = create.clone();
    dry["dry_run"] = json!(true);
    assert_eq!(f.call(FOLDERS, dry)["affected_count"], 2);
    assert_eq!(f.snapshot(), before);
    let result = f.call(FOLDERS, create);
    let user_file = f.library.join("a/.keep");
    let moved = f._temp.path().join("kept-file");
    fs::write(&user_file, b"user file").unwrap();
    let failure = f.engine.tool(
        "clipex_undo_batch",
        json!({"batch_id":result["batch_id"]}),
        true,
    );
    assert!(failure.is_err());
    assert_eq!(fs::read(&user_file).unwrap(), b"user file");
    assert!(f.library.join("a/b").is_dir());
    fs::rename(&user_file, &moved).unwrap();
    assert_eq!(f.undo(&result)["undone"], true);
    assert_eq!(tree(&f.library), before.1);
    let mut rename = folder("rename", "sound");
    rename["new_name"] = json!("sounds");
    let pre_rename = f.snapshot();
    rename["dry_run"] = json!(true);
    assert_eq!(
        f.call(FOLDERS, rename.clone())["preview"]["indexed_count"],
        3
    );
    assert_eq!(f.snapshot(), pre_rename);
    rename["dry_run"] = json!(false);
    let renamed = f.call(FOLDERS, rename);
    assert!(f.library.join("sounds/base.mp3").is_file());
    let relative = || {
        f.engine
            .db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT rel_path FROM locations WHERE asset_id=?",
                    [&f.ids[0]],
                    |r| r.get::<_, String>(0),
                )?)
            })
            .unwrap()
    };
    assert_eq!(relative(), "sounds/base.mp3");
    f.undo(&renamed);
    assert_eq!(relative(), "sound/base.mp3");
    assert_eq!(tree(&f.library), before.1);
    fs::create_dir(f.library.join("empty")).unwrap();
    let pre_remove = f.snapshot();
    let mut remove = folder("remove_empty", "empty");
    remove["dry_run"] = json!(true);
    assert_eq!(f.call(FOLDERS, remove.clone())["affected_count"], 1);
    assert_eq!(f.snapshot(), pre_remove);
    remove["dry_run"] = json!(false);
    let removed = f.call(FOLDERS, remove);
    assert!(!f.library.join("empty").exists());
    f.undo(&removed);
    assert_eq!(tree(&f.library), pre_remove.1);
}

#[test]
fn ai_unconfigured_skip_force_and_preview() {
    let mut f = Fixture::new();
    let ai = Arc::new(AiService::new(
        f.engine.db.clone(),
        f.engine.data.clone(),
        None,
        || true,
    ));
    f.engine = f.engine.with_ai(ai.clone());
    let requested = json!({"asset_ids":[f.ids[0]]});
    let before = f.snapshot();
    assert_eq!(
        f.engine
            .tool(AI, requested.clone(), true)
            .unwrap_err()
            .base
            .code,
        "mcp_ai_not_configured"
    );
    assert_eq!(f.snapshot(), before);
    ai.save_config(AiConfigUpdate {
        enabled: true,
        provider_kind: AiProviderKind::Local,
        base_url: "http://127.0.0.1:9".into(),
        model_id: "synthetic".into(),
        ..Default::default()
    })
    .unwrap();
    let id = f.ids[0].clone();
    f.engine.db.writer().execute(move |c| c.execute(
        "INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,keywords_json,media_traits,source_fingerprint,provider_kind,model_id,analyzed_at,updated_at) VALUES(?,'ready','音效SFX','test','[\"mood\"]','[]','test','same','local','synthetic',1,1)", [&id])).unwrap();
    let before = f.snapshot();
    let receipt = |dry_run, queued, skipped| {
        json!({"dry_run":dry_run,"batch_id":null,"affected_count":queued,"queued":queued,
            "skipped":skipped,"skipped_assets":[]})
    };
    assert_eq!(f.call(AI, requested), receipt(false, 0, 1));
    let mut forced = json!({"asset_ids":[f.ids[0]],"force_reanalyze":true,"dry_run":true});
    let queue = serde_json::to_value(ai.queue_view()).unwrap();
    assert_eq!(f.call(AI, forced.clone()), receipt(true, 1, 0));
    assert_eq!(serde_json::to_value(ai.queue_view()).unwrap(), queue);
    assert_eq!(f.snapshot(), before);
    forced["dry_run"] = json!(false);
    assert_eq!(f.call(AI, forced.clone()), receipt(false, 1, 0));
    assert_eq!(f.call(AI, forced), receipt(false, 0, 1));
    assert_eq!(f.snapshot(), before);
    ai.cancel_all();
}
