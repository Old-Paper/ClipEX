// 职责：离线确认素材网不会扩大主窗权限或通过重解析点写出挂载根。
// 输入：真实能力/CSP 配置、临时目录与 Windows junction。
// 输出：命令允许列表、隔离和路径拒绝断言。
use serde_json::{json, Value};

#[test]
fn portal_commands_are_only_allowed_locally_for_main() {
    let capability: Value =
        serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
    assert_eq!(capability["webviews"], json!(["main"]));
    assert!(capability.get("remote").is_none());
    assert!(capability.get("windows").is_none());
    assert_ne!(capability["local"], json!(false));
    let actual = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| p.starts_with("allow-portal-"))
        .collect::<std::collections::BTreeSet<_>>();
    let expected = [
        "allow-portal-sites",
        "allow-portal-validate-site",
        "allow-portal-state",
        "allow-portal-activate",
        "allow-portal-resize",
        "allow-portal-navigate",
        "allow-portal-tab-new",
        "allow-portal-tab-go",
        "allow-portal-tab-suspend-background",
        "allow-portal-direct-download",
        "allow-portal-sleep",
        "allow-portal-forget",
        "allow-portal-settings",
        "allow-portal-archive",
        "allow-portal-archive-all",
        "allow-portal-sniffer-view",
        "allow-portal-sniffer-clear",
        "allow-portal-sniffer-download",
        "allow-portal-sniffer-preview",
        "allow-portal-sniffer-quick-target",
        "allow-portal-inbox-counts",
        "allow-portal-directory-memory",
        "allow-portal-clear-directory-memory",
        "allow-portal-set-default-directory",
        "allow-portal-discard",
        "allow-portal-open-youtube",
    ]
    .into_iter()
    .collect();
    assert_eq!(actual, expected);
    let permissions = capability["permissions"].as_array().unwrap();
    for retained in [
        "allow-move-assets-recorded",
        "allow-replay-asset-moves",
        "allow-edit-assets-recorded",
        "allow-replay-asset-edits",
    ] {
        assert!(permissions.iter().any(|p| p == retained), "missing {retained}");
    }
    for retired in [
        "allow-move-uncategorized-assets",
        "allow-move-assets-to-subfolder",
        "allow-set-asset-rating",
        "allow-set-asset-tags",
        "allow-batch-update-tags",
    ] {
        assert!(!permissions.iter().any(|p| p == retired), "retired {retired}");
    }
    let config: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let security = &config["app"]["security"];
    assert_eq!(
        security["csp"],
        concat!(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; ",
            "img-src 'self' data: blob: asset: http://asset.localhost http://127.0.0.1:*; ",
            "media-src 'self' blob: asset: http://asset.localhost http://127.0.0.1:*; ",
            "connect-src ipc: http://ipc.localhost"
        )
    );
    assert_eq!(
        security["assetProtocol"]["scope"]["allow"],
        json!(["$APPLOCALDATA/thumbs/**"])
    );
    assert_eq!(config["app"]["windows"][0]["label"], "main");
    assert_eq!(config["app"]["windows"].as_array().unwrap().len(), 1);
}

#[test]
fn bogus_or_oversized_certificate_never_enters_queue() {
    use super::{download, stage, FilingService, Library, CERT, URL};

    let lib = Library::new();
    let mut filing = FilingService::default();
    let large = format!("{CERT}{}", "é".repeat(131_072));
    for (input, code) in [
        (
            b"fake header\nSound Effect ID: 248192".as_slice(),
            "portal_invalid_certificate",
        ),
        (b"\xff", "portal_certificate_utf8"),
        (large.as_bytes(), "portal_certificate_too_large"),
    ] {
        let path = stage(&lib, "certificate", input);
        let err = filing
            .ingest(&lib.state, download("certificate.txt", URL, path.clone()))
            .unwrap_err();
        assert_eq!(err.code, code);
        assert!(!path.exists());
        assert!(filing.views().is_empty());
    }
}

#[cfg(windows)]
#[test]
fn junction_target_is_rejected_without_writing_outside_root() {
    use super::{enqueue, request, stage, FilingService, Library};
    use std::{fs, process::Command};

    let lib = Library::new();
    let outside = lib.root.with_file_name("outside");
    let linked = lib.root.join("linked");
    fs::create_dir(&outside).unwrap();
    let status = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&linked)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(status.status.success(), "mklink /J failed: {status:?}");
    let mut filing = FilingService::default();
    let source = stage(&lib, "junction-media", b"test archive");
    enqueue(&mut filing, &lib, source.clone());
    let mut req = request(&filing, &lib);
    req.destination.rel_dir = "linked".into();
    let result = filing.archive(&lib.state, req);
    fs::remove_dir(&linked).unwrap();
    assert_eq!(result.unwrap_err().code, "portal_invalid_target");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    assert!(source.exists());
}
