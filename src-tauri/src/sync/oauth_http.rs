// 职责：向 OAuth token、用户资料与撤权端点发送有界 HTTP 请求。
// 输入：固定生产端点、已解析代理及主进程凭据；单测使用本地端点。
// 输出：经基本校验的静态类型与脱敏错误，不保留 HTTP 响应文本。
use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, Response, StatusCode};
use serde::{de::DeserializeOwned, Deserialize};
use url::form_urlencoded;
use zeroize::Zeroizing;

use super::super::vault::opaque_token_valid;
use super::{unix_now, OAuthError, ResolvedProxy, NETWORK_TIMEOUT};

const MAX_RESPONSE: usize = 64 * 1024;

pub(super) fn client(proxy: &ResolvedProxy) -> Result<Client, OAuthError> {
    let builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(NETWORK_TIMEOUT);
    proxy
        .apply_client(builder)?
        .build()
        .map_err(|_| OAuthError::Network)
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct TokenReply {
    pub(super) access_token: String,
    pub(super) refresh_token: Option<String>,
    pub(super) token_type: String,
    expires_in: i64,
}

impl TokenReply {
    pub(super) fn expires_at(&self) -> Result<i64, OAuthError> {
        unix_now()?
            .checked_add(self.expires_in)
            .ok_or(OAuthError::Response)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Identity {
    pub(super) sub: String,
    pub(super) email: String,
    pub(super) name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GoogleError {
    error: String,
}

pub(super) async fn token(
    client: &Client,
    url: &str,
    fields: &[(&str, &str)],
) -> Result<TokenReply, OAuthError> {
    let response = post_form(client, url, fields).await?;
    match response.status() {
        status if status.is_success() => {}
        StatusCode::PROXY_AUTHENTICATION_REQUIRED => return Err(OAuthError::ProxyAuth),
        StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => {
            return Err(OAuthError::NetworkTimeout)
        }
        StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => {
            let reply = json::<GoogleError>(response).await?;
            return Err(match reply.error.as_str() {
                "invalid_grant" => OAuthError::ReauthorizationRequired,
                "invalid_client" | "unauthorized_client" => OAuthError::ClientRejected,
                _ => OAuthError::RequestRejected,
            });
        }
        _ => return Err(OAuthError::RequestRejected),
    }
    let token: TokenReply = json(response).await?;
    if !opaque_token_valid(&token.access_token)
        || token
            .refresh_token
            .as_deref()
            .is_some_and(|value| !opaque_token_valid(value))
        || !token.token_type.eq_ignore_ascii_case("Bearer")
        || !(1..=7 * 86400).contains(&token.expires_in)
    {
        return Err(OAuthError::Response);
    }
    Ok(token)
}

pub(super) async fn userinfo(
    client: &Client,
    url: &str,
    access_token: &str,
) -> Result<Identity, OAuthError> {
    let response = client
        .get(url)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(transport_error)?;
    match response.status() {
        StatusCode::UNAUTHORIZED => Err(OAuthError::ReauthorizationRequired),
        status if status.is_success() => json(response).await,
        _ => Err(OAuthError::Network),
    }
}

pub(super) async fn revoke(
    client: &Client,
    url: &str,
    refresh_token: &str,
) -> Result<(), OAuthError> {
    if !opaque_token_valid(refresh_token) {
        return Err(OAuthError::ReauthorizationRequired);
    }
    let response = post_form(client, url, &[("token", refresh_token)]).await?;
    if response.status().is_success()
        || (response.status() == StatusCode::BAD_REQUEST
            && json::<GoogleError>(response)
                .await
                .is_ok_and(|reply| reply.error == "invalid_token"))
    {
        return Ok(());
    }
    Err(OAuthError::Network)
}

async fn post_form(
    client: &Client,
    url: &str,
    fields: &[(&str, &str)],
) -> Result<Response, OAuthError> {
    let body = {
        let mut serializer = form_urlencoded::Serializer::new(String::new());
        serializer.extend_pairs(fields.iter().copied());
        serializer.finish()
    };
    client
        .post(url)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(transport_error)
}

fn transport_error(error: reqwest::Error) -> OAuthError {
    if error.is_timeout() {
        OAuthError::NetworkTimeout
    } else {
        OAuthError::Network
    }
}

async fn json<T: DeserializeOwned>(mut response: Response) -> Result<T, OAuthError> {
    if response
        .content_length()
        .is_some_and(|len| len > MAX_RESPONSE as u64)
    {
        return Err(OAuthError::Response);
    }
    let mut body = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if body.len().saturating_add(chunk.len()) > MAX_RESPONSE {
            return Err(OAuthError::Response);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| OAuthError::Response)
}
