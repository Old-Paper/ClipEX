// 职责：以本机 HTTP 证明 Drive 备份目录预检的放行、拦截及脱敏。
// 输入：临时监听地址及合成目录、授权值和 HTTP 响应。
// 输出：只读取目标，以及目标响应、错误码与下游门闸的断言。
use serde_json::{json, Value};

use super::*;
use crate::sync::{
    drive::tests::{recorded, server, TOKEN},
    proxy::ResolvedProxy,
};

const FOLDER: &str = "fixture_folder";
const PARENT: &str = "fixture_parent";
const PRIVATE_NAME: &str = "directory@example.invalid";

fn metadata(trashed: bool, explicitly_trashed: bool) -> Value {
    json!({
        "id": FOLDER,
        "mimeType": "application/vnd.google-apps.folder",
        "trashed": trashed,
        "explicitlyTrashed": explicitly_trashed,
        "parents": [PARENT],
        "name": PRIVATE_NAME,
    })
}

async fn exercise(
    status: u16,
    body: String,
    used_saved_id: bool,
    expected: Option<&str>,
) -> Option<IpcError> {
    // The only allowed request is the target GET; the fixture rejects any follow-up.
    let (endpoint, job) = server(vec![(status, body)]).await;
    let client = drive::client(&ResolvedProxy::direct()).unwrap();
    let mut continued = false;
    let outcome = tokio::time::timeout(Duration::from_secs(5), async {
        verify(
            &client,
            &endpoint,
            FOLDER,
            used_saved_id,
            TOKEN,
            &CancelToken::new(),
        )
        .await?;
        continued = true; // Same early-return gate as the production provider before discovery.
        Ok::<_, IpcError>(())
    })
    .await
    .unwrap();
    assert_eq!(continued, expected.is_none());
    let error = outcome.err();
    assert_eq!(error.as_ref().map(|error| error.code.as_str()), expected);
    if let Some(error) = &error {
        let wire = serde_json::to_string(error).unwrap();
        for private in [TOKEN, FOLDER, PARENT, PRIVATE_NAME, &endpoint] {
            assert!(!wire.contains(private));
        }
    }
    let requests = recorded(job).await;
    let [request] = requests.as_slice() else {
        panic!("expected only the target GET");
    };
    assert_eq!(request.method, "GET");
    let url = url::Url::parse(&format!("http://localhost{}", request.target)).unwrap();
    assert_eq!(url.path(), format!("/drive/v3/files/{FOLDER}"));
    let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(query.len(), 2);
    assert_eq!(query.get("fields").unwrap(), "id,mimeType,trashed");
    assert_eq!(query.get("supportsAllDrives").unwrap(), "true");
    assert!(request
        .headers
        .lines()
        .any(|line| line.split_once(':').is_some_and(|(key, value)| {
            key.eq_ignore_ascii_case("authorization") && value.trim() == format!("Bearer {TOKEN}")
        })));
    assert!(!request.target.contains(TOKEN));
    error
}

#[tokio::test]
async fn active_target_allows_sync_without_a_parent_request() {
    for used_saved_id in [false, true] {
        exercise(200, metadata(false, false).to_string(), used_saved_id, None).await;
    }
}

#[tokio::test]
async fn direct_or_inherited_trash_on_target_stops_sync() {
    for explicitly_trashed in [false, true] {
        exercise(
            200,
            metadata(true, explicitly_trashed).to_string(),
            true,
            Some("remote_root_trashed"),
        )
        .await;
    }
}

#[tokio::test]
async fn target_requires_matching_id_folder_mime_type_and_explicit_trash_state() {
    for (field, replacement) in [
        ("id", Some(json!(PARENT))),
        ("id", None),
        ("mimeType", Some(json!("application/vnd.google-apps.shortcut"))),
        ("mimeType", None),
        ("trashed", None),
        ("trashed", Some(Value::Null)),
        ("trashed", Some(json!("false"))),
    ] {
        let mut body = metadata(false, false);
        if let Some(replacement) = replacement {
            body[field] = replacement;
        } else {
            body.as_object_mut().unwrap().remove(field);
        }
        exercise(200, body.to_string(), true, Some("drive_response_invalid")).await;
    }
    exercise(200, PRIVATE_NAME.into(), true, Some("drive_response_invalid")).await;
}

#[tokio::test]
async fn target_404_reports_binding_source_without_private_data() {
    for (used_saved_id, message) in [
        (true, "无法访问云端备份目录（使用了已保存的目录绑定）。"),
        (false, "无法访问云端备份目录（本次按名称查找或创建）。"),
    ] {
        let error = exercise(
            404,
            format!("{TOKEN} {FOLDER} {PARENT} {PRIVATE_NAME}"),
            used_saved_id,
            Some("remote_root_missing"),
        )
        .await
        .unwrap();
        assert_eq!(error.message, message);
    }
}

#[tokio::test]
async fn other_target_http_failures_keep_their_existing_diagnostics() {
    for (status, code, message) in [
        (
            401,
            "oauth_reauthorize",
            "Google 授权已失效，请重新连接账户。",
        ),
        (
            403,
            "drive_permission_denied",
            "Google Drive 拒绝访问，请检查账户权限及组织的 Drive 策略。",
        ),
        (407, "drive_proxy_auth", "代理要求认证，请检查同步代理设置。"),
        (
            504,
            "drive_timeout",
            "Google Drive 响应超时，请检查网络和代理后重试。",
        ),
    ] {
        let error = exercise(status, PRIVATE_NAME.into(), true, Some(code))
            .await
            .unwrap();
        assert_eq!(error.message, format!("核查备份目录失败：{message}"));
    }
}
