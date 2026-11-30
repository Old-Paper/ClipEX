// 职责：验证版权链接与凭证字段的安全限制。
// 输入：合成 URL 和字段边界样本。
// 输出：对规范化前校验与文本长度规则的断言。
use super::*;

#[test]
fn url_parser_rejects_unsafe_literals_before_normalizing() {
    for bad in [
        "https:///example.com",
        "https://",
        "file:///C:/clip",
        "//example.com",
        "https://user@example.com/",
        "https://@example.com/",
        "https://example.com/a b",
        "https://example.com/a%00",
        "https://example.com/a%20b",
        "https://example.com/%4g",
        "https://example.com/a/../b",
        "https://example.com/a/./b",
        "https://example.com/%2e./b",
        "https://example.com/a%2F..%2fb",
        "https://example.com/%252e%252e/b",
        "https://example.com/a\\b",
        "https://example.com/%5cb",
        "https://example.com/a?x=\n",
    ] {
        assert!(validate_source_url(bad).is_err(), "{bad:?}");
    }
    for good in [
        "HTTPS://Example.com:443/%E8%89%BA%E6%9C%AF?q=x%25#item",
        "https://example.com/releases/1.2.3?document=../name",
        "http://[::1]:8080/source",
        "https://例子.example/素材",
    ] {
        assert!(validate_source_url(good).is_ok(), "{good:?}");
    }
}

#[test]
fn text_limits_are_utf8_bytes_for_certificates_and_scalars_for_fields() {
    let exact = "文".repeat(CERTIFICATE_MAX_BYTES / 3) + "x";
    assert_eq!(exact.len(), CERTIFICATE_MAX_BYTES);
    assert!(validate_certificate(&exact).is_ok());
    assert!(validate_certificate(&(exact + "x")).is_err());
    assert!(validate_source_key(&"源".repeat(128), "例").is_ok());
    assert!(validate_source_key(&"源".repeat(129), "例").is_err());
}
