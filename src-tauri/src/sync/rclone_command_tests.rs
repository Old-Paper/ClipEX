// 职责：用已安装的 Rclone 验证真实 Windows Job、V0 配置与离线对象操作。
// 输入：显式指定的测试 Sidecar、独立临时目录及合成凭据。
// 输出：配置可互读、数据未覆盖及退出分类的断言；不连接云端。
use std::{env, fs, io::Read, path::PathBuf, sync::mpsc};

use super::*;
use crate::sync::{
    rclone_crypto,
    vault::{TokenRecord, TokenVault, VaultData},
};

#[test]
fn installed_rclone_rejects_wrong_config_password_promptly() {
    let Some(exe) = env::var_os("CLIPEX_TEST_RCLONE").map(PathBuf::from) else {
        return;
    };
    assert!(exe.is_absolute() && exe.is_file());
    let temp = tempfile::tempdir().unwrap();
    let mut config = Config::local_alias(temp.path(), temp.path()).unwrap();
    config.password = zeroize::Zeroizing::new("synthetic-wrong-config-password".into());
    let timeout = CancelToken::new();
    let deadline = timeout.clone();
    let (send, results) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let result = run(
            &exe,
            ["config", "dump"].into_iter().map(Into::into).collect(),
            &config,
            &ResolvedProxy::direct(),
            Output::Ignore,
            &CancelToken::new(),
            &deadline,
        );
        let _ = send.send(result);
    });
    let result = results.recv_timeout(Duration::from_secs(5));
    timeout.cancel();
    worker.join().unwrap();
    assert!(matches!(result, Ok(Err(ProviderError::RcloneExit(1)))));
    temp.close().unwrap();
}

#[test]
fn installed_rclone_v0_offline_round_trip() {
    let Some(exe) = env::var_os("CLIPEX_TEST_RCLONE").map(PathBuf::from) else {
        return; // Optional integration test: neither download nor search PATH in CI.
    };
    assert!(exe.is_absolute() && exe.is_file());
    let temp = tempfile::Builder::new()
        .prefix("ClipEX 互读 ")
        .tempdir()
        .unwrap();
    let dir = fs::canonicalize(temp.path()).unwrap();
    let remote_dir = dir.join("本地 对象");
    fs::create_dir(&remote_dir).unwrap();
    let vault = TokenVault::new(&dir);
    vault
        .save(&VaultData {
            client_secret: Some("synthetic-client-secret".into()),
            root_folder_id: Some("test-folder".into()),
            root_name: Some("Test_Backup".into()),
            tokens: Some(TokenRecord {
                client_id: "test.apps.googleusercontent.com".into(),
                client_secret: "synthetic-client-secret".into(),
                access_token: "synthetic-original-access".into(),
                refresh_token: "synthetic-original-refresh".into(),
                expires_at: 2_000_000_000,
                token_type: "Bearer".into(),
                subject: "synthetic-subject".into(),
                email: "fixture@example.invalid".into(),
                name: "测试".into(),
            }),
        })
        .unwrap();
    let config = Config::write(&dir, &vault, "test-folder").unwrap();
    let first = fs::read(&config.path).unwrap();
    assert!(first.starts_with(b"RCLONE_ENCRYPT_V0:\n"));
    assert!(!first.windows(9).any(|part| part == b"synthetic"));

    let proxy = ResolvedProxy::direct();
    let cancel = CancelToken::new();
    let operation = CancelToken::new();
    let invoke = |args, output| run(&exe, args, &config, &proxy, output, &cancel, &operation);
    let strings = |items: &[&str]| items.iter().map(OsString::from).collect();
    let json = |output| match output {
        Output::Json(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        _ => panic!("Rclone returned an unexpected output type"),
    };
    // Inspect only the local config. Do not instantiate the Drive backend.
    let dump = json(invoke(strings(&["config", "dump"]), Output::Json(Vec::new())).unwrap());
    assert_eq!(dump["clipex"]["type"], "drive");
    assert_eq!(
        dump["clipex"]["client_id"],
        "test.apps.googleusercontent.com"
    );
    assert_eq!(dump["clipex"]["client_secret"], "synthetic-client-secret");
    assert_eq!(dump["clipex"]["scope"], "drive.file");
    assert_eq!(dump["clipex"]["root_folder_id"], "test-folder");
    let original_token: serde_json::Value =
        serde_json::from_str(dump["clipex"]["token"].as_str().unwrap()).unwrap();
    assert_eq!(original_token["access_token"], "synthetic-original-access");
    assert_eq!(
        original_token["refresh_token"],
        "synthetic-original-refresh"
    );
    assert_eq!(original_token["expiry"], "2033-05-18T03:33:20Z");

    // Keep the same dedicated V0 config, but replace the Drive backend with a local alias.
    let plain = rclone_crypto::open(&first, &config.password).unwrap();
    let alias = format!("type = alias\nremote = {}\n", remote_dir.display());
    let local_ini = std::str::from_utf8(&plain)
        .unwrap()
        .replacen("type = drive\n", &alias, 1);
    let local_encrypted = rclone_crypto::seal(local_ini.as_bytes(), &config.password).unwrap();
    fs::write(&config.path, &local_encrypted).unwrap();

    let src = dir.join("合成 媒体源.png");
    let key = "clipex:prefix/对象 文件.png";
    fs::write(&src, b"1234").unwrap();
    let copy_args = || {
        let mut args = strings(&["copyto", "--immutable", "--checksum"]);
        args.extend([src.as_os_str().to_owned(), key.into()]);
        args
    };
    invoke(copy_args(), Output::Ignore).unwrap();
    invoke(copy_args(), Output::Ignore).unwrap();
    fs::write(&src, b"4321").unwrap();
    let Err(failure) = invoke(copy_args(), Output::Ignore) else {
        panic!("Rclone unexpectedly accepted an immutable conflict");
    };
    assert!(matches!(failure, ProviderError::RcloneExit(6)));
    let ipc = crate::sync::transfer::provider_error(failure);
    assert_eq!(ipc.code, "rclone_exit_no_retry");
    let wire = serde_json::to_value(ipc).unwrap();
    assert_eq!(
        wire,
        serde_json::json!({
            "code": "rclone_exit_no_retry",
            "message": "Rclone 报告不应自动重试的错误。",
        }),
    );
    assert_eq!(
        fs::read(remote_dir.join("prefix").join("对象 文件.png")).unwrap(),
        b"1234"
    );

    let ls_args = |target| strings(&["lsjson", "--recursive", "--files-only", target]);
    let listing = json(invoke(ls_args("clipex:prefix"), Output::Json(Vec::new())).unwrap());
    assert_eq!(listing.as_array().unwrap().len(), 1);
    assert_eq!(listing[0]["Path"], "对象 文件.png");
    assert_eq!(listing[0]["Size"], 4);
    assert!(matches!(
        invoke(ls_args("clipex:missing"), Output::Json(Vec::new())),
        Err(ProviderError::RcloneDirectoryMissing)
    ));
    let spool = |remaining| Output::File {
        file: tempfile::tempfile_in(&dir).unwrap(),
        remaining,
    };
    let Output::File { mut file, .. } = invoke(strings(&["cat", key]), spool(4)).unwrap() else {
        panic!("Rclone returned an unexpected output type");
    };
    use std::io::Seek;
    file.rewind().unwrap();
    let mut actual = Vec::new();
    file.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, b"1234");
    assert!(matches!(
        invoke(strings(&["cat", key]), spool(3)),
        Err(ProviderError::Integrity)
    ));

    // Make Rclone re-encrypt an updated token JSON in the local-only alias config.
    let refreshed = r#"{"access_token":"synthetic-refreshed-access","token_type":"Bearer","expiry":"2034-05-18T03:33:20Z"}"#;
    invoke(
        strings(&[
            "config",
            "update",
            "clipex",
            "token",
            refreshed,
            "--no-output",
        ]),
        Output::Ignore,
    )
    .unwrap();
    let rewritten = fs::read(&config.path).unwrap();
    assert_ne!(rewritten, local_encrypted);
    assert!(!rewritten.windows(9).any(|part| part == b"synthetic"));
    config.save_refresh(&vault).unwrap();
    let saved = vault.load().unwrap().unwrap().tokens.unwrap();
    assert_eq!(saved.access_token, "synthetic-refreshed-access");
    assert_eq!(saved.refresh_token, "synthetic-original-refresh");
    assert!(saved.expires_at > 2_000_000_000);

    drop(file);
    temp.close().unwrap();
}
