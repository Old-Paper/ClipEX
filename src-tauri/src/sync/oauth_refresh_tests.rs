// 职责：验证 OAuth token 续期只更新有效结果。
// 输入：本地假端点返回新 token 或 invalid_grant。
// 输出：检查续期、复用 refresh token 及脱敏错误。
use super::*;

#[tokio::test]
async fn expired_refresh_preserves_identity_and_refresh_secret_and_maps_invalid_grant() {
    let (base, server) = mock(vec![
        ("200 OK", REFRESH_REPLY),
        (
            "400 Bad Request",
            r#"{"error":"invalid_grant","error_description":"do not expose"}"#,
        ),
    ])
    .await;
    let endpoints = endpoint(&base);
    let mut record = TokenRecord {
        client_id: CLIENT_ID.to_owned(),
        client_secret: CLIENT_SECRET.to_owned(),
        access_token: "mock-access".to_owned(),
        refresh_token: "mock-refresh".to_owned(),
        expires_at: 1,
        token_type: "Bearer".to_owned(),
        subject: "mock-subject".to_owned(),
        email: "mock@example.invalid".to_owned(),
        name: "Mock".to_owned(),
    };
    let proxy = ResolvedProxy::direct();
    let cancel = CancelToken::new();
    refresh_at(&mut record, &proxy, &cancel, &endpoints, 1)
        .await
        .unwrap();
    refresh_at(
        &mut record,
        &proxy,
        &cancel,
        &endpoint("http://127.0.0.1:1"),
        1,
    )
    .await
    .unwrap();
    assert_eq!(record.access_token, "mock-refreshed");
    assert_eq!(record.refresh_token, "mock-refresh");
    assert_eq!(record.subject, "mock-subject");
    let expiry = record.expires_at;
    assert!(expiry > unix_now().unwrap());
    let result = refresh_at(&mut record, &proxy, &cancel, &endpoints, expiry).await;
    assert_eq!(result, Err(OAuthError::ReauthorizationRequired));
    assert_eq!(record.expires_at, expiry);
    assert_eq!(record.access_token, "mock-refreshed");
    assert!(server
        .await
        .unwrap()
        .iter()
        .all(|req| req.contains("grant_type=refresh_token")
            && req.contains("refresh_token=mock-refresh")));
}
