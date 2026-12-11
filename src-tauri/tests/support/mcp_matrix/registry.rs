// 职责：登记真正执行的工具调用并检查所有公开响应脱敏。
// 输入：真实回环客户端、合成库路径及测试凭据。
// 输出：解码后的工具值和与动态目录相等的已测集合。
use crate::fixture::{request, support::client::tool_result, Client};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};

pub(super) const MOCK_KEY: &str = "synthetic-matrix-key-never-echo";

#[derive(Default)]
pub(crate) struct Registry {
    registered: BTreeSet<String>,
    exercised: BTreeSet<String>,
    forbidden: BTreeSet<String>,
}

impl Registry {
    pub(super) fn connect(&mut self, c: &Client, library: &Path, data: &Path) {
        for p in [library, data, library.parent().unwrap()] {
            let p = p.to_string_lossy();
            self.forbidden
                .extend([p.to_lowercase(), p.replace('\\', "/").to_lowercase()]);
        }
        self.forbidden.insert(MOCK_KEY.to_lowercase());
        self.forbidden
            .insert(c.auth.strip_prefix("Bearer ").unwrap().to_lowercase());
        let response = self.rpc(c, "tools/list", json!({}));
        let entries = response["result"]["tools"].as_array().unwrap();
        let names: BTreeSet<_> = entries
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(entries.len(), 17);
        assert_eq!(names.len(), entries.len(), "duplicate public registration");
        if self.registered.is_empty() {
            self.registered = names;
        } else {
            assert_eq!(self.registered, names);
        }
    }

    fn scrub(&self, text: &str) {
        let lower = text.to_lowercase();
        for fragment in &self.forbidden {
            assert!(
                !lower.contains(fragment),
                "fixture path or credential leaked"
            );
        }
        assert!(
            !text
                .as_bytes()
                .windows(3)
                .any(|w| { w[0].is_ascii_alphabetic() && w[1] == b':' && w[2] == b'\\' }),
            "drive path leaked"
        );
        for fragment in [
            "foreign key constraint failed",
            "no such table",
            "sqlite error",
            "sql execution error",
            "unique constraint failed",
            "check constraint failed",
            "not null constraint failed",
        ] {
            assert!(!lower.contains(fragment), "raw SQL error leaked");
        }
    }

    fn inspect(&self, value: &Value) {
        match value {
            Value::String(s) => {
                self.scrub(s);
                if let Ok(nested @ (Value::Array(_) | Value::Object(_))) = serde_json::from_str(s) {
                    self.inspect(&nested);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| self.inspect(v)),
            Value::Object(fields) => fields.iter().for_each(|(k, v)| {
                self.scrub(k);
                self.inspect(v);
            }),
            _ => {}
        }
    }

    fn rpc(&self, c: &Client, method: &str, params: Value) -> Value {
        let (status, body) = c.post(&request(method, params), Some(&c.auth), None, None);
        self.scrub(&body);
        assert_eq!(status, 200, "HTTP status for {method}");
        let response: Value = serde_json::from_str(&body).expect("JSON-RPC body");
        self.inspect(&response);
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], 1);
        response
    }

    fn call(&mut self, c: &Client, name: &str, arguments: Value) -> Value {
        self.rpc(
            c,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
        )
    }

    pub(super) fn ok(&mut self, c: &Client, name: &str, arguments: Value) -> Value {
        let response = self.call(c, name, arguments);
        let decoded = tool_result(&response, false).clone();
        self.exercised.insert(name.to_owned());
        decoded
    }

    pub(super) fn denied_rpc(
        &mut self,
        c: &Client,
        name: &str,
        arguments: Value,
        rpc_code: i32,
        expected: &str,
    ) {
        let response = self.call(c, name, arguments);
        assert!(response.get("result").is_none(), "{name}: {response}");
        assert_eq!(response["error"]["code"], rpc_code, "{name}: {response}");
        assert_eq!(
            response["error"]["data"]["code"], expected,
            "{name}: {response}"
        );
    }

    pub(super) fn denied(&mut self, c: &Client, name: &str, arguments: Value, expected: &str) {
        let response = self.call(c, name, arguments);
        let structured = tool_result(&response, true);
        assert_eq!(structured["error"]["code"], expected, "{name}: {response}");
    }

    pub(crate) fn finish(self) {
        assert_eq!(
            self.exercised, self.registered,
            "every public tool must execute a matrix case"
        );
    }
}
