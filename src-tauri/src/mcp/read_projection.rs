// 职责：将搜索选中的素材投影成 MCP 专用安全字段。
// 输入：排序后的资产 UUID、只读数据库快照。
// 输出：可公开的相对路径、技术指标、标签、摘要及版权/AI 简报。
use rusqlite::{Row, Transaction};
use serde::Serialize;

use crate::{
    models::LicenseStatus,
    rights_rules::{RightsRule, RuleInput, CERTIFICATE_WHITESPACE},
};

// SQLite derives presence; the certificate body never crosses into MCP Rust code.
const FIELDS: &str =
    "SELECT a.asset_id,l.root_id,l.file_name,l.rel_path,COALESCE(m.media_type,'other'),
    m.duration_ms,m.width,m.height,a.rating,n.body,r.source_platform,r.author_name,
    COALESCE(r.license_status,'unverified'),
    x.asset_category,x.moods_json,x.keywords_json,x.summary,r.license_label,
    COALESCE(length(CAST(trim(r.certificate_text,?2) AS BLOB))>0,0)
    FROM assets a JOIN locations l ON a.asset_id=l.asset_id AND l.missing=0
    LEFT JOIN media_meta m ON m.asset_id=a.asset_id
    LEFT JOIN notes n ON n.asset_id=a.asset_id
    LEFT JOIN asset_rights r ON r.asset_id=a.asset_id
    LEFT JOIN asset_ai x ON x.asset_id=a.asset_id AND x.status='ready'
    WHERE a.asset_id=?1";

#[derive(Serialize)]
pub(super) struct Asset {
    pub(super) asset_id: String,
    pub(super) root_id: String,
    pub(super) relative_path: String,
    file_name: String,
    media_kind: String,
    pub(super) duration_ms: Option<u64>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    pub(super) frame_rate: Option<f64>,
    pub(super) lufs: Option<f64>,
    tags: Vec<String>,
    rating: u8,
    has_note: bool,
    note_summary: Option<String>,
    rights: Rights,
    ai: Option<Insight>,
}

impl Asset {
    pub(super) fn is_av(&self) -> bool {
        matches!(self.media_kind.as_str(), "audio" | "video")
    }
}

#[derive(Serialize)]
struct Rights {
    source_site: Option<String>,
    author: Option<String>,
    license_status: String,
    has_certificate: bool,
    #[serde(flatten)]
    rule: RightsRule,
}

#[derive(Serialize)]
struct Insight {
    category: String,
    moods: Vec<String>,
    keywords: Vec<String>,
    description: Option<String>,
}

pub(super) fn get(
    tx: &Transaction<'_>,
    ids: impl Iterator<Item = String>,
) -> rusqlite::Result<Vec<Asset>> {
    let mut stmt = tx.prepare_cached(FIELDS)?;
    let mut tags = tx.prepare_cached(
        "SELECT tag FROM asset_tags WHERE asset_id=?1 AND length(tag)<=256 ORDER BY tag LIMIT 64",
    )?;
    let mut items = Vec::new();
    for id in ids {
        let mut item = stmt.query_row([&id, CERTIFICATE_WHITESPACE], read)?;
        let rows = tags.query_map([&id], |r| r.get::<_, String>(0))?;
        for tag in rows {
            if let Some(tag) = safe_text(Some(tag?), 256) {
                item.tags.push(tag);
            }
        }
        items.push(item);
    }
    Ok(items)
}

fn read(row: &Row<'_>) -> rusqlite::Result<Asset> {
    let category: Option<String> = row.get(13)?;
    let ai = category
        .map(|category| -> rusqlite::Result<_> {
            Ok(Insight {
                category,
                moods: safe_words(row.get(14)?, 5),
                keywords: safe_words(row.get(15)?, 12),
                description: safe_text(row.get(16)?, 500),
            })
        })
        .transpose()?;
    let source_site = safe_text(row.get(10)?, 128);
    let author = safe_text(row.get(11)?, 256);
    let rule = rule_input(row, [12, 10, 17, 18])?.evaluate(
        author.as_deref().unwrap_or_default(),
        source_site.as_deref().unwrap_or_default(),
        "", // Existing MCP privacy boundary: do not disclose stored source URLs.
    );
    let body = text(row, 9)?;
    Ok(Asset {
        asset_id: row.get(0)?,
        root_id: row.get(1)?,
        file_name: row.get(2)?,
        relative_path: row.get(3)?,
        media_kind: row.get(4)?,
        duration_ms: row.get(5)?,
        width: row.get(6)?,
        height: row.get(7)?,
        frame_rate: None,
        lufs: None,
        tags: Vec::new(),
        rating: row.get(8)?,
        has_note: !body.trim().is_empty(),
        note_summary: super::note::summary(body),
        rights: Rights {
            source_site,
            author,
            license_status: row.get(12)?,
            has_certificate: row.get(18)?,
            rule,
        },
        ai,
    })
}

pub(super) fn rule_input<'a>(
    row: &'a Row<'_>,
    [status, platform, label, certificate]: [usize; 4],
) -> rusqlite::Result<RuleInput<'a>> {
    Ok(RuleInput {
        status: LicenseStatus::from_token(text(row, status)?).unwrap_or_default(),
        platform: text(row, platform)?,
        license_label: text(row, label)?,
        has_certificate: row.get(certificate)?,
    })
}

pub(super) fn safe_words(raw: String, max: usize) -> Vec<String> {
    words(&raw)
        .into_iter()
        .take(max)
        .filter_map(|word| safe_text(Some(word), 64))
        .collect()
}

// Free text is a summary only. Omit it rather than echo URL, common credential,
// or absolute-path literals. Never read persisted credentials or certificate bodies.
pub(super) fn safe_text(raw: Option<String>, max: usize) -> Option<String> {
    let raw = raw?;
    if !safe_literal(&raw) {
        return None;
    }
    let text: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max)
        .collect();
    (!text.is_empty()).then_some(text)
}

pub(super) fn contains_credential(raw: &str) -> bool {
    const LABELS: &[&str] = &[
        "bearer ",
        "api_key",
        "api-key",
        "apikey",
        "password",
        "authorization:",
        "access_token",
        "refresh_token",
        "private key",
    ];
    let folded = raw.to_ascii_lowercase();
    LABELS.iter().any(|label| folded.contains(label))
        || folded.bytes().enumerate().any(|(i, separator)| {
            vendor_token_family(&folded.as_bytes()[..i], separator).is_some()
        })
}

#[derive(Debug, PartialEq, Eq)]
enum VendorTokenFamily {
    ApiSecretKey,
    GitHubClassicPersonal,
    GitHubOAuth,
    GitHubAppUser,
    GitHubAppInstallation,
    GitHubAppRefresh,
    GitHubFineGrainedPersonal,
}

// A prefix is enough to redact, even embedded in a word or with no token payload.
// Match the stem at the separator; ASCII case folding preserves byte positions.
fn vendor_token_family(stem: &[u8], separator: u8) -> Option<VendorTokenFamily> {
    use VendorTokenFamily::*;
    match separator {
        b'-' if stem.ends_with(b"sk") => Some(ApiSecretKey),
        b'_' if stem.ends_with(b"github_pat") => Some(GitHubFineGrainedPersonal),
        b'_' => match stem {
            [.., b'g', b'h', b'p'] => Some(GitHubClassicPersonal),
            [.., b'g', b'h', b'o'] => Some(GitHubOAuth),
            [.., b'g', b'h', b'u'] => Some(GitHubAppUser),
            [.., b'g', b'h', b's'] => Some(GitHubAppInstallation),
            [.., b'g', b'h', b'r'] => Some(GitHubAppRefresh),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn safe_literal(raw: &str) -> bool {
    if raw.contains("://") || contains_credential(raw) {
        return false;
    }
    if raw.contains('\\')
        || raw
            .as_bytes()
            .windows(3)
            .any(|v| v[0].is_ascii_alphabetic() && v[1] == b':' && v[2] == b'/')
    {
        return false;
    }
    !raw.split(|ch: char| {
        ch.is_whitespace() || matches!(ch, '"' | '\'' | '(' | '[' | '=' | ':' | '：')
    })
    .any(|word| word.starts_with('/'))
}

pub(super) fn text<'a>(row: &'a Row<'_>, i: usize) -> rusqlite::Result<&'a str> {
    use rusqlite::types::ValueRef;
    let value = row.get_ref(i)?;
    match value {
        ValueRef::Null => Ok(""),
        _ => value.as_str().map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(i, value.data_type(), Box::new(err))
        }),
    }
}

pub(super) fn words(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{contains_credential, safe_text, vendor_token_family, VendorTokenFamily::*};

    #[test]
    fn vendor_prefixes_are_redacted_without_a_boundary_or_payload() {
        for (stem, separator, family) in [
            ("sk", b'-', ApiSecretKey),
            ("ghp", b'_', GitHubClassicPersonal),
            ("gho", b'_', GitHubOAuth),
            ("ghu", b'_', GitHubAppUser),
            ("ghs", b'_', GitHubAppInstallation),
            ("ghr", b'_', GitHubAppRefresh),
            ("github_pat", b'_', GitHubFineGrainedPersonal),
        ] {
            assert_eq!(vendor_token_family(stem.as_bytes(), separator), Some(family));
            let marker = format!("{}{sep}", stem.to_ascii_uppercase(), sep = char::from(separator));
            for text in [marker.clone(), format!("素材{}!", marker), format!("unbroken{marker}")] {
                assert!(contains_credential(&text));
                assert!(safe_text(Some(text), 1).is_none());
            }
            let note = format!("keep\r\nembedded{marker}\r\nkeep");
            assert_eq!(super::super::note::redact_paths(&note), "keep\r\n[凭据已隐藏]\r\nkeep");
        }
    }

    #[test]
    fn credential_labels_still_match_and_nonprefixes_remain_visible() {
        for label in [
            "BEARER !", "API_KEY", "API-KEY", "APIKEY", "PASSWORD",
            "AUTHORIZATION:", "ACCESS_TOKEN", "REFRESH_TOKEN", "PRIVATE KEY",
        ] {
            assert!(contains_credential(&format!("embedded{label}")));
        }
        for text in ["普通素材", "ask for a clip", "GHZ_ clip", "github path", "sk_ clip", "ghp- clip"] {
            assert_eq!(safe_text(Some(text.into()), 32).as_deref(), Some(text));
        }
    }
}
