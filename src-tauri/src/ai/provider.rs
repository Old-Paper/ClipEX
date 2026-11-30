// 职责：适配 Gemini 原生和 OpenAI 兼容 API，构造识别或无媒体连接测试。
// 输入：已校验端点、当前代理设置读取器、可选 API 密钥及受限媒体。
// 输出：固定诊断或可持久化的结构化中文建议，不返回服务原文。
use base64::prelude::{Engine as _, BASE64_STANDARD};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION};
use reqwest::Client;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::models::{AiProviderKind, AiProviderPreset, AiSuggestion, MediaType};

use super::config::Endpoint;
use super::payload::{Part, Payload};
use super::{category_guard, prompt, secret, transport, ProxyConfigReader};
use transport::Failure;

const PROBE: &str = "Reply OK.";

pub(super) async fn probe(
    endpoint: &Endpoint,
    network_proxy_config: &ProxyConfigReader,
    key: Option<&str>,
) -> Result<(), Failure> {
    let client = transport::client(endpoint.kind(), network_proxy_config)?;
    let text = send(&client, endpoint, key, body(endpoint, None)).await?;
    if text.trim().is_empty() {
        return Err(prompt::invalid());
    }
    Ok(())
}

pub(super) async fn suggest(
    endpoint: &Endpoint,
    network_proxy_config: &ProxyConfigReader,
    key: Option<&str>,
    payload: Payload,
    dispatch: impl FnOnce() -> Result<(), Failure>,
) -> Result<AiSuggestion, Failure> {
    let kind = payload.media_type;
    if kind == MediaType::Audio && endpoint.preset == Some(AiProviderPreset::Deepseek) {
        return Err(Failure::new(
            "ai_payload_unsupported",
            "当前 AI 服务不支持音频采样。",
        ));
    }
    let client = transport::client(endpoint.kind(), network_proxy_config)?;
    let text = send_with_dispatch(
        &client,
        endpoint,
        key,
        body(endpoint, Some(payload)),
        dispatch,
    )
    .await?;
    let mut result = prompt::sanitize(&text, key)?;
    category_guard::guard(kind, &mut result);
    Ok(result)
}

pub(super) async fn send(
    client: &Client,
    endpoint: &Endpoint,
    key: Option<&str>,
    body: Value,
) -> Result<Zeroizing<String>, Failure> {
    send_with_dispatch(client, endpoint, key, body, || Ok(())).await
}

async fn send_with_dispatch(
    client: &Client,
    endpoint: &Endpoint,
    key: Option<&str>,
    body: Value,
    dispatch: impl FnOnce() -> Result<(), Failure>,
) -> Result<Zeroizing<String>, Failure> {
    let headers = headers(endpoint.kind(), key)?;
    let bytes =
        Zeroizing::new(transport::post(client, &endpoint.url, headers, body, dispatch).await?);
    if endpoint.preset == Some(AiProviderPreset::QwenOmni) {
        return qwen_stream(&bytes);
    }
    let json: Value = serde_json::from_slice(&bytes).map_err(|_| prompt::invalid())?;
    let text = match endpoint.kind() {
        AiProviderKind::Gemini => {
            let parts = json
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
                .ok_or_else(prompt::invalid)?;
            parts
                .iter()
                .filter(|p| p.get("thought").and_then(Value::as_bool) != Some(true))
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<String>()
        }
        AiProviderKind::OpenAi | AiProviderKind::Local => json
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(prompt::invalid)?
            .to_owned(),
    };
    Ok(Zeroizing::new(text))
}

fn qwen_stream(bytes: &[u8]) -> Result<Zeroizing<String>, Failure> {
    let body = std::str::from_utf8(bytes).map_err(|_| prompt::invalid())?;
    let mut text = Zeroizing::new(String::new());
    for line in body.lines().filter_map(|line| line.strip_prefix("data:")) {
        let data = line.trim();
        if data == "[DONE]" {
            return if text.trim().is_empty() {
                Err(prompt::invalid())
            } else {
                Ok(text)
            };
        }
        let value: Value = serde_json::from_str(data).map_err(|_| prompt::invalid())?;
        if value.get("error").is_some() {
            return Err(prompt::invalid());
        }
        if let Some(delta) = value
            .pointer("/choices/0/delta/content")
            .and_then(Value::as_str)
        {
            text.push_str(delta);
        }
    }
    Err(prompt::invalid())
}

fn headers(kind: AiProviderKind, key: Option<&str>) -> Result<HeaderMap, Failure> {
    let mut headers = HeaderMap::new();
    if let Some(key) = key {
        secret::validate_key(key)?;
        let (header, value) = if kind == AiProviderKind::Gemini {
            (
                HeaderName::from_static("x-goog-api-key"),
                Zeroizing::new(key.to_owned()),
            )
        } else {
            (AUTHORIZATION, Zeroizing::new(format!("Bearer {key}")))
        };
        let mut value = HeaderValue::from_str(&value)
            .map_err(|_| Failure::new("ai_key_invalid", "AI 密钥格式无效。"))?;
        value.set_sensitive(true);
        headers.insert(header, value);
    } else if kind != AiProviderKind::Local {
        return Err(Failure::new(
            "ai_key_missing",
            "请先保存此 AI 服务的 API 密钥。",
        ));
    }
    Ok(headers)
}

fn body(endpoint: &Endpoint, payload: Option<Payload>) -> Value {
    let mut result = match (endpoint.kind(), payload) {
        (AiProviderKind::Gemini, None) => json!({
            "contents": [{"role":"user", "parts":[{"text":PROBE}]}],
            "generationConfig": {"maxOutputTokens":512}
        }),
        (AiProviderKind::Gemini, Some(payload)) => {
            let mut parts =
                vec![json!({"text": media_prompt(payload.media_type, payload.video_duration_ms)})];
            parts.extend(payload.parts.into_iter().map(|part| {
                json!({"inlineData": {
                    "mimeType":part.mime, "data":BASE64_STANDARD.encode(part.bytes)
                }})
            }));
            json!({
                "systemInstruction":{"parts":[{"text":prompt::instructions(payload.media_type)}]},
                "contents":[{"role":"user", "parts":parts}],
                "generationConfig":{"responseMimeType":"application/json", "maxOutputTokens":4096}
            })
        }
        (_, None) => json!({
            "model":endpoint.model, "messages":[{"role":"user","content":PROBE}],
            "max_tokens":16
        }),
        (_, Some(payload)) => {
            let mut content = vec![
                json!({"type":"text","text":media_prompt(payload.media_type, payload.video_duration_ms)}),
            ];
            content.extend(
                payload
                    .parts
                    .into_iter()
                    .filter(|part| {
                        endpoint.preset != Some(AiProviderPreset::Deepseek)
                            || !part.mime.starts_with("audio/")
                    })
                    .map(|part| chat_part(endpoint, part)),
            );
            let mut result = json!({
                "model":endpoint.model,
                "messages":[{"role":"system","content":prompt::instructions(payload.media_type)},
                    {"role":"user","content":content}],
            });
            set_json_format(endpoint, &mut result);
            result
        }
    };
    set_chat_options(endpoint, &mut result);
    result
}

pub(super) fn set_json_format(endpoint: &Endpoint, body: &mut Value) {
    // Qwen Omni answers with streamed text; a strict JSON prompt is used instead.
    if endpoint.kind() == AiProviderKind::OpenAi
        && endpoint.preset != Some(AiProviderPreset::QwenOmni)
    {
        body["response_format"] = json!({"type":"json_object"});
    }
}

pub(super) fn set_chat_options(endpoint: &Endpoint, body: &mut Value) {
    if endpoint.preset == Some(AiProviderPreset::QwenOmni) {
        body["stream"] = json!(true);
        body["modalities"] = json!(["text"]);
    }
    if endpoint.disable_thinking {
        match endpoint.preset {
            Some(AiProviderPreset::QwenOmni | AiProviderPreset::CustomOrLocal) => {
                body["enable_thinking"] = json!(false);
            }
            Some(AiProviderPreset::Deepseek) => {
                body["thinking"] = json!({"type":"disabled"});
            }
            _ => {}
        }
    }
}

fn media_prompt(kind: MediaType, video_duration_ms: Option<u64>) -> String {
    if let Some(ms) = video_duration_ms {
        format!(
            "请识别视频采样拼图。视频实际时长 {}.{:03} 秒；从左到右依次采样于 15%、50%、85%。",
            ms / 1000,
            ms % 1000
        )
    } else if kind == MediaType::Audio {
        "请仅根据以下音频采样识别可听内容。".to_owned()
    } else {
        "请识别以下媒体采样。".to_owned()
    }
}

fn chat_part(endpoint: &Endpoint, part: Part) -> Value {
    let encoded = BASE64_STANDARD.encode(part.bytes);
    if part.mime == "audio/mpeg" {
        let data = if endpoint.preset == Some(AiProviderPreset::QwenOmni) {
            format!("data:audio/mpeg;base64,{encoded}")
        } else {
            encoded
        };
        json!({"type":"input_audio", "input_audio":{"data":data,"format":"mp3"}})
    } else {
        json!({"type":"image_url", "image_url":{"url":format!("data:{};base64,{encoded}",part.mime)}})
    }
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
