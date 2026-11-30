// 职责：以本机 HTTP 证明 Drive 回收站预检的放行、拦截及脱敏。
// 输入：临时监听地址及合成目录链、授权值和 HTTP 响应。
// 输出：请求方法、字段、次数、错误码与下游未执行的断言。
use super::*;
use crate::sync::{
    drive,
    drive::tests::{recorded, server, TOKEN},
    proxy::ResolvedProxy,
};

const FOLDER: &str = "fixture_folder";
const PARENT: &str = "fixture_parent";
const PRIVATE_NAME: &str = "directory@example.invalid";

fn metadata(id: &str, trashed: bool, parents: &[&str]) -> (u16, String) {
    (
        200,
        serde_json::json!({"id": id, "name": PRIVATE_NAME, "trashed": trashed, "parents": parents})
            .to_string(),
    )
}

async fn exercise(replies: Vec<(u16, String)>, ids: &[&str], expected: Option<&str>) {
    let (endpoint, job) = server(replies).await;
    let client = drive::client(&ResolvedProxy::direct()).unwrap();
    let mut continued = false;
    let outcome = tokio::time::timeout(Duration::from_secs(5), async {
        verify(&client, &endpoint, FOLDER, TOKEN, &CancelToken::new()).await?;
        continued = true; // Same early-return gate as the production provider before discovery.
        Ok::<_, IpcError>(())
    })
    .await
    .unwrap();
    assert_eq!(continued, expected.is_none());
    if let Some(code) = expected {
        let error = outcome.unwrap_err();
        assert_eq!(error.code, code);
        let wire = serde_json::to_string(&error).unwrap();
        for private in [TOKEN, FOLDER, PARENT, PRIVATE_NAME, &endpoint] {
            assert!(!wire.contains(private));
        }
    } else {
        outcome.unwrap();
    }
    let requests = recorded(job).await;
    assert_eq!(requests.len(), ids.len());
    for (request, id) in requests.iter().zip(ids) {
        assert_eq!(request.method, "GET");
        let url = url::Url::parse(&format!("http://localhost{}", request.target)).unwrap();
        assert_eq!(url.path(), format!("/drive/v3/files/{id}"));
        let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(query.get("fields").unwrap(), FIELDS);
        assert_eq!(query.get("supportsAllDrives").unwrap(), "true");
        assert!(request
            .headers
            .lines()
            .any(|line| line.split_once(':').is_some_and(|(key, value)| {
                key.eq_ignore_ascii_case("authorization")
                    && value.trim() == format!("Bearer {TOKEN}")
            })));
        assert!(!request.target.contains(TOKEN));
    }
}

#[tokio::test]
async fn active_root_and_ancestors_allow_sync() {
    exercise(
        vec![
            metadata(FOLDER, false, &[PARENT]),
            metadata(PARENT, false, &[]),
        ],
        &[FOLDER, PARENT],
        None,
    )
    .await;
}

#[tokio::test]
async fn trashed_root_stops_before_any_ancestor_or_sync() {
    exercise(
        vec![metadata(FOLDER, true, &[PARENT])],
        &[FOLDER],
        Some("remote_root_trashed"),
    )
    .await;
}

#[tokio::test]
async fn trashed_parent_blocks_sync() {
    exercise(
        vec![
            metadata(FOLDER, false, &[PARENT]),
            metadata(PARENT, true, &[]),
        ],
        &[FOLDER, PARENT],
        Some("remote_root_trashed"),
    )
    .await;
}

#[tokio::test]
async fn circular_parent_chain_fails_closed_without_refetching() {
    exercise(
        vec![
            metadata(FOLDER, false, &[PARENT]),
            metadata(PARENT, false, &[FOLDER]),
        ],
        &[FOLDER, PARENT],
        Some("drive_response_invalid"),
    )
    .await;
}

#[tokio::test]
async fn folder_not_found_returns_private_rebinding_guidance() {
    exercise(
        vec![(404, format!("{TOKEN} {FOLDER} {PRIVATE_NAME}"))],
        &[FOLDER],
        Some("remote_root_missing"),
    )
    .await;
}

#[tokio::test]
async fn ancestor_limit_fails_closed() {
    let mut chain = vec![FOLDER.to_owned()];
    chain.extend((1..=17).map(|n| format!("fixture_ancestor_{n}")));
    let replies = chain
        .windows(2)
        .map(|pair| metadata(&pair[0], false, &[&pair[1]]))
        .collect();
    let checked: Vec<_> = chain[..17].iter().map(String::as_str).collect();
    exercise(replies, &checked, Some("drive_response_invalid")).await;
}
