// 职责：使用本机假端点验证提供者协议、连接探测及响应限制。
// 输入：合成密钥和媒体字节，模拟成功、流式或跳转响应。
// 输出：对路径、认证、内联数据和禁止跳转行为的断言。
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::{
    ai::config,
    models::{NetworkProxyConfig, ProxyMode},
};

fn direct() -> NetworkProxyConfig {
    NetworkProxyConfig {
        mode: ProxyMode::Direct,
        ..Default::default()
    }
}

async fn loopback(response: String) -> (String, tokio::task::JoinHandle<(String, Value)>) {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = server.local_addr().unwrap();
    let request = tokio::spawn(async move {
        let (mut socket, _) = server.accept().await.unwrap();
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            assert!(header.len() < 8192, "bounded test header");
            header.push(socket.read_u8().await.unwrap());
        }
        let header = String::from_utf8(header).unwrap();
        let length = header
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap();
        assert!(length < 4096);
        let mut body = vec![0; length];
        socket.read_exact(&mut body).await.unwrap();
        socket.write_all(response.as_bytes()).await.unwrap();
        (header, serde_json::from_slice(&body).unwrap())
    });
    (format!("http://{address}"), request)
}

fn ok(body: Value) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.to_string().len(),
        body
    )
}

fn gemini_on_loopback(origin: &str) -> Endpoint {
    let mut endpoint = config::validate(
        AiProviderKind::Gemini,
        "https://example.invalid",
        "gemini-test",
    )
    .unwrap();
    // Only this module's test uses synthetic HTTP Gemini. Production validation is unchanged.
    endpoint.url = url::Url::parse(&format!("{}{}", origin, endpoint.url.path())).unwrap();
    endpoint
}

#[tokio::test]
async fn gemini_native_inline_data_and_text_only_probe() {
    let report = json!({"asset_category":"城市","summary":"这是城市夜景。", "moods":["安静"],
        "keywords":["城市"],"media_traits":"灯光柔和"});
    let (origin, received) = loopback(ok(json!({"candidates":[{"content":{"parts":[
        {"thought":true,"text":"ignored"}, {"text":report.to_string()}
    ]}}]})))
    .await;
    let endpoint = gemini_on_loopback(&origin);
    let payload = Payload {
        media_type: MediaType::Video,
        video_duration_ms: Some(12_345),
        parts: vec![
            Part {
                mime: "image/webp",
                bytes: vec![1, 2, 3],
            },
            Part {
                mime: "audio/mpeg",
                bytes: vec![4, 5, 6],
            },
        ],
    };
    let suggestion = suggest(&endpoint, &direct, Some("dummy-key"), payload, || Ok(()))
        .await
        .unwrap();
    assert_eq!(suggestion.summary, "这是城市夜景。");
    let (header, body) = received.await.unwrap();
    assert!(header.starts_with("POST /v1beta/models/gemini-test:generateContent HTTP/1.1\r\n"));
    assert!(header
        .to_ascii_lowercase()
        .contains("x-goog-api-key: dummy-key"));
    assert_eq!(
        body["contents"][0]["parts"][1]["inlineData"],
        json!({"mimeType":"image/webp","data":"AQID"})
    );
    assert_eq!(
        body["contents"][0]["parts"][2]["inlineData"],
        json!({"mimeType":"audio/mpeg","data":"BAUG"})
    );

    let (origin, received) = loopback(ok(
        json!({"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}),
    ))
    .await;
    probe(&gemini_on_loopback(&origin), &direct, Some("dummy-key"))
        .await
        .unwrap();
    let (_, body) = received.await.unwrap();
    let parts = body["contents"][0]["parts"].as_array().unwrap();
    assert_eq!(parts, &[json!({"text":"Reply OK."})]);
}

#[tokio::test]
async fn qwen_uses_bounded_text_stream_and_audio_data_url() {
    let sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"ignored\"}}]}\r\n\r\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"O\"}}]}\r\n\r\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"K\"}}]}\r\n\r\n",
        "data: [DONE]\r\n\r\n"
    );
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
        sse.len()
    );
    let (origin, received) = loopback(response).await;
    let mut endpoint = config::validate_connection(
        AiProviderKind::OpenAi,
        "https://dashscope.aliyuncs.com/compatible-mode/v1",
        "qwen3.8-omni-flash",
        Some(AiProviderPreset::QwenOmni),
        true,
    )
    .unwrap();
    endpoint.url = url::Url::parse(&format!("{}{}", origin, endpoint.url.path())).unwrap();
    probe(&endpoint, &direct, Some("dummy-key")).await.unwrap();
    let (header, request) = received.await.unwrap();
    assert!(header.starts_with("POST /compatible-mode/v1/chat/completions HTTP/1.1\r\n"));
    assert!(header
        .to_ascii_lowercase()
        .contains("authorization: bearer dummy-key"));
    assert_eq!(request["stream"], true);
    assert_eq!(request["modalities"], json!(["text"]));
    assert_eq!(request["enable_thinking"], false);
    assert_eq!(
        request["messages"],
        json!([{"role":"user", "content":"Reply OK."}])
    );
    assert!(qwen_stream(sse.trim_end_matches("data: [DONE]\r\n\r\n").as_bytes()).is_err());
    assert_eq!(&*qwen_stream(sse.as_bytes()).unwrap(), "OK");
    assert_eq!(
        chat_part(
            &endpoint,
            Part {
                mime: "audio/mpeg",
                bytes: vec![1, 2, 3]
            }
        ),
        json!({"type":"input_audio","input_audio":{"data":"data:audio/mpeg;base64,AQID","format":"mp3"}})
    );
}

#[test]
fn deepseek_image_only_media_and_thinking_disable() {
    let endpoint = config::validate_connection(
        AiProviderKind::OpenAi,
        "https://api.deepseek.com/v1",
        "deepseek-flash",
        Some(AiProviderPreset::Deepseek),
        true,
    )
    .unwrap();
    let request = body(
        &endpoint,
        Some(Payload {
            media_type: MediaType::Image,
            video_duration_ms: None,
            parts: vec![
                Part {
                    mime: "audio/mpeg",
                    bytes: vec![1, 2, 3],
                },
                Part {
                    mime: "image/webp",
                    bytes: vec![4, 5, 6],
                },
            ],
        }),
    );
    let content = request["messages"][1]["content"].as_array().unwrap();
    assert_eq!(content.len(), 2);
    assert_eq!(content[1]["type"], "image_url");
    assert_eq!(request["thinking"], json!({"type":"disabled"}));
    assert!(request.get("enable_thinking").is_none());
    assert!(request.get("stream").is_none());
}

#[tokio::test]
async fn deepseek_never_dispatches_text_only_audio_analysis() {
    let endpoint = config::validate_connection(
        AiProviderKind::OpenAi,
        "https://api.deepseek.com/v1",
        "deepseek-flash",
        Some(AiProviderPreset::Deepseek),
        true,
    )
    .unwrap();
    let payload = Payload {
        media_type: MediaType::Audio,
        video_duration_ms: None,
        parts: vec![Part {
            mime: "audio/mpeg",
            bytes: vec![1, 2, 3],
        }],
    };
    let error = suggest(
        &endpoint,
        &|| panic!("unsupported audio must not build a client"),
        Some("dummy-key"),
        payload,
        || panic!("unsupported audio must not dispatch"),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, "ai_payload_unsupported");
}

#[tokio::test]
async fn no_follow_redirect_or_expose_raw_body() {
    let redirected = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = redirected.local_addr().unwrap();
    let (origin, received) = loopback(format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{addr}/capture\r\nContent-Length: 0\r\n\r\n")).await;
    let endpoint = config::validate(AiProviderKind::Local, &origin, "probe").unwrap();
    let should_not_read = || panic!("local requests must not read global proxy settings");
    let error = probe(&endpoint, &should_not_read, Some("dummy-key"))
        .await
        .unwrap_err();
    assert_eq!(error.code, "ai_http_failed");
    received.await.unwrap();
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), redirected.accept())
            .await
            .is_err()
    );
}
