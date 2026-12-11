// 职责：在回环发送原始 HTTP 并检查 JSON-RPC 响应。
// 输入：隔离端口、测试令牌及结构化请求。
// 输出：状态码、结构化工具值和安全拒绝。
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Duration,
};

pub struct Client {
    pub(super) port: u16,
    pub auth: String,
}

impl Client {
    pub fn post(
        &self,
        rpc: &Value,
        bearer: Option<&str>,
        origin: Option<&str>,
        host: Option<&str>,
    ) -> (u16, String) {
        let addr = (std::net::Ipv4Addr::LOCALHOST, self.port);
        let mut stream = TcpStream::connect(addr).unwrap();
        let deadline = Some(Duration::from_secs(5));
        stream.set_read_timeout(deadline).unwrap();
        stream.set_write_timeout(deadline).unwrap();
        let body = serde_json::to_vec(rpc).unwrap();
        let local_host = format!("127.0.0.1:{}", self.port);
        write!(stream, "POST /mcp HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
           Accept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
            host.unwrap_or(&local_host), body.len()).unwrap();
        if let Some(bearer) = bearer {
            write!(stream, "Authorization: {bearer}\r\n").unwrap();
        }
        if let Some(origin) = origin {
            write!(stream, "Origin: {origin}\r\n").unwrap();
        }
        stream.write_all(b"\r\n").unwrap();
        stream.write_all(&body).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").expect("HTTP headers");
        let status = head
            .split_ascii_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, body.to_owned())
    }

    pub fn rpc(&self, method: &str, params: Value) -> Value {
        let (status, body) = self.post(&request(method, params), Some(&self.auth), None, None);
        assert_eq!(status, 200, "{method}: {body}");
        let response: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], 1);
        response
    }

    pub fn ok(&self, name: &str, arguments: Value) -> Value {
        let response = self.call(name, arguments);
        tool_result(&response, false).clone()
    }

    pub fn refused(&self, name: &str, arguments: Value) {
        let response = self.call(name, arguments);
        assert_eq!(response["error"]["code"], -32602, "{name}: {response}");
        assert!(response.get("result").is_none(), "{name}: {response}");
    }

    fn call(&self, name: &str, arguments: Value) -> Value {
        self.rpc("tools/call", json!({"name": name, "arguments": arguments}))
    }
}

pub fn tool_result(response: &Value, is_error: bool) -> &Value {
    assert!(response.get("error").is_none(), "{response}");
    let result = &response["result"];
    assert_eq!(result["isError"], is_error, "{response}");
    let content = result["content"].as_array().expect("MCP content array");
    assert_eq!(content.len(), 1, "{response}");
    assert_eq!(content[0]["type"], "text");
    let text = content[0]["text"].as_str().expect("MCP text content");
    let decoded: Value = serde_json::from_str(text).expect("JSON tool content");
    let structured = &result["structuredContent"];
    assert!(structured.is_object(), "{response}");
    assert_eq!(&decoded, structured, "{response}");
    structured
}

pub fn request(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":1, "method":method, "params":params})
}
