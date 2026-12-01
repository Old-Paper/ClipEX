// 职责：离线验收 Rclone 调度的 Windows Job 与媒体边界。
// 输入：独立测试目录、伪 Rclone 子进程及取消信号。
// 输出：参数、凭据清除、进程回收及媒体非破坏性证明。
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod win {
    use std::{
        fs,
        path::Path,
        process::Command,
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    };

    use clipex_lib::{
        cancel::CancelToken,
        sync::{
            provider::{ProviderError, StorageProvider},
            proxy::ResolvedProxy,
            rclone::RcloneStorageProvider,
            rclone_transfer::ExchangePair,
            vault::{TokenRecord, TokenVault, VaultData},
        },
    };

    const LIB: &str = "e6306512-075d-4dc5-901c-bb9382f80726";
    const ASSET: &str = "7ceca262-2d2e-4b3c-bcff-fceadc764a98";
    const PAIR: &str = "4b2a063e-3ea5-4375-a55e-4e0d50f3ac7e";

    pub fn main() {
        let args: Vec<_> = std::env::args().collect();
        if args.get(1).is_some_and(|arg| arg == "--config") {
            return sidecar(&args);
        }
        if args.get(1).is_some_and(|arg| arg == "--fixture-child") {
            fs::write(&args[2], std::process::id().to_string()).unwrap();
            loop {
                thread::sleep(Duration::from_secs(1));
            }
        }
        if args.get(1).is_some_and(|arg| arg == "--packaged-sidecar") {
            return packaged_sidecar(Path::new(&args[2]));
        }
        discovery_argv_and_job();
        println!("stage3_sync_engine: offline Job scenario passed");
    }

    fn packaged_sidecar(resources: &Path) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        assert!(matches!(
            RcloneStorageProvider::find_executable(None, &path),
            Err(ProviderError::RcloneMissing)
        ));
        let exe = RcloneStorageProvider::find_executable(Some(&resources.join("sidecar")), &path)
            .unwrap();
        assert!(exe.ends_with("sidecar/rclone.exe"));
        let output = Command::new(exe).arg("version").output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        let stdout = String::from_utf8(output.stdout).unwrap();
        let version = stdout.lines().next().unwrap();
        assert!(version.starts_with("rclone v"));
        println!("sidecar/rclone.exe: {version}; exit 0");
    }

    fn sidecar(args: &[String]) {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS,
        };
        let exe = std::env::current_exe().unwrap();
        let fixtures = exe.parent().unwrap();
        let encoded = fs::read(&args[2]).unwrap();
        let protected = !String::from_utf8_lossy(&encoded).contains("fixture-access")
            && String::from_utf8_lossy(&encoded).contains("RCLONE_ENCRYPT_V0");
        let proxied = std::env::var("HTTPS_PROXY").as_deref() == Ok("http://127.0.0.1:5777")
            && std::env::var("HTTP_PROXY").as_deref() == Ok("http://127.0.0.1:5777")
            && std::env::var("NO_PROXY").as_deref() == Ok("localhost,127.0.0.0/8,::1")
            && std::env::var_os("ALL_PROXY").is_none();
        let pass = std::env::var("RCLONE_CONFIG_PASS").is_ok_and(|s| !s.is_empty());
        // SAFETY: the pseudo-handle describes this process.
        let low = unsafe { GetPriorityClass(GetCurrentProcess()) } == BELOW_NORMAL_PRIORITY_CLASS;
        fs::write(
            fixtures.join("call.json"),
            serde_json::to_vec(&(args, protected, proxied, pass, low)).unwrap(),
        )
        .unwrap();
        if fixtures.join("block").exists() {
            let mut descendant = Command::new(&exe)
                .arg("--fixture-child")
                .arg(fixtures.join("descendant.pid"))
                .spawn()
                .unwrap();
            fs::write(fixtures.join("root.pid"), std::process::id().to_string()).unwrap();
            descendant.wait().unwrap();
        } else if args.iter().any(|arg| arg == "lsjson") {
            print!(r#"[{{"Path":"snapshot.commit","Size":42,"ModTime":"2025-03-04T00:00:00Z"}}]"#);
        } else if args.iter().any(|arg| arg == "cat") {
            print!("0123456789");
        }
    }

    fn discovery_argv_and_job() {
        let temp = tempfile::tempdir().unwrap();
        let sidecar_dir = temp.path().join("sidecar");
        let path_dir = temp.path().join("fallback");
        let private = temp.path().join("private");
        for dir in [&sidecar_dir, &path_dir, &private] {
            fs::create_dir(dir).unwrap();
        }
        let exe = std::env::current_exe().unwrap();
        for dir in [&sidecar_dir, &path_dir] {
            fs::copy(&exe, dir.join("rclone.exe")).unwrap();
        }
        let fallback = std::env::join_paths([&path_dir]).unwrap();
        let find = |sidecar| RcloneStorageProvider::find_executable(sidecar, &fallback).unwrap();
        assert!(find(Some(&sidecar_dir)).ends_with("sidecar/rclone.exe"));
        assert!(RcloneStorageProvider::find_executable(Some(&sidecar_dir), "".as_ref())
            .unwrap()
            .ends_with("sidecar/rclone.exe"));
        assert!(matches!(
            RcloneStorageProvider::find_executable(None, "".as_ref()),
            Err(ProviderError::RcloneMissing)
        ));
        assert!(find(None).ends_with("fallback/rclone.exe"));
        assert!(matches!(
            RcloneStorageProvider::find_executable(Some(&private), "relative".as_ref()),
            Err(ProviderError::RcloneMissing)
        ));
        let vault = Arc::new(TokenVault::new(&private));
        vault
            .save(&VaultData {
                client_secret: Some("fixture-secret".into()),
                root_name: Some("ClipEX_Backup".into()),
                root_folder_id: Some("fixture-folder".into()),
                tokens: Some(TokenRecord {
                    client_id: "fixture-client".into(),
                    client_secret: "fixture-secret".into(),
                    access_token: "fixture-access".into(),
                    refresh_token: "fixture-refresh".into(),
                    expires_at: 1_900_000_000,
                    token_type: "Bearer".into(),
                    subject: "fixture-user".into(),
                    email: "fixture@example.invalid".into(),
                    name: "Fixture".into(),
                }),
            })
            .unwrap();
        let provider = Arc::new(
            RcloneStorageProvider::discover(
                Some(&sidecar_dir),
                &private,
                vault,
                Arc::new(Mutex::new(())),
                ResolvedProxy::manual("http://127.0.0.1:5777").unwrap(),
                "fixture-folder",
            )
            .unwrap(),
        );
        let cancel = CancelToken::new();
        assert!(matches!(
            provider.read_object("a/../b", &cancel),
            Err(ProviderError::InvalidPath)
        ));
        assert!(!sidecar_dir.join("call.json").exists());
        let prefix = format!("_ClipEX_Meta/{LIB}/metadata/{ASSET}");
        let list = provider.list_objects(&prefix, &cancel).unwrap();
        assert_eq!(list[0].key, format!("{prefix}/snapshot.commit"));
        assert_eq!(list[0].size_bytes, 42);
        assert_eq!(list[0].modified_ms, Some(1_741_046_400_000));
        let (args, protected, proxied, pass, low) = read_call(&sidecar_dir);
        assert!(protected && proxied && pass && low);
        for switch in ["--use-json-log", "--recursive", "--files-only", "lsjson"] {
            assert!(args.iter().any(|arg| arg == switch));
        }
        assert!(args.windows(2).any(|a| a == ["--buffer-size", "16M"]));
        assert!(args.windows(2).any(|a| a == ["--transfers", "1"]));
        assert!(args.windows(2).any(|a| a == ["--checkers", "1"]));
        assert!(!args
            .iter()
            .any(|arg| arg.contains("fixture-secret") || arg.contains("fixture-access")));
        assert!(!Path::new(&args[2]).exists());
        assert!(matches!(
            provider.read_object_bounded(&list[0].key, 9, &cancel),
            Err(ProviderError::Integrity)
        ));
        assert!(!Path::new(&read_call(&sidecar_dir).0[2]).exists());
        let staged_name = format!("{ASSET}.commit");
        let staged = private.join(&staged_name);
        fs::write(&staged, b"snapshot commit").unwrap();
        let uploaded = provider
            .upload_object(&staged, &format!("{prefix}/{staged_name}"), &cancel)
            .unwrap();
        assert_eq!(uploaded.size_bytes, 15);
        let (args, ..) = read_call(&sidecar_dir);
        assert!(args.iter().any(|arg| arg == "copyto"));
        assert!(args.iter().any(|arg| arg == "--immutable"));
        assert!(args.iter().any(|arg| arg == "--checksum"));
        let pair_path = temp.path().join("exchange");
        fs::create_dir(&pair_path).unwrap();
        let pair = ExchangePair {
            id: PAIR.into(),
            directory: pair_path,
        };
        assert!(matches!(
            provider.bisync(&private, LIB, &pair, &[], &cancel),
            Err(ProviderError::BisyncReview)
        ));
        use sha2::{Digest, Sha256};
        let digest = format!("{:x}", Sha256::digest(b"fixture-folder"));
        let work = private
            .join("rclone")
            .join(format!("bisync-{LIB}-{PAIR}-{}", &digest[..16]));
        fs::write(work.join("example.path1.lst"), b"state").unwrap();
        fs::write(work.join("example.path2.lst"), b"state").unwrap();
        provider.bisync(&private, LIB, &pair, &[], &cancel).unwrap();
        let (args, ..) = read_call(&sidecar_dir);
        assert!(args.iter().any(|arg| arg == "bisync"));
        assert!(args.windows(2).any(|a| a == ["--conflict-resolve", "none"]));
        assert!(args.windows(2).any(|a| a == ["--conflict-loser", "num"]));
        assert!(!args.iter().any(|arg| arg.starts_with("--resync")));
        fs::write(sidecar_dir.join("block"), b"").unwrap();
        let worker = {
            let provider = provider.clone();
            let cancel = cancel.clone();
            thread::spawn(move || provider.list_objects(&prefix, &cancel))
        };
        let root = open_fixture_process(&sidecar_dir.join("root.pid"));
        let descendant = open_fixture_process(&sidecar_dir.join("descendant.pid"));
        let (args, ..) = read_call(&sidecar_dir);
        assert!(Path::new(&args[2]).exists());
        cancel.cancel();
        assert!(matches!(
            worker.join().unwrap(),
            Err(ProviderError::Cancelled)
        ));
        assert!(!Path::new(&args[2]).exists());
        wait_fixture_exit(root);
        wait_fixture_exit(descendant);
    }

    fn read_call(dir: &Path) -> (Vec<String>, bool, bool, bool, bool) {
        serde_json::from_slice(&fs::read(dir.join("call.json")).unwrap()).unwrap()
    }

    fn open_fixture_process(pid_file: &Path) -> std::os::windows::io::OwnedHandle {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        let start = Instant::now();
        loop {
            if let Ok(text) = fs::read_to_string(pid_file) {
                if let Ok(pid) = text.parse::<u32>() {
                    // SAFETY: the PID comes from our child fixture; no inherited handle.
                    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
                    assert!(!handle.is_null());
                    return unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(handle) };
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "fixture did not start"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_fixture_exit(process: std::os::windows::io::OwnedHandle) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject,
        };
        // SAFETY: handle is owned and valid.
        assert_eq!(
            unsafe { WaitForSingleObject(process.as_raw_handle(), 5_000) },
            WAIT_OBJECT_0
        );
    }
}

#[cfg(windows)]
fn main() {
    win::main();
}
