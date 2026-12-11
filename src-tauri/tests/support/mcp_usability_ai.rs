// 职责：通过真实 MCP 请求验收 AI 队列诊断和容量错误。
// 输入：临时素材库、本地队列、合成分析结果，无远程提供方。
// 输出：结构化失败、整数计数及可操作的近期失败摘要。
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use clipex_lib::{
    ai::AiService,
    models::{AiConfigUpdate, AiProviderKind, AiQueueAction},
};
use rusqlite::params;
use serde_json::json;

use crate::fixture::{call, tool_error, tool_result, Fixture};

const ENQUEUE: &str = "clipex_enqueue_ai_analyze";
const STATUS: &str = "clipex_ai_queue_status";
const PRIVATE_RESPONSE: &str = "fixture provider reply (private)";

struct CancelQueue(Arc<AiService>);

impl Drop for CancelQueue {
    fn drop(&mut self) {
        let _ = self.0.control(AiQueueAction::Cancel);
        let deadline = Instant::now() + Duration::from_secs(2);
        // The MCP engine and this guard retain the two owners after the worker exits.
        while Arc::strong_count(&self.0) > 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn queue_status_explains_results_and_reports_real_enqueue_errors() {
    let f = Fixture::new();
    let mut ai = AiService::new(f.db.clone(), f.data_dir.clone(), None, || true);
    ai.restrict_to_local(f.data_dir.clone());
    let ai = Arc::new(ai);
    ai.save_config(AiConfigUpdate {
        enabled: true,
        provider_kind: AiProviderKind::Local,
        base_url: "http://127.0.0.1:9".into(),
        model_id: "test-model".into(),
        ..Default::default()
    })
    .unwrap();
    let f = f.with_ai(ai.clone());
    let _cancel = CancelQueue(ai);
    let mut terminal = Vec::new();
    for (index, (status, code)) in [
        ("ready", None),
        ("failed", Some("ai_http_timeout")),
        ("failed", Some("ai_payload_timeout")),
        ("failed", Some("ai_payload_failed")),
        ("failed", Some(PRIVATE_RESPONSE)),
        ("unsupported", Some("ai_payload_unsupported")),
    ]
    .into_iter()
    .enumerate()
    {
        let asset_id = f.seed(
            &format!("terminal/{index}.mp3"),
            format!("ID3 terminal {index}").as_bytes(),
        );
        let time = 1_770_000_000_000 + index as i64;
        let item_id = asset_id.clone();
        f.db.writer().execute(move |conn| {
            conn.execute(
                "INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,keywords_json,media_traits,
                    provider_kind,model_id,source_fingerprint,error_code,analyzed_at,updated_at)
                 VALUES (?1,?2,'BGM配乐',?3,'[\"calm\"]','[]','','local','test-model','fixture',?4,?5,?5)",
                params![asset_id, status, PRIVATE_RESPONSE, code, time],
            )?;
            Ok(())
        }).unwrap();
        terminal.push((item_id, status, code, time));
    }

    let client = f.client(true);
    let missing = f.seed("missing.mp3", b"ID3 missing");
    f.mark_missing(&missing, "missing.mp3");
    tool_error(
        &call(&client, ENQUEUE, json!({"asset_ids":[missing]})),
        "asset_missing",
    );
    let ids = (0..200)
        .map(|index| {
            f.seed(
                &format!("queued/{index}.mp3"),
                format!("ID3 queued {index}").as_bytes(),
            )
        })
        .collect::<Vec<_>>();
    let overflow = f.seed("overflow.mp3", b"ID3 overflow");
    let response = call(&client, ENQUEUE, json!({"asset_ids":ids}));
    assert_eq!(tool_result(&response)["queued"].as_u64(), Some(200));
    tool_error(
        &call(&client, ENQUEUE, json!({"asset_ids":[overflow]})),
        "ai_queue_busy",
    );

    let response = call(&client, STATUS, json!({}));
    assert!(!response.to_string().contains(PRIVATE_RESPONSE));
    let status = tool_result(&response);
    assert_eq!(status["queue_available"], true);
    assert_eq!(status["phase"], "editor_pause");
    assert_eq!(
        status["counts"],
        json!({
            "pending":200,"running":0,"succeeded":1,"failed":4,"unsupported":1,
            "timeouts":2,"payload_failed":1
        })
    );
    assert_eq!(
        status["failure_counts"],
        json!({
            "ai_http_timeout":1,"ai_payload_timeout":1,"ai_payload_failed":1,
            "ai_unknown_failure":1,"ai_payload_unsupported":1
        })
    );
    let items = status["items"].as_array().unwrap();
    assert_eq!(items.len(), 5);
    for (item, (id, state, code, time)) in items.iter().zip(terminal.iter().skip(1).rev()) {
        let stable_code = code
            .filter(|value| *value != PRIVATE_RESPONSE)
            .unwrap_or("ai_unknown_failure");
        assert_eq!(item["asset_id"], *id);
        assert_eq!(item["status"], *state);
        assert_eq!(item["error_code"], stable_code);
        assert_eq!(item["updated_at"].as_i64(), Some(*time));
        assert!(item["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty()));
    }
    let limited = call(&client, STATUS, json!({"recent_failures_limit":2}));
    let limited = tool_result(&limited);
    assert_eq!(limited["items"].as_array().unwrap().as_slice(), &items[..2]);
    assert_eq!(limited["counts"], status["counts"]);
    let invalid = call(&client, STATUS, json!({"recent_failures_limit":101}));
    assert_eq!(invalid["error"]["code"], -32602);
    assert_eq!(invalid["error"]["data"]["code"], "invalid_args");
}
