// 职责：将 Drive HTTP 状态及白名单错误类别转换为脱敏诊断。
// 输入：固定操作阶段、HTTP 状态、有限响应或不含上下文的传输类别。
// 输出：不携带 URL、代理地址、响应文本或凭据的 IPC 错误。
use reqwest::StatusCode;
use serde::Deserialize;

use crate::models::IpcError;

use super::super::{account::proxy_error, proxy::ProxyError};

#[derive(Clone, Copy)]
pub(in crate::sync) enum DriveStep {
    List,
    Create,
    Inspect,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::sync) enum DriveError {
    Cancelled,
    Proxy(ProxyError),
    ProxyAuth,
    Timeout,
    Network,
    Reauthorize,
    ApiDisabled,
    ScopeInsufficient,
    RateLimited,
    QuotaExceeded,
    PermissionDenied,
    RequestRejected,
    InvalidResponse,
    IncompleteSearch,
    Ambiguous,
    Unavailable,
    NotFound,
    RootTrashed,
}

impl DriveError {
    pub(in crate::sync) fn transport(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_builder() {
            Self::RequestRejected
        } else {
            Self::Network
        }
    }

    pub(in crate::sync) fn http(status: StatusCode, bytes: &[u8]) -> Self {
        match status {
            StatusCode::UNAUTHORIZED => Self::Reauthorize,
            StatusCode::NOT_FOUND => Self::NotFound,
            StatusCode::PROXY_AUTHENTICATION_REQUIRED => Self::ProxyAuth,
            StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT => Self::Timeout,
            StatusCode::TOO_MANY_REQUESTS => Self::RateLimited,
            StatusCode::FORBIDDEN => {
                let error = serde_json::from_slice::<GoogleEnvelope>(bytes)
                    .unwrap_or_default()
                    .error;
                for (category, modern, legacy) in [
                    (
                        Self::ApiDisabled,
                        &["SERVICE_DISABLED", "API_DISABLED", "ACCESS_NOT_CONFIGURED"][..],
                        &["accessNotConfigured", "serviceDisabled"][..],
                    ),
                    (
                        Self::ScopeInsufficient,
                        &["ACCESS_TOKEN_SCOPE_INSUFFICIENT"],
                        &["insufficientPermissions"],
                    ),
                    (
                        Self::RateLimited,
                        &["RATE_LIMIT_EXCEEDED"],
                        &["rateLimitExceeded", "userRateLimitExceeded"],
                    ),
                    (
                        Self::QuotaExceeded,
                        &["QUOTA_EXCEEDED"],
                        &["dailyLimitExceeded", "storageQuotaExceeded"],
                    ),
                ] {
                    if error.details.iter().any(|item| {
                        item.kind == "type.googleapis.com/google.rpc.ErrorInfo"
                            && modern.contains(&item.reason.as_str())
                    }) || error
                        .errors
                        .iter()
                        .any(|item| legacy.contains(&item.reason.as_str()))
                    {
                        return category;
                    }
                }
                Self::PermissionDenied
            }
            StatusCode::BAD_REQUEST => Self::RequestRejected,
            _ => Self::Unavailable,
        }
    }

    pub(in crate::sync) fn ipc(self, step: DriveStep) -> IpcError {
        let (code, message) = match self {
            Self::RootTrashed => return IpcError::new(
                "remote_root_trashed",
                "云端备份目录已被移入 Google Drive 回收站，已中止同步以防数据在 30 天后被永久清空。请先在 Google Drive 网页版「回收站」中右键还原该文件夹后再重试。",
            ),
            Self::NotFound if matches!(step, DriveStep::Inspect) => return IpcError::new(
                "remote_root_missing",
                "无法找到或访问云端备份目录或其上级目录。请确认授权；若目录已永久删除，请在同步设置中更改备份目录名称以重新选择或创建目录。",
            ),
            Self::Cancelled => return IpcError::new("sync_cancelled", "同步已取消。"),
            Self::Proxy(error) => return proxy_error(error),
            Self::ProxyAuth => ("drive_proxy_auth", "代理要求认证，请检查同步代理设置。"),
            Self::Timeout => (
                "drive_timeout",
                "Google Drive 响应超时，请检查网络和代理后重试。",
            ),
            Self::Network => (
                "drive_network",
                "无法连接 Google Drive，请检查网络和同步代理。",
            ),
            Self::Reauthorize => ("oauth_reauthorize", "Google 授权已失效，请重新连接账户。"),
            Self::ApiDisabled => (
                "drive_api_disabled",
                "请在当前 OAuth 客户端所属的 Google Cloud 项目启用 Google Drive API，然后重试。",
            ),
            Self::ScopeInsufficient => (
                "drive_scope_insufficient",
                "Google Drive 授权权限不足，请重新连接账户并允许备份权限。",
            ),
            Self::RateLimited => (
                "drive_rate_limited",
                "Google Drive 请求过于频繁，请稍后重试。",
            ),
            Self::QuotaExceeded => (
                "drive_quota_exceeded",
                "Google Drive 配额已用尽，请检查用量。",
            ),
            Self::PermissionDenied => (
                "drive_permission_denied",
                "Google Drive 拒绝访问，请检查账户权限及组织的 Drive 策略。",
            ),
            Self::RequestRejected => ("drive_request_rejected", "Google Drive 拒绝备份目录请求。"),
            Self::InvalidResponse => (
                "drive_response_invalid",
                "Google Drive 返回的目录数据无效。",
            ),
            Self::IncompleteSearch => (
                "drive_root_search_incomplete",
                "无法完整确认备份目录是否唯一，未创建目录；请稍后重试。",
            ),
            Self::Ambiguous => (
                "drive_root_ambiguous",
                "Google 云端有多个同名备份目录，请使用唯一目录名称。",
            ),
            Self::Unavailable | Self::NotFound => (
                "drive_root_unavailable",
                "Google Drive 当前无法访问，请稍后重试。",
            ),
        };
        let code = if matches!(step, DriveStep::Create)
            && matches!(
                code,
                "drive_request_rejected" | "drive_response_invalid" | "drive_root_unavailable"
            ) {
            "drive_root_create_failed"
        } else {
            code
        };
        let step = match step {
            DriveStep::List => "查找备份目录",
            DriveStep::Create => "创建备份目录",
            DriveStep::Inspect => "核查备份目录及其上级目录",
        };
        IpcError::new(code, format!("{step}失败：{message}"))
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GoogleEnvelope {
    error: GoogleError,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GoogleError {
    errors: Vec<GoogleReason>,
    details: Vec<GoogleReason>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GoogleReason {
    reason: String,
    #[serde(rename = "@type")]
    kind: String,
}
