// 职责：离线回归嗅探桥边界、桶隔离与两站候选策略。
// 输入：合成消息、媒体元数据和不同代次的文档桶。
// 输出：不联网、不写入素材库的安全与协议断言。
use serde_json::{json, Value};
use url::Url;

use super::{bucket::Bucket, message::{self, Observation, Report}, quick_policy};
use crate::models::SnifferKind;

const PAGE: &str = "https://www.myinstants.com/en/instant/sample/?a=1";
const MEDIA: &str = "https://www.myinstants.com/media/sounds/sample.mp3?sample=1";

fn wire(kind: &str) -> Value {
    json!({"v":2,"tab_id":"tab-a","doc_id":"doc-1","page":PAGE,"kind":kind,"nav_nonce":"nonce-a"})
}

fn decode(value: &Value, token: &str, tab: &str, sender: &str) -> Option<Report> {
    let message = format!("{token}\n{value}");
    message::decode("token", tab, &message, &Url::parse(sender).unwrap(), &Url::parse(PAGE).unwrap())
        .map(|message| message.report)
}

fn audio(key: &str) -> Observation {
    Observation {
        key: key.into(), name: "sample.mp3".into(), kind: SnifferKind::Audio, label: "试听".into(),
        candidates: vec![MEDIA.into()], preview: None, pin_id: None, media_hash: None, role: None,
    }
}

#[test]
fn wire_binds_token_tab_committed_path_query_and_schema() {
    let hello = wire("hello");
    assert!(matches!(decode(&hello, "token", "tab-a", &format!("{PAGE}#fragment")), Some(Report::Hello)));
    assert!(decode(&hello, "wrong", "tab-a", PAGE).is_none());
    assert!(decode(&hello, "token", "tab-b", PAGE).is_none());
    assert!(decode(&hello, "token", "tab-a", &PAGE.replace("a=1", "a=2")).is_none());
    assert!(decode(&hello, "token", "tab-a", &PAGE.replace("sample/", "iframe/")).is_none());
    let mut invalid = hello.clone();
    invalid["nav_nonce"] = json!("x".repeat(65));
    assert!(decode(&invalid, "token", "tab-a", PAGE).is_none());
    invalid = hello.clone();
    invalid["page"] = json!("x".repeat(message::MAX_MESSAGE_BYTES));
    assert!(decode(&invalid, "token", "tab-a", PAGE).is_none());
    invalid = hello;
    invalid["destination"] = json!("C:/invalid");
    assert!(decode(&invalid, "token", "tab-a", PAGE).is_none());
}

#[test]
fn quick_requires_exact_item_url_title_single_item_and_epoch() {
    let mut request = wire("quick");
    let item = json!({"key":"media-1","name":"sample.mp3","kind":"audio","label":"试听","candidates":[MEDIA]});
    request["request_id"] = json!("request-1");
    request["url"] = json!(MEDIA);
    request["title"] = json!("sample.mp3");
    request["items"] = json!([item.clone()]);
    assert!(decode(&request, "token", "tab-a", PAGE).is_none());
    request["epoch"] = json!("epoch-1");
    assert!(matches!(decode(&request, "token", "tab-a", PAGE), Some(Report::Quick { .. })));
    request["items"] = json!([item.clone(), item.clone()]);
    assert!(decode(&request, "token", "tab-a", PAGE).is_none());
    request["items"] = json!([item]);
    request["url"] = json!(format!("{MEDIA}2"));
    assert!(decode(&request, "token", "tab-a", PAGE).is_none());
    request["url"] = json!(MEDIA);
    request["title"] = json!("other.mp3");
    assert!(decode(&request, "token", "tab-a", PAGE).is_none());
}

#[test]
fn status_query_is_document_scoped_and_cannot_submit_media() {
    let mut request = wire("status");
    request["request_id"] = json!("request-1");
    assert!(decode(&request, "token", "tab-a", PAGE).is_none());
    request["epoch"] = json!("epoch-1");
    assert!(matches!(decode(&request, "token", "tab-a", PAGE), Some(Report::Status(id)) if id == "request-1"));
    assert!(decode(&request, "token", "tab-b", PAGE).is_none());
    request["url"] = json!(MEDIA);
    assert!(decode(&request, "token", "tab-a", PAGE).is_none());
}

#[test]
fn document_bucket_bounds_items_never_infers_primary_and_clear_rotates_epoch() {
    let source = Url::parse(PAGE).unwrap();
    let mut first = Bucket::new(1, "doc-1".into(), source.clone());
    let second = Bucket::new(2, "doc-2".into(), source);
    assert!(first.observe(vec![audio("first")]));
    assert!(!first.primary(Some("unknown".into())));
    assert!(first.view("tab-a").primary_key.is_none());
    assert!(first.primary(Some("first".into())));
    assert!(second.lookup("first").is_err());
    assert_ne!(first.epoch, second.epoch);
    assert!(first.observe((0..200).map(|i| audio(&format!("sound-{i}"))).collect()));
    assert!(first.view("tab-a").primary_key.is_none());
    assert_eq!(first.view("tab-a").items.len(), 200);
    let old = first.epoch.clone();
    first.clear();
    assert_ne!(first.epoch, old);
    assert!(first.view("tab-a").items.is_empty());
    assert!(!first.view("tab-a").page.contains('?'));
}

#[test]
fn myinstants_rejects_cross_origin_and_ambiguous_paths() {
    let page = Url::parse(PAGE).unwrap();
    assert!(quick_policy::check(&page, &audio("media")));
    for bad in [
        "https://myinstants.com/media/sounds/sample.mp3",
        "https://www.myinstants.com.evil.test/media/sounds/sample.mp3",
        "https://www.myinstants.com:8443/media/sounds/sample.mp3",
        "https://www.myinstants.com/media/sounds/../sounds/sample.mp3",
        "https://www.myinstants.com/media/sounds/sample%2fabc.mp3",
        "https://www.myinstants.com/media/sounds/sample%252e.mp3",
        "https://foo@www.myinstants.com/media/sounds/sample.mp3",
    ] {
        assert!(!quick_policy::myinstants_url(&page, bad), "{bad}");
    }
}

#[test]
fn pinterest_rejects_mixed_hashes_small_thumbnails_and_forged_hosts() {
    let page = Url::parse("https://www.pinterest.co.uk/pin/123/").unwrap();
    let mut item = audio("pin-image:0123456789abcdef");
    item.kind = SnifferKind::Image;
    let make = |host, size, hash| format!("https://{host}/{size}/ab/cd/ef/{hash}.jpg");
    let original = make("i.pinimg.com", "originals", "0123456789abcdef");
    let same = make("i.pinimg.com", "736x", "0123456789abcdef");
    item.candidates = vec![original.clone(), same];
    assert!(quick_policy::check(&page, &item));
    for different in [
        make("i.pinimg.com", "736x", "0123456789abcdee"),
        make("i.pinimg.com", "75x", "0123456789abcdef"),
        make("pinimg.com.evil.test", "736x", "0123456789abcdef"),
    ] {
        item.candidates = vec![original.clone(), different];
        assert!(!quick_policy::check(&page, &item));
    }
}

#[cfg(windows)]
#[test]
fn production_probe_uses_ordered_v2_wire_without_tauri_fallback() {
    let script = super::probe_script::script("tab-opaque", "token-opaque", "public-verifier");
    let mut offset = 0;
    for marker in [
        "self !== top", "function primaryMedia(", "function snifferNetwork(",
        "function pinMediaMap(", "function pinterestParser(", "function quickFeedback(",
        "function myinstantsPlayback(", "function myinstantsAdapter(", "function pinterestQuick(",
        "function installSniffer(", "const adapterWire = installSniffer(",
        "hostReceipts(receiptPublic, (data) =>", "adapterWire.ready(wireQuick)",
    ] {
        offset += script[offset..].find(marker).expect(marker) + marker.len();
    }
    for marker in ["postWire(text)", "sendWire('primary'", "sendWire('quick'", "data.status.epoch === wireEpoch"] {
        assert!(script.contains(marker), "missing {marker}");
    }
    assert!(!script.contains("__TAURI"));
    assert!(!script.contains("postMessage(payload)"));
}

#[cfg(windows)]
#[test]
fn signed_receipts_are_utf8_fixed_width_and_unique_to_controller() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};
    let keys = super::receipt::Keys::new().unwrap();
    let foreign = super::receipt::Keys::new().unwrap();
    let verifier = |s: String| UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, STANDARD.decode(s).unwrap());
    let payload = serde_json::json!({"v":2,"tab_id":"t","kind":"challenge","page":"中文页"});
    for seq in 1..=2 {
        let packet = keys.seal(&payload).unwrap();
        let (sig, body) = packet.split_at(88);
        let sig = STANDARD.decode(sig).unwrap();
        assert_eq!(sig.len(), 64);
        assert!(!packet.contains(&keys.uplink));
        assert!(verifier(keys.public()).verify(body.as_bytes(), &sig).is_ok());
        assert!(verifier(foreign.public()).verify(body.as_bytes(), &sig).is_err());
        let frame: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(frame["channel"], "clipex-host-receipt-v1");
        assert_eq!(frame["seq"], seq);
        assert_eq!(frame["payload"], payload);
    }
}
