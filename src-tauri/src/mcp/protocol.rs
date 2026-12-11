// 职责：处理无会话 MCP JSON-RPC 协商、通知和工具调用。
// 输入：已通过传输鉴权的 JSON 与当前写权限。
// 输出：MCP JSON、旧版有界批请求的响应数组或通知的空正文。
use serde_json::{json, Map, Value};

use super::{schema, tool_error::ToolError, Engine};

const CURRENT: &str = "2025-03-26";
const PREVIOUS: &str = "2024-11-05";
const MAX_RPC_BATCH: usize = 16;

pub(super) fn supports(version: &str) -> bool {
    matches!(version, CURRENT | PREVIOUS)
}

pub(super) fn handle(engine: &Engine, body: &[u8], writes: bool) -> Option<Vec<u8>> {
    let reply = match serde_json::from_slice::<Value>(body) {
        Err(_) => Some(error(Value::Null, -32700, "JSON 解析失败。")),
        Ok(Value::Array(requests)) if requests.is_empty() || requests.len() > MAX_RPC_BATCH => {
            Some(error(
                Value::Null,
                -32600,
                "JSON-RPC 批请求须包含 1 至 16 个项目。",
            ))
        }
        Ok(Value::Array(requests)) => {
            let values: Vec<_> = requests
                .into_iter()
                .filter_map(|r| request(engine, r, writes))
                .collect();
            (!values.is_empty()).then_some(Value::Array(values))
        }
        Ok(value) => request(engine, value, writes),
    };
    reply.map(|r| serde_json::to_vec(&r).expect("JSON value is serializable"))
}

fn request(engine: &Engine, value: Value, writes: bool) -> Option<Value> {
    let Some(fields) = value.as_object() else {
        return Some(invalid_request());
    };
    let id = fields.get("id");
    if id.is_some_and(|v| !(v.is_string() || v.is_i64() || v.is_u64()))
        || fields.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
    {
        return Some(invalid_request());
    }
    let Some(method) = fields.get("method").and_then(Value::as_str) else {
        return Some(invalid_request());
    };
    // Never execute a mutating tool without a request ID, even as a notification.
    let id = id?.clone();
    let empty = Map::new();
    let params = match fields.get("params") {
        None => &empty,
        Some(Value::Object(params)) => params,
        _ => return Some(error(id, -32602, "params 必须为对象。")),
    };
    let result = match method {
        "initialize" => {
            let Some(version) = params.get("protocolVersion").and_then(Value::as_str) else {
                return Some(error(id, -32602, "缺少 MCP protocolVersion。"));
            };
            json!({"protocolVersion": if supports(version) {version} else {CURRENT},
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "ClipEX", "version": env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": schema::tools()}),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, -32602, "缺少工具名。"));
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !args.is_object() {
                return Some(error(id, -32602, "arguments 必须为对象。"));
            }
            match engine.tool(name, args, writes) {
                Ok(output) => tool_result(output, false),
                Err(e) => return Some(tool_error(id, e)),
            }
        }
        _ => return Some(error(id, -32601, "未实现该方法。")),
    };
    Some(json!({"jsonrpc":"2.0", "id":id, "result":result}))
}

fn invalid_request() -> Value {
    error(Value::Null, -32600, "无效的 JSON-RPC 2.0 请求。")
}
fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code,"message":message}})
}

fn tool_result(output: Value, is_error: bool) -> Value {
    json!({"isError":is_error,"content":[{"type":"text","text":output.to_string()}],
        "structuredContent":output})
}

fn tool_error(id: Value, e: ToolError) -> Value {
    let base = e.base;
    let code = match base.code.as_str() {
        "mcp_write_disabled" => Some(-32001),
        "mcp_unknown_tool"
        | "invalid_args"
        | "invalid_batch"
        | "invalid_folder_path"
        | "invalid_tag"
        | "invalid_id"
        | "invalid_arguments"
        | "mcp_detail_limit" => Some(-32602),
        _ => None,
    };
    let base = public_error(base);
    if let Some(code) = code {
        return json!({"jsonrpc":"2.0", "id":id, "error":{
            "code":code,"message":base.message,"data":{"code":base.code}
        }});
    }
    let mut fields = e.details;
    fields.insert("code".into(), json!(base.code));
    fields.insert("message".into(), json!(base.message));
    let result = tool_result(json!({"error":fields}), true);
    json!({"jsonrpc":"2.0", "id":id, "result":result})
}

pub(super) fn public_error(mut base: crate::models::IpcError) -> crate::models::IpcError {
    // Downstream storage errors can include paths and SQL internals.
    if !base.code.starts_with("mcp_")
        && !matches!(
            base.code.as_str(),
            "invalid_args"
                | "invalid_batch"
                | "invalid_id"
                | "invalid_tag"
                | "invalid_folder_path"
                | "invalid_arguments"
                | "file_conflict"
                | "file_rollback_failed"
                | "folder_rollback_failed"
                | "rate_limited"
                | "asset_missing"
                | "root_offline"
                | "asset_not_found"
                | "ai_queue_busy"
                | "folder_busy"
                | "scan_busy"
                | "guard_paused"
        )
    {
        base.message = "素材查询或整理未完成。".into();
    }
    base
}
