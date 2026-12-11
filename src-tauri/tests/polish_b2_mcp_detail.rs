// 职责：回归验证 MCP 详情、精确筛选及标签外键事务。
// 输入：隔离的合成素材库、缓存与真实回环工具调用。
// 输出：对 UI 备注一致性、在线范围、脱敏及可逆写入的断言。
#![cfg(windows)]

#[allow(dead_code, unused_imports)]
#[path = "support/stage5c_mcp_fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/stage5c_mcp_support.rs"]
mod support;

use std::fs;

use clipex_lib::media::{
    proxy_cache::{CacheKind, ProxyCache, ProxyKey},
    video_probe::SourceStamp,
};
use fixture::{Fixture, SOURCE};
use serde_json::{json, Value};
use uuid::Uuid;

const SEARCH: &str = "clipex_search_assets";
const DETAIL: &str = "clipex_get_assets_detail";
const TAG: &str = "clipex_batch_tag_assets";
const UNDO: &str = "clipex_undo_batch";

#[test]
fn detail_matches_ui_note_and_exposes_only_online_safe_fields() {
    let f = Fixture::new();
    let device = Uuid::new_v4();
    let note = format!(
        "  参考 https://example.test/music\r\n{}\n尾部不能丢失。  ",
        "原始正文".repeat(80)
    );
    let baseline = f.db.get_asset_detail(&f.first).unwrap().note_updated_at;
    f.db.upsert_note(&f.first, note.clone(), baseline, &device.to_string())
        .unwrap();
    let tags: Vec<_> = (0..70).map(|n| format!("完整/标签-{n:02}")).collect();
    f.db.set_asset_tags(&f.first, tags.clone(), &device.to_string())
        .unwrap();
    let stamp = SourceStamp::read(&f.library.join(SOURCE)).unwrap();
    let cache = ProxyCache::new(&f.data_dir).unwrap();
    let key = ProxyKey::new(
        Uuid::parse_str(&f.first).unwrap(),
        stamp,
        CacheKind::Probe,
        u64::from_le_bytes(*b"specs\0\0\x02"),
    );
    cache
        .store(
            &key,
            &serde_json::to_vec(&json!({"specs":{
                "kind":"audio", "fileSize":stamp.file_size, "modifiedAtMs":stamp.mtime_ms,
                "durationMs":2000, "audioCodec":"mp3", "sampleRate":48000, "channels":2
            }}))
            .unwrap(),
        )
        .unwrap();
    let offline = f.library.with_file_name("OfflineLibrary");
    fs::create_dir(&offline).unwrap();
    let root = f.db.add_root(&offline, &f.data_dir).unwrap().root_id;
    let offline_id = support::seed(
        &f.db,
        &offline,
        &root,
        &device.to_string(),
        "offline.mp3",
        b"off",
    );
    let not_found = Uuid::new_v4().to_string();
    let missing_id = f.third.clone();
    f.db.writer()
        .execute(move |conn| {
            conn.execute(
                "UPDATE locations SET missing=1 WHERE asset_id=?1",
                [&missing_id],
            )
        })
        .unwrap();
    let renamed = offline.with_file_name("RenamedOfflineLibrary");
    assert_eq!(renamed.parent(), offline.parent());
    fs::rename(&offline, renamed).unwrap();

    let c = f.client(false);
    let response = c.ok(
        DETAIL,
        json!({"asset_ids":[f.first,offline_id,f.second,not_found,f.third]}),
    );
    assert_eq!(response["missing"], json!([offline_id, not_found, f.third]));
    let item = &response["items"][0];
    let ui = f.db.get_asset_detail(&f.first).unwrap();
    assert_eq!(item["note_body"], ui.note_body);
    assert_eq!(item["note_body"], note);
    assert_eq!(item["has_note"], ui.card.has_note);
    assert_eq!(item["note_summary"].as_str().unwrap().chars().count(), 160);
    assert_eq!(item["asset_id"], f.first);
    assert_eq!(item["relative_path"], SOURCE);
    assert_eq!(item["file_name"], "scary.mp3");
    assert_eq!(item["media_kind"], "audio");
    assert_eq!(item["rating"], 2);
    assert_eq!(item["tags"], json!(tags));
    assert_eq!(item["specs"]["duration_ms"], 2000);
    assert_eq!(item["specs"]["audio_codec"], "mp3");
    assert_eq!(item["specs"]["sample_rate"], 48000);
    assert_eq!(
        item["rights"],
        json!({"rights_status":"royalty_free", "effective_badge":"pixabay_certified",
        "has_certificate":true,"source_platform":"Pixabay","author":"合成作者",
        "source_url":"https://pixabay.com/music/example-1234/"})
    );
    let other = &response["items"][1];
    assert_eq!(other["asset_id"], f.second);
    assert_eq!(other["has_note"], false);
    assert_eq!(other["note_body"], "");
    assert_eq!(other["note_summary"], Value::Null);
    assert_eq!(other["specs"]["duration_ms"], 1880);
    assert_eq!(
        other["ai"],
        json!({"category":"音效SFX","summary":"逼近的脚步","moods":["悬疑"]})
    );
    assert_eq!(response["items"].as_array().unwrap().len(), 2);
    let wire = response.to_string();
    assert!(!wire.contains("SYNTHETIC_CERT_ONLY") && !wire.contains("certificate_text"));
    let root_json = json!(f.library).to_string();
    assert!(!wire.contains(root_json.trim_matches('"')));
    assert!(!wire
        .as_bytes()
        .windows(3)
        .any(|b| b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'));
    let page = c.ok(SEARCH, json!({"filename_contains":"SCARY"}));
    assert_eq!(page["items"][0]["note_summary"], item["note_summary"]);
}

#[test]
fn detail_rejects_out_of_range_and_redacts_note_paths() {
    let f = Fixture::new();
    let c = f.client(false);
    let listed = c.rpc("tools/list", json!({}));
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == DETAIL)
        .unwrap();
    assert_eq!(
        tool["inputSchema"]["properties"]["asset_ids"]["maxItems"],
        500
    );
    let boundary = c.ok(DETAIL, json!({"asset_ids":vec![f.first.clone(); 500]}));
    assert_eq!(boundary["items"].as_array().unwrap().len(), 1);
    assert_eq!(boundary["missing"], json!([]));
    for count in [0, 501] {
        let args = json!({"asset_ids":vec![f.first.clone(); count]});
        let error = c.rpc("tools/call", json!({"name":DETAIL,"arguments":args}));
        assert_eq!(error["error"]["code"], -32602);
        assert_eq!(error["error"]["data"]["code"], "mcp_detail_limit");
        assert!(error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("1 至 500"));
    }
    c.refused(DETAIL, json!({"asset_ids":[f.first],"extra":true}));
    let device = Uuid::new_v4().to_string();
    let raw = format!("保留这段\r\n原始目录：{}\r\n结束", f.library.display());
    let baseline = f.db.get_asset_detail(&f.first).unwrap().note_updated_at;
    let clipex_lib::models::NoteWriteResult::Saved(saved) =
        f.db.upsert_note(&f.first, raw, baseline, &device).unwrap()
    else {
        panic!("matching note unexpectedly conflicted");
    };
    let output = c.ok(DETAIL, json!({"asset_ids":[f.first]}));
    assert_eq!(
        output["items"][0]["note_body"],
        "保留这段\r\n[本地路径已隐藏]\r\n结束"
    );
    assert_eq!(output["items"][0]["has_note"], true);
    let note = "普通行\nAuthorization: Bearer example-sensitive-marker";
    f.db.upsert_note(&f.first, note.into(), Some(saved.updated_at), &device)
        .unwrap();
    f.db.set_asset_tags(
        &f.first,
        vec!["api-key=example-sensitive-marker".into()],
        &device,
    )
    .unwrap();
    let detail = c.ok(DETAIL, json!({"asset_ids":[f.first]}));
    assert_eq!(detail["items"][0]["note_body"], "普通行\n[凭据已隐藏]");
    assert!(!detail.to_string().contains("example-sensitive-marker"));
    let search = c.ok(SEARCH, json!({"filename_contains":"scary"}));
    assert!(!search.to_string().contains("example-sensitive-marker"));
}

#[test]
fn exact_filters_are_literal_case_insensitive_and_combined_before_pagination() {
    let f = Fixture::new();
    let device = Uuid::new_v4().to_string();
    let literal = support::seed(
        &f.db,
        &f.library,
        &f.root_id,
        &device,
        "未分类/ÄB_100%.mp3",
        b"literal",
    );
    f.db.upsert_note(&literal, "首行\nÄB_100%".into(), None, &device)
        .unwrap();
    let baseline = f.db.get_asset_detail(&f.first).unwrap().note_updated_at;
    f.db.upsert_note(&f.first, "片段 ÄBX100X".into(), baseline, &device)
        .unwrap();
    f.db.upsert_note(&f.third, " \n\u{3000}".into(), None, &device)
        .unwrap();
    let c = f.client(false);
    let cases = [
        (json!({"note_contains":"äb_100%"}), vec![&literal]),
        (json!({"filename_contains":"äb_100%"}), vec![&literal]),
        (json!({"note_contains":"äb%"}), vec![]),
        (json!({"filename_contains":"äb%"}), vec![]),
        (
            json!({"note_contains":"%' OR 1=1 --","filename_contains":"%' OR 1=1 --"}),
            vec![],
        ),
        (json!({"has_note":true}), vec![&f.first, &literal]),
        (json!({"has_note":false}), vec![&f.second, &f.third]),
        (json!({"has_ai":true}), vec![&f.second]),
        (json!({"has_ai":false}), vec![&f.first, &f.third, &literal]),
        (json!({"rights_status":"royalty_free"}), vec![&f.first]),
        (json!({"rights_status":"pixabay_certified"}), vec![&f.first]),
        (json!({"rights_status":"paid_commercial"}), vec![]),
        (
            json!({"rights_status":"unknown"}),
            vec![&f.second, &f.third, &literal],
        ),
        (json!({"has_certificate":true}), vec![&f.first]),
        (
            json!({"has_certificate":false}),
            vec![&f.second, &f.third, &literal],
        ),
    ];
    for (args, mut expected) in cases {
        let page = c.ok(SEARCH, args.clone());
        let mut actual: Vec<_> = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["asset_id"].as_str().unwrap())
            .collect();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected, "{args}");
        assert_eq!(page["total"], actual.len());
    }
    for (name, invalid) in [
        ("has_note", json!("false")),
        ("rights_status", json!("invented")),
    ] {
        c.refused(SEARCH, json!({(name):invalid}));
    }
    let args = json!({"root_id":f.root_id,"folder_rel":"未分类","tag":"creepy","ai_mood":"悬疑",
        "has_note":false,"has_ai":true,"rights_status":"unknown","has_certificate":false,
        "filename_contains":"CREEPY","limit":1,"offset":1});
    let page = c.ok(SEARCH, args);
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"], json!([]));
    assert_eq!(page["facets"]["moods"], json!([{"value":"悬疑","count":1}]));
}

#[path = "support/polish_b2_mcp_tags.rs"]
mod tags;
