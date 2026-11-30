// 职责：校验 AI 提供者配置并构造无凭据的固定 API 路径。
// 输入：提供者类型、用户显式录入的基址与模型 ID。
// 输出：已校验的请求端点，或不包含输入内容的固定错误。
use url::Url;

use crate::models::{AiProviderKind, AiProviderPreset};

use super::transport::Failure;

pub(crate) struct Endpoint {
    kind: AiProviderKind,
    pub(super) preset: Option<AiProviderPreset>,
    pub(super) disable_thinking: bool,
    pub(super) url: Url,
    pub(super) model: String,
}

impl Endpoint {
    pub(crate) fn kind(&self) -> AiProviderKind {
        self.kind
    }
}

#[cfg(test)]
pub(super) fn validate(
    kind: AiProviderKind,
    base_url: &str,
    model_id: &str,
) -> Result<Endpoint, Failure> {
    validate_connection(kind, base_url, model_id, None, false)
}

pub(super) fn validate_connection(
    kind: AiProviderKind,
    base_url: &str,
    model_id: &str,
    preset: Option<AiProviderPreset>,
    disable_thinking: bool,
) -> Result<Endpoint, Failure> {
    if preset == Some(AiProviderPreset::CustomOrLocal) && kind == AiProviderKind::Gemini {
        return Err(Failure::new(
            "ai_provider_invalid",
            "自定义连接需选择 OpenAI 兼容 HTTPS 或本地回环。",
        ));
    }
    let url_error = Failure::new(
        "ai_endpoint_invalid",
        "AI 端点无效；云端需使用 HTTPS，本地 HTTP 仅允许回环地址。",
    );
    if base_url.len() > 2048
        || base_url.contains(['\\', '@'])
        || base_url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        || !(base_url.starts_with("https://") || base_url.starts_with("http://"))
    {
        return Err(url_error);
    }
    let authority = base_url.split_once("://").ok_or(url_error)?.1;
    let host_text = authority.split('/').next().ok_or(url_error)?;
    if host_text.is_empty() {
        return Err(url_error);
    }
    let mut url = Url::parse(base_url).map_err(|_| url_error)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err(url_error);
    }
    if kind == AiProviderKind::Local {
        // Validate the raw authority too: URL parsing normalizes aliases such as 127.1.
        let (host, port) = match host_text.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_text, None),
        };
        if !matches!(host, "127.0.0.1" | "localhost")
            || url.host_str() != Some(host)
            || ((url.scheme() == "http" || preset == Some(AiProviderPreset::CustomOrLocal))
                && port.is_none())
            || port.is_some_and(|port| {
                !port.bytes().all(|c| c.is_ascii_digit())
                    || port.parse::<u16>().map_or(true, |port| port == 0)
            })
        {
            return Err(url_error);
        }
    } else if url.scheme() != "https" {
        return Err(url_error);
    }
    if model_id.is_empty()
        || model_id.len() > 128
        || !model_id.as_bytes()[0].is_ascii_alphanumeric()
        || model_id
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
        || !model_id.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'-' | b'_' | b'.')
                || (kind != AiProviderKind::Gemini && matches!(b, b'/' | b':'))
        })
    {
        return Err(Failure::new("ai_model_invalid", "AI 模型 ID 无效。"));
    }

    let prefix = url.path().trim_end_matches('/');
    let path = match kind {
        AiProviderKind::Gemini => {
            let prefix = if prefix.is_empty() { "/v1beta" } else { prefix };
            format!("{prefix}/models/{model_id}:generateContent")
        }
        AiProviderKind::OpenAi | AiProviderKind::Local => {
            let prefix = if prefix.is_empty() { "/v1" } else { prefix };
            format!("{prefix}/chat/completions")
        }
    };
    url.set_path(&path);
    Ok(Endpoint {
        kind,
        preset,
        disable_thinking,
        url,
        model: model_id.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_local_loopback_may_use_http() {
        let local = AiProviderKind::Local;
        for url in [
            "http://127.0.0.1:8080",
            "http://localhost:8080",
            "http://localhost:80/v1",
        ] {
            assert!(validate(local, url, "llama:13b").is_ok());
            assert!(validate(AiProviderKind::OpenAi, url, "gpt").is_err());
        }
        for url in [
            "http://example.com",
            "http://127.1",
            "http://2130706433",
            "http://0177.0.0.1",
            "http://localhost.example.com",
            "http://0.0.0.0",
            "https://user:pass@example.com",
            "https://example.com/?key=secret",
            "https://example.com/#secret",
            "https:///example.com",
        ] {
            assert!(validate(local, url.trim(), "llama").is_err(), "{url}");
        }
    }

    #[test]
    fn forms_fixed_operations_and_rejects_model_path_injection() {
        let gemini = validate(
            AiProviderKind::Gemini,
            "https://example.com/",
            "gemini-test",
        )
        .unwrap();
        assert_eq!(
            gemini.url.path(),
            "/v1beta/models/gemini-test:generateContent"
        );
        let open_ai = validate(
            AiProviderKind::OpenAi,
            "https://example.com/api/v1/",
            "openai/gpt",
        )
        .unwrap();
        assert_eq!(open_ai.url.path(), "/api/v1/chat/completions");
        assert!(validate(AiProviderKind::Gemini, "https://example.com", "../model").is_err());
    }
}
