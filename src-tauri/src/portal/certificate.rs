// 职责：验证 Pixabay 证书文件，保留原文并按可信度恢复素材信息。
// 输入：受限字节、浏览器建议文件名、当前页面以及唯一待归档候选。
// 输出：纯文本版权证书、作者及标识，或分类后的导入错误。
use std::path::Path;

use super::metadata::{clean_author, numeric_id, pixabay_id, pixabay_page, rights_url};
use crate::models::{IpcError, CERTIFICATE_MAX_BYTES};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CertificateError {
    TooLarge,
    Pdf,
    Html,
    Utf8,
    Format,
}

impl CertificateError {
    pub fn ipc(self) -> IpcError {
        let (code, message) = match self {
            Self::TooLarge => (
                "portal_certificate_too_large",
                "证书文件超过 256 KiB 上限，未自动导入。",
            ),
            Self::Pdf => (
                "portal_certificate_pdf",
                "当前下载的是 PDF 证书，暂仅支持自动吸收 TXT 文本证书。",
            ),
            Self::Html => (
                "portal_certificate_html",
                "下载到的是网页而非授权证书，请确认已在内置浏览器登录 Pixabay 后重试。",
            ),
            Self::Utf8 => (
                "portal_certificate_utf8",
                "该文件不是有效 UTF-8 文本，无法作为文本证书导入。",
            ),
            Self::Format => (
                "portal_invalid_certificate",
                "未识别为 Pixabay 授权证书格式，可在详情栏版权区手动粘贴保存。",
            ),
        };
        IpcError::new(code, message)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct PixabayCertificate {
    pub text: String,
    pub asset_id: String,
    pub author: String,
    pub title: String,
    pub source_url: String,
}

fn extension(filename: &str) -> String {
    Path::new(filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn candidate(filename: &str) -> bool {
    matches!(extension(filename).as_str(), "txt" | "pdf" | "html" | "htm")
}

fn detect<'a>(bytes: &'a [u8], filename: &str) -> Result<&'a str, CertificateError> {
    if bytes.len() > CERTIFICATE_MAX_BYTES {
        return Err(CertificateError::TooLarge);
    }
    let leading = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let start = leading
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(leading.len());
    let leading = &leading[start..];
    if leading.starts_with(b"%PDF-") || extension(filename) == "pdf" {
        return Err(CertificateError::Pdf);
    }
    let prefix = leading[..leading.len().min(32)].to_ascii_lowercase();
    if [
        "<!doctype html",
        "<html",
        "<head",
        "<body",
        "<script",
        "<title",
        "<!--",
    ]
    .iter()
    .any(|tag| prefix.starts_with(tag.as_bytes()))
        || matches!(extension(filename).as_str(), "html" | "htm")
    {
        return Err(CertificateError::Html);
    }
    std::str::from_utf8(bytes).map_err(|_| CertificateError::Utf8)
}

#[derive(Clone, Copy)]
enum Field {
    Id,
    Url,
    Author,
    Title,
}

fn field(line: &str) -> Option<(Field, &str)> {
    let (key, value) = line.split_once([':', '：'])?;
    let key = key.trim().replace('’', "'").to_ascii_lowercase();
    let field = match key.as_str() {
        "audio file id" | "audio id" | "sound effect id" | "music id" | "video id" | "image id"
        | "content id" | "asset id" | "illustration id" | "vector id" | "photo id" | "media id"
        | "video file id" | "image file id" | "file id" | "id" => Field::Id,
        "audio file url" | "audio url" | "sound effect url" | "music url" | "video url"
        | "image url" | "content url" | "asset url" | "illustration url" | "vector url"
        | "photo url" | "media url" | "source url" | "video file url" | "image file url"
        | "file url" | "url" => Field::Url,
        "author"
        | "author name"
        | "creator"
        | "content author"
        | "licensor"
        | "licensor's username"
        | "licensor username"
        | "artist" => Field::Author,
        "audio file title" | "video file title" | "image file title" | "title"
        | "content title" | "file title" => Field::Title,
        _ => return None,
    };
    Some((field, value.trim()))
}

fn filename_id(filename: &str) -> Option<&str> {
    let stem = Path::new(filename).file_stem()?.to_str()?;
    // Match known certificate names, not arbitrary numbers in a browser filename.
    let lower = stem.to_ascii_lowercase();
    let prefixes = [
        "pixabay-license-certificate",
        "pixabay-content-license-certificate",
        "pixabay-license",
        "pixabay-certificate",
        "license-certificate",
        "content-license-certificate",
        "certificate",
        "license",
    ];
    if let Some(prefix) = prefixes.iter().find(|prefix| lower.starts_with(**prefix)) {
        return numeric_id(stem[prefix.len()..].strip_prefix(['-', '_', ' '])?);
    }
    lower
        .strip_suffix("-license")
        .or_else(|| lower.strip_suffix("-certificate"))
        .and_then(|body| stem.get(..body.len()))
        .and_then(|body| numeric_id(body.rsplit('-').next()?))
        .or_else(|| numeric_id(stem))
}

pub fn parse(
    bytes: &[u8],
    filename: &str,
    page_url: &str,
    queued_id: Option<&str>,
) -> Result<PixabayCertificate, CertificateError> {
    let text = detect(bytes, filename)?;
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(CertificateError::Format);
    }
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = body
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let heading = lines.clone().take(8).any(|line| {
        [
            "PIXABAY LICENSE CERTIFICATE",
            "PIXABAY CONTENT LICENSE CERTIFICATE",
            "PIXABAY CONTENT LICENSE",
        ]
        .iter()
        .any(|expected| line.trim_end_matches(':').eq_ignore_ascii_case(expected))
    });
    let urls = || {
        body.split_whitespace().filter_map(|word| {
            let word = word.trim_matches(['(', ')', '<', '>', '[', ']', ',', '.', '"', '\'']);
            pixabay_page(word, false)
        })
    };
    if !heading
        && !(body.to_ascii_lowercase().contains("content license")
            && urls().any(|url| {
                matches!(
                    url.path().trim_end_matches('/'),
                    "/service/terms" | "/service/license"
                )
            }))
    {
        return Err(CertificateError::Format);
    }
    let mut lines = lines.peekable();
    let mut explicit = None;
    let mut body_url = None;
    let mut author = String::new();
    let mut title = String::new();
    while let Some(line) = lines.next() {
        let Some((kind, value)) = field(line) else {
            continue;
        };
        let value = if value.is_empty() && lines.peek().is_some_and(|next| field(next).is_none()) {
            lines.next().unwrap_or_default()
        } else {
            value
        };
        match kind {
            Field::Id => {
                if let Some(id) = numeric_id(value) {
                    if explicit.is_some_and(|previous| id != previous) {
                        return Err(CertificateError::Format);
                    }
                    explicit = Some(id);
                }
            }
            Field::Url => {
                if let Some(url) =
                    pixabay_page(value, false).filter(|url| pixabay_id(url).is_some())
                {
                    if body_url
                        .as_ref()
                        .is_some_and(|previous| pixabay_id(previous) != pixabay_id(&url))
                    {
                        return Err(CertificateError::Format);
                    }
                    body_url = Some(url);
                }
            }
            Field::Author if author.is_empty() => author = clean_author(value),
            Field::Title if title.is_empty() => title = clean_author(value),
            Field::Author | Field::Title => {}
        }
    }
    for url in urls().filter(|url| pixabay_id(url).is_some()) {
        if body_url
            .as_ref()
            .is_some_and(|previous| pixabay_id(previous) != pixabay_id(&url))
        {
            return Err(CertificateError::Format);
        }
        if body_url.is_none() {
            body_url = Some(url);
        }
    }
    if explicit
        .zip(body_url.as_ref().and_then(pixabay_id))
        .is_some_and(|(id, url_id)| id != url_id)
    {
        return Err(CertificateError::Format);
    }
    let page = pixabay_page(page_url, true);
    let id = explicit
        .or_else(|| body_url.as_ref().and_then(pixabay_id))
        .or_else(|| filename_id(filename))
        .or_else(|| page.as_ref().and_then(pixabay_id))
        .or_else(|| queued_id.and_then(numeric_id))
        .ok_or(CertificateError::Format)?;
    let source_url = body_url
        .as_ref()
        .into_iter()
        .chain(page.as_ref())
        .filter(|url| pixabay_id(url) == Some(id))
        .filter(|url| url.scheme() == "https")
        .find_map(rights_url)
        .unwrap_or_default();
    Ok(PixabayCertificate {
        text: text.to_owned(),
        asset_id: id.to_owned(),
        author,
        title,
        source_url,
    })
}
