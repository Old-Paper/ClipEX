// 职责：核验授权目标并在系统默认浏览器打开。
// 输入：刚为 Google Desktop OAuth 构造的 HTTPS URL。
// 输出：固定的浏览器错误，绝不回显 URL 或查询参数。
use url::Url;

use super::{OAuthError, AUTH_URL};

pub(super) fn open_google_browser(url: &Url) -> Result<(), OAuthError> {
    let base = Url::parse(AUTH_URL).map_err(|_| OAuthError::Browser)?;
    if url.origin() != base.origin()
        || url.path() != base.path()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(OAuthError::Browser);
    }
    crate::system_browser::open_validated(url).map_err(|_| OAuthError::Browser)
}
