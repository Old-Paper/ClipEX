// 职责：检查素材投影对凭据标记的处理。
// 输入：已知凭据前缀与可公开的说明文本。
// 输出：对应的脱敏断言及误报检查。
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
        assert_eq!(
            vendor_token_family(stem.as_bytes(), separator),
            Some(family)
        );
        let marker = format!(
            "{}{sep}",
            stem.to_ascii_uppercase(),
            sep = char::from(separator)
        );
        for text in [
            marker.clone(),
            format!("素材{}!", marker),
            format!("unbroken{marker}"),
        ] {
            assert!(contains_credential(&text));
            assert!(safe_text(Some(text), 1).is_none());
        }
        let note = format!("keep\r\nembedded{marker}\r\nkeep");
        assert_eq!(
            super::super::note::redact_paths(&note),
            "keep\r\n[凭据已隐藏]\r\nkeep"
        );
    }
}

#[test]
fn credential_labels_still_match_and_nonprefixes_remain_visible() {
    for label in [
        "BEARER !",
        "API_KEY",
        "API-KEY",
        "APIKEY",
        "PASSWORD",
        "AUTHORIZATION:",
        "ACCESS_TOKEN",
        "REFRESH_TOKEN",
        "PRIVATE KEY",
    ] {
        assert!(contains_credential(&format!("embedded{label}")));
    }
    for text in [
        "普通素材",
        "ask for a clip",
        "GHZ_ clip",
        "github path",
        "sk_ clip",
        "ghp- clip",
    ] {
        assert_eq!(safe_text(Some(text.into()), 32).as_deref(), Some(text));
    }
}
