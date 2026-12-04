// 职责：隔离验证工具发现、原生选择持久化、拒绝执行及恢复默认。
// 输入：临时目录、仅实现固定体检参数的测试程序，无系统 FFmpeg 要求。
// 输出：校验来源、协议、版本、失败分类和未知配置保留。
use super::*;
use std::process::Command;

fn name(kind: &str) -> String {
    format!("{kind}{}", std::env::consts::EXE_SUFFIX)
}

#[test]
fn missing_and_invalid_custom_do_not_hide_behind_path() {
    let tmp = tempfile::Builder::new()
        .prefix("clipex-engine-")
        .tempdir()
        .unwrap();
    let cancel = CancelToken::new();
    let empty = inspect(
        Some(&Config::default()),
        Some(tmp.path()),
        OsStr::new(""),
        &cancel,
    );
    assert!(!empty.ready);
    assert_eq!(empty.ffmpeg.failure, Some(MediaToolFailure::Missing));
    let exe = tmp.path().join(name("ffmpeg"));
    fs::write(&exe, b"not an executable").unwrap();
    let result = resolve::resolve(
        MediaToolKind::Ffmpeg,
        Some(&exe),
        None,
        OsStr::new(""),
        &cancel,
    );
    assert_eq!(result.source, MediaEngineSource::Custom);
    assert!(matches!(
        result.failure,
        Some(MediaToolFailure::InvalidExecutable | MediaToolFailure::PermissionDenied)
    ));
}

#[test]
fn selected_tool_survives_restart_and_restores_bundled_pair() {
    let tmp = tempfile::Builder::new()
        .prefix("clipex-engine-")
        .tempdir()
        .unwrap();
    let bundled = tmp.path().join("bundled");
    let custom = tmp.path().join("custom");
    fs::create_dir(&bundled).unwrap();
    fs::create_dir(&custom).unwrap();
    let source = tmp.path().join("fixture.rs");
    fs::write(
        &source,
        r#"fn main() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_stem().unwrap().to_str().unwrap();
        if exe.with_extension("stall").exists() {
            std::thread::sleep(std::time::Duration::from_secs(12));
        }
        match std::env::args().nth(1).as_deref() {
            Some("-version") => println!("{name} version test-1.0\nconfiguration: --disable-gpl"),
            Some("-protocols") => println!("Input:\n  fd\nOutput:\n  pipe"),
            _ => std::process::exit(1),
        }
    }"#,
    )
    .unwrap();
    let exe = bundled.join(name("ffmpeg"));
    assert!(Command::new("rustc")
        .current_dir(tmp.path())
        .arg(source)
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap()
        .success());
    fs::copy(&exe, bundled.join(name("ffprobe"))).unwrap();
    let selected = custom.join(name("ffmpeg"));
    fs::copy(&exe, &selected).unwrap();
    let config = tmp.path().join("media-engine.json");
    fs::write(&config, br#"{"future_setting":42}"#).unwrap();
    let open = || MediaEngine::open(tmp.path(), Some(bundled.clone()));
    let cancel = CancelToken::new();
    let chosen = open()
        .configure(Some((MediaToolKind::Ffmpeg, selected.clone())))
        .unwrap();
    assert!(chosen.ready);
    assert_eq!(chosen.ffmpeg.source, MediaEngineSource::Custom);
    assert_eq!(chosen.ffmpeg.version.as_deref(), Some("test-1.0"));
    assert_eq!(chosen.ffmpeg.license.as_deref(), Some("LGPL-2.1-or-later"));
    let restarted = open();
    assert_eq!(
        restarted.health(&cancel, false).ffmpeg.source,
        MediaEngineSource::Custom
    );
    fs::write(selected.with_extension("stall"), b"").unwrap();
    assert_eq!(
        restarted.health(&cancel, true).ffmpeg.failure,
        Some(MediaToolFailure::TimedOut)
    );
    // The timed-out child must have released its executable before we can remove it on Windows.
    fs::remove_file(selected).unwrap();
    let broken = restarted.health(&cancel, true);
    assert_eq!(broken.ffmpeg.failure, Some(MediaToolFailure::Missing));
    assert!(restarted.tools(&cancel).ffmpeg.is_none());
    let restored = restarted.configure(None).unwrap();
    assert!(restored.ready);
    assert_eq!(restored.ffmpeg.source, MediaEngineSource::Bundled);
    assert_eq!(restored.ffprobe.source, MediaEngineSource::Bundled);
    let json: serde_json::Value = serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
    assert_eq!(json["future_setting"], 42);
}
