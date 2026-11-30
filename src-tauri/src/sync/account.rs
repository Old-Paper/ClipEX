// 职责：串行协调 PKCE 授权、DPAPI 落盘与断开账户。
// 输入：当前 BYOC 客户端配置、代理模式和取消信号。
// 输出：脱敏账户状态和稳定错误；不向调用方返回令牌。
use crate::{cancel::CancelToken, models::IpcError};
use zeroize::Zeroizing;

use super::{
    config::vault_error,
    engine::{Slot, SyncEngine},
    oauth::{self, OAuthError},
    proxy::{self, ProxyError},
};

pub(super) fn proxy_error(error: ProxyError) -> IpcError {
    let (code, message) = match error {
        ProxyError::AutomaticProxy => (
            "proxy_unsupported",
            "当前系统只配置了自动代理，请在「设置 → 网络代理」选择手动代理或直连。",
        ),
        ProxyError::SystemSettings => (
            "proxy_system_invalid",
            "无法读取或使用 Windows 系统代理，请检查系统代理设置。",
        ),
        ProxyError::InvalidUrl => ("invalid_proxy", "无法使用当前同步代理，请检查代理地址。"),
    };
    IpcError::new(code, message)
}

pub(super) fn oauth_error(error: OAuthError) -> IpcError {
    let (code, message) = match error {
        OAuthError::Cancelled => ("oauth_cancelled", "Google 授权已取消。"),
        OAuthError::TimedOut => ("oauth_timeout", "等待 Google 响应超时，请重试。"),
        OAuthError::ClientConfig => (
            "oauth_client_required",
            "请先配置 Google Desktop OAuth 客户端 ID 和密钥。",
        ),
        OAuthError::Denied => ("oauth_denied", "用户未在浏览器授予同步权限。"),
        OAuthError::Browser => ("oauth_browser_failed", "无法打开系统浏览器。"),
        OAuthError::ReauthorizationRequired => {
            ("oauth_reauthorize", "Google 授权已失效，请重新连接账户。")
        }
        OAuthError::NetworkTimeout => (
            "oauth_network_timeout",
            "连接 Google 授权服务超时，请检查网络和同步代理。",
        ),
        OAuthError::Network => (
            "oauth_network",
            "无法连接 Google 授权服务，请检查网络和同步代理。",
        ),
        OAuthError::ClientRejected => (
            "oauth_client_rejected",
            "Google 拒绝了此桌面 OAuth 客户端，请核对配置后重新连接。",
        ),
        OAuthError::RequestRejected => (
            "oauth_request_rejected",
            "Google 拒绝了授权请求，请核对授权配置。",
        ),
        OAuthError::ProxyAuth => ("oauth_proxy_auth", "同步代理要求认证，请检查代理配置。"),
        OAuthError::Response => (
            "oauth_response_invalid",
            "Google 授权服务返回无法识别的响应，请检查网络后重试。",
        ),
        OAuthError::Proxy(error) => return proxy_error(error),
        _ => (
            "oauth_failed",
            "无法完成 Google 授权，请检查网络与客户端配置。",
        ),
    };
    IpcError::new(code, message)
}

impl SyncEngine {
    pub async fn connect_google(&self) -> Result<(), IpcError> {
        let cancel = CancelToken::new();
        let lease = self.reserve(Slot::Authorize, cancel.clone())?;
        lease.finish(self.connect(&cancel).await)
    }

    async fn connect(&self, cancel: &CancelToken) -> Result<(), IpcError> {
        let (config, route) = {
            let settings = self.settings.read().unwrap();
            (settings.sync.clone(), proxy::effective(&settings))
        };
        let missing = || oauth_error(OAuthError::ClientConfig);
        let id = config.oauth_client_id.as_deref().ok_or_else(missing)?;
        let mut data = self
            .vault
            .load()
            .map_err(vault_error)?
            .ok_or_else(missing)?;
        let secret = Zeroizing::new(data.client_secret.clone().ok_or_else(missing)?);
        let proxy = proxy::resolve(&route).map_err(proxy_error)?;
        let tokens = oauth::connect(id, &secret, &proxy, cancel)
            .await
            .map_err(oauth_error)?;
        let _account = self.account_lock.lock().unwrap();
        if cancel.is_cancelled() {
            return Err(oauth_error(OAuthError::Cancelled));
        }
        if data
            .tokens
            .as_ref()
            .is_none_or(|old| old.subject != tokens.subject)
        {
            data.root_folder_id = None;
            data.root_name = None;
        }
        let email = tokens.email.clone();
        data.tokens = Some(tokens);
        self.vault.save(&data).map_err(vault_error)?;
        self.set_account(Some(email));
        Ok(())
    }

    pub fn disconnect_google(&self) -> Result<(), IpcError> {
        let lease = self.reserve(Slot::Configure, CancelToken::new())?;
        lease.finish(self.disconnect())
    }

    fn disconnect(&self) -> Result<(), IpcError> {
        let _account = self.account_lock.lock().unwrap();
        self.vault.clear().map_err(vault_error)?;
        self.set_account(None);
        // Active configuration is scoped to a run; clean abandoned Windows sessions too.
        super::rclone::clear_sessions(&self.private).map_err(super::transfer::provider_error)
    }
}
