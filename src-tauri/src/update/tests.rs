// 职责：离线验证版本选择、发布安全边界、持久化及自动检查限流。
// 输入：合成发布 JSON、注入时钟、伪传输和临时配置目录。
// 输出：可重复的断言；不访问 GitHub、系统浏览器或用户资产。
use std::future::{pending, ready};

use serde_json::json;

use super::*;

fn release(tag: &str, draft: bool, prerelease: bool) -> serde_json::Value {
    json!({
        "tag_name": tag,
        "html_url": format!("https://github.com/Old-Paper/ClipEX/releases/tag/{tag}"),
        "body": "  <b>plain text only</b>  ",
        "draft": draft,
        "prerelease": prerelease,
    })
}

fn items(values: serde_json::Value) -> Vec<GitHubRelease> {
    transport::parse_response(&serde_json::to_vec(&values).unwrap())
        .ok()
        .unwrap()
}

#[test]
fn semver_order_stable_channel_and_invalid_candidates() {
    let current = releases::version("0.1.0-alpha.2").unwrap();
    let choose = |prerelease| {
        releases::choose(items(json!([
            release("2.0.0", true, false),
            release("1.8.0", false, true),
            release("1.9.0-alpha.9", false, true),
            release("v1.9.0-alpha.10", false, false),
            release("v1.0.0", false, false),
            release("v1.0", false, false),
            {"tag_name":"5.0.0", "html_url":"https://evil.example", "draft": false, "prerelease": false},
        ])), &current, prerelease).unwrap()
    };
    let latest = choose(true);
    assert_eq!(latest.version, "1.9.0-alpha.10");
    assert!(latest.prerelease);
    assert_eq!(latest.summary, "<b>plain text only</b>");
    let stable = choose(false);
    assert_eq!(stable.version, "1.0.0");
    assert!(!stable.prerelease);
    let same = |version| items(json!([release(version, false, false)]));
    assert!(releases::choose(same("v0.1.0-alpha.2+build.5"), &current, true).is_none());
    assert!(releases::choose(same("0.1.0-alpha.1"), &current, true).is_none());
    assert!(releases::choose(same("0.1.0"), &current, false).is_some());
}

#[test]
fn validates_official_urls_without_relying_on_parser_normalization() {
    assert!(releases::release_url(
        "https://github.com/Old-Paper/ClipEX/releases/tag/v0.1.0+build.1"
    )
    .is_some());
    for invalid in [
        "http://github.com/Old-Paper/ClipEX/releases/tag/v1.0.0",
        "https://github.com:443/Old-Paper/ClipEX/releases/tag/v1.0.0",
        "https://user@github.com/Old-Paper/ClipEX/releases/tag/v1.0.0",
        "https://github.com.evil.test/Old-Paper/ClipEX/releases/tag/v1.0.0",
        "https://github.com/Other/ClipEX/releases/tag/v1.0.0",
        "https://github.com/Old-Paper/Other/releases/tag/v1.0.0",
        "https://github.com/Old-Paper/ClipEX/releases-main/tag/v1.0.0",
        "https://github.com/Old-Paper/ClipEX/releases/../issues",
        "https://github.com/Old-Paper/ClipEX/releases/%2e%2e/issues",
        "https://github.com/Old-Paper/ClipEX/releases/tag%2fv1.0.0",
        "https://github.com/Old-Paper/ClipEX/releases/tag/v1.0.0#x",
        "https://github.com/Old-Paper/ClipEX/releases/tag/v1.0.0?x",
        "https://github.com/Old-Paper/ClipEX/releases/\tlatest",
        "https://github.com/Old-Paper/ClipEX/releases/..\\issues",
    ] {
        assert!(releases::release_url(invalid).is_none(), "{invalid}");
    }
}

#[test]
fn legacy_config_defaults_and_preserves_unknown_data() {
    let config: AppSettings =
        serde_json::from_str(r#"{"onboarding_completed":true,"future":{"x":1}}"#).unwrap();
    assert!(config.auto_check_updates);
    assert!(config.include_prerelease_updates);
    assert_eq!(config.ignored_update_version, None);
    assert_eq!(config.last_update_check_ts, None);
    assert_eq!(serde_json::to_value(config).unwrap()["future"]["x"], 1);
}

#[tokio::test]
async fn first_automatic_check_enforces_cooldown_and_process_once_manual_bypasses() {
    const LAST: i64 = 1_000_000;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let service = UpdateService::new(false);
    let settings = RwLock::new(AppSettings {
        last_update_check_ts: Some(LAST),
        ..Default::default()
    });
    for timestamp in [LAST - 1, LAST + COOLDOWN_SECONDS - 1] {
        assert_eq!(
            service
                .check(
                    path,
                    &settings,
                    false,
                    || timestamp,
                    |_| unreachable_fetch()
                )
                .await,
            UpdateCheckResult::Skipped
        );
    }
    let elapsed = LAST + COOLDOWN_SECONDS;
    assert!(matches!(
        service
            .check(
                path,
                &settings,
                false,
                || elapsed,
                |_| ready(Ok(Vec::new()))
            )
            .await,
        UpdateCheckResult::UpToDate { .. }
    ));
    assert_eq!(settings::load(path).last_update_check_ts, Some(elapsed));
    let later = elapsed + COOLDOWN_SECONDS;
    assert_eq!(
        service
            .check(path, &settings, false, || later, |_| unreachable_fetch())
            .await,
        UpdateCheckResult::Skipped
    );
    assert!(matches!(
        service
            .check(
                path,
                &settings,
                true,
                || elapsed + 1,
                |_| ready(Ok(Vec::new()))
            )
            .await,
        UpdateCheckResult::UpToDate { .. }
    ));
    assert_eq!(settings::load(path).last_update_check_ts, Some(elapsed + 1));
}

fn unreachable_fetch() -> std::future::Ready<Result<Vec<GitHubRelease>, ()>> {
    panic!("must not invoke transport");
}

#[tokio::test]
async fn disabled_auto_and_isolation_skip_transport() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let settings = RwLock::new(AppSettings::default());
    let service = UpdateService::new(false);
    service.preferences(path, &settings, false, false).unwrap();
    assert_eq!(
        service
            .check(path, &settings, false, || 10, |_| unreachable_fetch())
            .await,
        UpdateCheckResult::Skipped
    );
    assert!(matches!(
        service
            .check(path, &settings, true, || 10, |_| ready(Ok(Vec::new())))
            .await,
        UpdateCheckResult::UpToDate { .. }
    ));
    let isolated = UpdateService::new(true);
    assert!(!isolated.view(&settings.read().unwrap()).checks_available);
    isolated.preferences(path, &settings, true, true).unwrap();
    assert_eq!(
        isolated
            .check(path, &settings, false, || 20, |_| unreachable_fetch())
            .await,
        UpdateCheckResult::Skipped
    );
    assert!(matches!(
        isolated
            .check(path, &settings, true, || 20, |_| unreachable_fetch())
            .await,
        UpdateCheckResult::Failed { message: Some(_) }
    ));
    assert_eq!(settings::load(path).last_update_check_ts, Some(10));
}

#[tokio::test]
async fn failure_keeps_timestamp_and_only_manual_reports_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let settings = RwLock::new(AppSettings::default());
    let service = UpdateService::new(false);
    assert_eq!(
        service
            .check(path, &settings, false, || 50, |_| ready(Err(())))
            .await,
        UpdateCheckResult::Failed { message: None }
    );
    assert_eq!(
        service
            .check(path, &settings, false, || 51, |_| unreachable_fetch())
            .await,
        UpdateCheckResult::Skipped
    );
    assert!(matches!(
        service
            .check(
                path,
                &settings,
                true,
                || 52,
                |_| ready(transport::parse_response(b"{\"unexpected\": true}"))
            )
            .await,
        UpdateCheckResult::Failed { message: Some(_) }
    ));
    assert_eq!(settings.read().unwrap().last_update_check_ts, None);
    assert!(!path.join("config.json").exists());
}

#[tokio::test]
async fn ignore_is_persisted_but_manual_check_still_returns_release() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let settings = RwLock::new(AppSettings::default());
    let service = UpdateService::new(false);
    assert!(service.ignore(path, &settings, Some("bad")).is_err());
    assert_eq!(
        service
            .ignore(path, &settings, Some("v17.2.0"))
            .unwrap()
            .ignored_update_version
            .as_deref(),
        Some("17.2.0")
    );
    assert_eq!(
        settings::load(path).ignored_update_version.as_deref(),
        Some("17.2.0")
    );
    let fetch = |_| ready(Ok(items(json!([release("v17.2.0", false, false)]))));
    assert!(matches!(
        service.check(path, &settings, false, || 50, fetch).await,
        UpdateCheckResult::Available { ignored: true, .. }
    ));
    assert!(matches!(
        service.check(path, &settings, true, || 51, fetch).await,
        UpdateCheckResult::Available { ignored: false, .. }
    ));
    service.ignore(path, &settings, None).unwrap();
    assert_eq!(settings::load(path).ignored_update_version, None);
}

#[tokio::test]
async fn persisting_auto_off_cancels_inflight_transport() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let settings = RwLock::new(AppSettings::default());
    let service = UpdateService::new(false);
    let (started, can_disable) = tokio::sync::oneshot::channel();
    let check = service.check(
        path,
        &settings,
        false,
        || 50,
        |_| async {
            started.send(()).unwrap();
            pending::<Result<Vec<GitHubRelease>, ()>>().await
        },
    );
    let disable = async {
        can_disable.await.unwrap();
        service.preferences(path, &settings, false, true).unwrap();
    };
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(1), async {
        tokio::join!(check, disable)
    })
    .await
    .unwrap();
    assert_eq!(result, UpdateCheckResult::Skipped);
    let persisted = settings::load(path);
    assert!(!persisted.auto_check_updates);
    assert_eq!(persisted.last_update_check_ts, None);
}
