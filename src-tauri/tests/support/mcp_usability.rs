// 职责：为可用性回归构建隔离的素材库和真实 MCP 回环客户端。
// 输入：合成素材、可选的本机 AI 服务及写权限。
// 输出：具备 Bearer 认证和 MCP 版本协商的测试夹具。
use clipex_lib::{ai::AiService, db::AppDb, mcp::McpService};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[allow(dead_code)]
#[path = "stage5c_mcp_support.rs"]
mod support;
pub use support::client::Client;

pub struct Fixture {
    pub service: McpService,
    pub db: Arc<AppDb>,
    pub library: PathBuf,
    pub data_dir: PathBuf,
    pub root_id: String,
    pub device: String,
    _temp: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let temp = tempfile::Builder::new()
            .prefix("clipex-")
            .tempdir()
            .unwrap();
        let library = temp.path().join("library");
        let data_dir = temp.path().join("private-data");
        fs::create_dir(&library).unwrap();
        let db = Arc::new(AppDb::open(&data_dir.join("library.db")).unwrap());
        let root_id = db.add_root(&library, &data_dir).unwrap().root_id;
        let service = McpService::new(db.clone(), data_dir.clone());
        Self {
            service,
            db,
            library,
            data_dir,
            root_id,
            device: Uuid::new_v4().to_string(),
            _temp: temp,
        }
    }

    pub fn with_ai(mut self, ai: Arc<AiService>) -> Self {
        self.service = McpService::standalone(self.db.clone(), self.data_dir.clone(), Some(ai));
        self
    }

    pub fn seed(&self, relative: &str, bytes: &[u8]) -> String {
        self.seed_at(&self.library, &self.root_id, relative, bytes)
    }

    pub fn seed_at(&self, library: &Path, root: &str, relative: &str, bytes: &[u8]) -> String {
        support::seed(&self.db, library, root, &self.device, relative, bytes)
    }

    pub fn mark_missing(&self, id: &str, relative: &str) {
        fs::remove_file(self.library.join(relative)).unwrap();
        let id = id.to_owned();
        self.db
            .writer()
            .execute(move |conn| {
                let changed =
                    conn.execute("UPDATE locations SET missing=1 WHERE asset_id=?1", [&id])?;
                assert_eq!(changed, 1);
                Ok(())
            })
            .unwrap();
    }

    pub fn client(&self, allow_writes: bool) -> Client {
        let client = support::client(&self.service, allow_writes);
        let init = client.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "ClipEX usability tests", "version": "1"}
            }),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        let (status, body) = client.post(
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            Some(&client.auth),
            None,
            None,
        );
        assert_eq!(status, 202);
        assert!(body.is_empty());
        client
    }
}

pub fn call(client: &Client, name: &str, arguments: Value) -> Value {
    client.rpc("tools/call", json!({"name": name, "arguments": arguments}))
}

pub fn tool_result(response: &Value) -> &Value {
    assert_eq!(response["result"]["isError"], false, "{response}");
    structured(response)
}

fn structured(response: &Value) -> &Value {
    let result = &response["result"];
    let structured = &result["structuredContent"];
    assert!(
        structured.is_object(),
        "missing structured content: {response}"
    );
    let text = result["content"][0]["text"].as_str().unwrap();
    assert_eq!(&serde_json::from_str::<Value>(text).unwrap(), structured);
    structured
}

pub fn tool_error(response: &Value, code: &str) -> Value {
    assert_eq!(response["result"]["isError"], true, "{response}");
    let error = &structured(response)["error"];
    assert_eq!(error["code"], code, "{response}");
    assert!(error["message"].as_str().is_some_and(|s| !s.is_empty()));
    error.clone()
}
