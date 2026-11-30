// 职责：执行 Google Desktop OAuth PKCE 连接、续期与撤权，不持久化凭据。
// 输入：客户端配置、明确的代理路由和可取消操作令牌。
// 输出：已验证的 TokenRecord 或不含秘密及服务响应的固定错误。
use std::future::Future;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::{rngs::OsRng, TryRngCore};
use sha2::{Digest, Sha256};
use thiserror::Error;
use url::Url;
use zeroize::Zeroizing;

use super::proxy::{ProxyError, ResolvedProxy};
use super::vault::{client_value_valid, TokenRecord};
use crate::cancel::CancelToken;

#[path = "oauth_http.rs"]
mod http;
#[path = "oauth_loopback.rs"]
mod loopback;
#[cfg(test)]
#[path = "oauth_tests.rs"]
mod tests;

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const SCOPES: &str = "https://www.googleapis.com/auth/drive.file openid email profile";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(180);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(30);
const REFRESH_SKEW_SECS: i64 = 60;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OAuthError {
    #[error("invalid Google Desktop OAuth client configuration")]
    ClientConfig,
    #[error("authorization cancelled")]
    Cancelled,
    #[error("authorization timed out")]
    TimedOut,
    #[error("could not launch the default browser")]
    Browser,
    #[error("could not prepare the loopback authorization listener")]
    Listener,
    #[error("authorization was denied in the browser")]
    Denied,
    #[error("could not generate OAuth randomness")]
    Random,
    #[error("Google OAuth connection failed")]
    Network,
    #[error("Google OAuth request timed out")]
    NetworkTimeout,
    #[error("Google rejected the OAuth client")]
    ClientRejected,
    #[error("Google rejected the OAuth request")]
    RequestRejected,
    #[error("OAuth proxy requires authentication")]
    ProxyAuth,
    #[error("Google OAuth response was invalid")]
    Response,
    #[error("Google authorization is invalid or revoked; reconnect to continue")]
    ReauthorizationRequired,
    #[error("proxy configuration: {0}")]
    Proxy(#[from] ProxyError),
}

struct Endpoints<'a> {
    token: &'a str,
    userinfo: &'a str,
    revoke: &'a str,
}

const GOOGLE: Endpoints<'static> = Endpoints {
    token: TOKEN_URL,
    userinfo: USERINFO_URL,
    revoke: REVOKE_URL,
};

pub fn validate_client_id(value: &str) -> bool {
    client_value_valid(value)
}

pub fn validate_client_secret(value: &str) -> bool {
    client_value_valid(value)
}

pub async fn connect(
    client_id: &str,
    client_secret: &str,
    proxy: &ResolvedProxy,
    cancel: &CancelToken,
) -> Result<TokenRecord, OAuthError> {
    run_connect(
        client_id,
        client_secret,
        proxy,
        cancel,
        CONNECT_TIMEOUT,
        &GOOGLE,
        |url| async move {
            tokio::task::spawn_blocking(move || open_google_browser(&url))
                .await
                .map_err(|_| OAuthError::Browser)?
        },
    )
    .await
}

async fn run_connect<F, Fut>(
    client_id: &str,
    client_secret: &str,
    proxy: &ResolvedProxy,
    cancel: &CancelToken,
    timeout: Duration,
    endpoints: &Endpoints<'_>,
    launch: F,
) -> Result<TokenRecord, OAuthError>
where
    F: FnOnce(Url) -> Fut,
    Fut: Future<Output = Result<(), OAuthError>>,
{
    if !validate_client_id(client_id) || !validate_client_secret(client_secret) {
        return Err(OAuthError::ClientConfig);
    }
    cancellable(cancel, timeout, async {
        let client = http::client(proxy)?;
        let listener = loopback::Listener::bind().await?;
        let state = random_nonce()?;
        let verifier = random_nonce()?;
        let redirect = listener.redirect_uri();
        let url = authorization_url(client_id, &redirect, &state, &verifier)?;
        launch(url).await?;
        // Drop the one-shot listener before any remote exchange; no callback can be reused.
        let code = listener.receive_code(&state).await?;
        let body = [
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("code", code.as_str()),
            ("redirect_uri", &redirect),
            ("code_verifier", verifier.as_str()),
        ];
        let reply = http::token(&client, endpoints.token, &body).await?;
        let identity = http::userinfo(&client, endpoints.userinfo, &reply.access_token).await?;
        let expires_at = reply.expires_at()?;
        let record = TokenRecord {
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            access_token: reply.access_token,
            refresh_token: reply.refresh_token.ok_or(OAuthError::Response)?,
            expires_at,
            token_type: reply.token_type,
            subject: identity.sub,
            email: identity.email,
            name: identity.name,
        };
        record
            .is_valid()
            .then_some(record)
            .ok_or(OAuthError::Response)
    })
    .await
}

pub async fn refresh_access_token_if_needed(
    record: &mut TokenRecord,
    proxy: &ResolvedProxy,
    cancel: &CancelToken,
) -> Result<(), OAuthError> {
    refresh_at(record, proxy, cancel, &GOOGLE, unix_now()?).await
}

async fn refresh_at(
    record: &mut TokenRecord,
    proxy: &ResolvedProxy,
    cancel: &CancelToken,
    endpoints: &Endpoints<'_>,
    now: i64,
) -> Result<(), OAuthError> {
    if !record.is_valid() {
        return Err(OAuthError::ReauthorizationRequired);
    }
    cancellable(cancel, NETWORK_TIMEOUT, async {
        if record.expires_at > now.saturating_add(REFRESH_SKEW_SECS) {
            return Ok(());
        }
        let client = http::client(proxy)?;
        let body = [
            ("grant_type", "refresh_token"),
            ("client_id", record.client_id.as_str()),
            ("client_secret", record.client_secret.as_str()),
            ("refresh_token", record.refresh_token.as_str()),
        ];
        let reply = http::token(&client, endpoints.token, &body).await?;
        let expires_at = reply.expires_at()?;
        if cancel.is_cancelled() {
            return Err(OAuthError::Cancelled);
        }
        record.access_token = reply.access_token;
        record.expires_at = expires_at;
        record.token_type = reply.token_type;
        if let Some(refresh_token) = reply.refresh_token {
            record.refresh_token = refresh_token;
        }
        Ok(())
    })
    .await
}

pub async fn revoke(
    record: &TokenRecord,
    proxy: &ResolvedProxy,
    cancel: &CancelToken,
) -> Result<(), OAuthError> {
    cancellable(cancel, NETWORK_TIMEOUT, async {
        let client = http::client(proxy)?;
        http::revoke(&client, GOOGLE.revoke, &record.refresh_token).await
    })
    .await
}

async fn cancellable<T>(
    cancel: &CancelToken,
    timeout: Duration,
    operation: impl Future<Output = Result<T, OAuthError>>,
) -> Result<T, OAuthError> {
    async fn cancelled(cancel: &CancelToken) {
        while !cancel.is_cancelled() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
    tokio::select! {
        biased;
        _ = cancelled(cancel) => Err(OAuthError::Cancelled),
        _ = tokio::time::sleep(timeout) => Err(OAuthError::TimedOut),
        result = operation => result,
    }
}

fn authorization_url(
    client_id: &str,
    redirect: &str,
    state: &str,
    verifier: &str,
) -> Result<Url, OAuthError> {
    let mut url = Url::parse(AUTH_URL).map_err(|_| OAuthError::Browser)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    url.query_pairs_mut().extend_pairs([
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("access_type", "offline"),
        ("prompt", "consent select_account"),
        ("state", state),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
    ]);
    Ok(url)
}

fn random_nonce() -> Result<Zeroizing<String>, OAuthError> {
    let mut bytes = Zeroizing::new([0_u8; 32]);
    OsRng
        .try_fill_bytes(&mut *bytes)
        .map_err(|_| OAuthError::Random)?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(&*bytes)))
}

fn unix_now() -> Result<i64, OAuthError> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| OAuthError::Response)?
        .as_secs();
    i64::try_from(secs).map_err(|_| OAuthError::Response)
}

#[path = "oauth_browser.rs"]
mod browser;
use browser::open_google_browser;
