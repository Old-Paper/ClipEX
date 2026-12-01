// 职责：验证目录通知解码、过滤和 Windows 挂载监听生命周期。
// 输入：合成通知缓冲区及临时目录中的测试文件。
// 输出：有效目的路径、取消后不再投递及重挂载的回归证据。
use super::{paths::for_each_path, LiveWatch};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_ACTION_RENAMED_OLD_NAME,
};

#[test]
fn parses_only_safe_destination_events() {
    let records = [
        (FILE_ACTION_ADDED, r"子目录\新增.wav"),
        (FILE_ACTION_MODIFIED, r"edited.mp4"),
        (FILE_ACTION_RENAMED_OLD_NAME, r"renamed-from.wav"),
        (FILE_ACTION_RENAMED_NEW_NAME, r"renamed-to.wav"),
        (FILE_ACTION_REMOVED, r"deleted.wav"),
        (FILE_ACTION_ADDED, r"nested\clip.mp3.part"),
        (FILE_ACTION_ADDED, r".BF\clip.wav"),
        (FILE_ACTION_ADDED, r"$Recycle.Bin\clip.wav"),
        (FILE_ACTION_ADDED, r"nested\..\escape.wav"),
        (FILE_ACTION_ADDED, r"\absolute.wav"),
        (FILE_ACTION_ADDED, r"clip.wav:stream"),
        (FILE_ACTION_ADDED, r"sidecar.xmp"),
    ];
    let mut buffer = Vec::new();
    for (index, (action, name)) in records.iter().enumerate() {
        let utf16: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let size = (12 + utf16.len()).next_multiple_of(4);
        let next = if index + 1 == records.len() {
            0
        } else {
            size as u32
        };
        buffer.extend(next.to_le_bytes());
        buffer.extend(action.to_le_bytes());
        buffer.extend((utf16.len() as u32).to_le_bytes());
        buffer.extend(&utf16);
        buffer.resize(buffer.len() + size - 12 - utf16.len(), 0);
    }
    let mut paths = Vec::new();
    for_each_path(&buffer, |path| paths.push(path));
    assert_eq!(
        paths,
        [
            r"子目录\新增.wav",
            "edited.mp4",
            "renamed-to.wav",
            "sidecar.xmp"
        ]
        .map(PathBuf::from)
    );
    // A corrupt offset or truncated first record may not be advanced or emitted.
    buffer[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    for_each_path(&buffer, |_| panic!("accepted a record with corrupt offset"));
    for_each_path(&buffer[..13], |_| panic!("accepted a truncated record"));
}

#[test]
fn native_watch_reports_nested_and_renamed_files_and_can_remount() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    let existing = nested.join("existing.wav");
    fs::write(&existing, b"untouched before watch").unwrap();
    let (tx, rx) = mpsc::channel();
    let watch = LiveWatch::new(move |path| {
        let _ = tx.send(path);
    });
    watch.set_roots([root.to_owned(), root.to_owned()]);
    watch.set_roots([root.to_owned()]);
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    fs::write(&existing, b"modified after watch").unwrap();
    expect_path(&rx, &existing);
    let created = nested.join("片段.wav");
    fs::write(&created, b"event fixture").unwrap();
    expect_path(&rx, &created);
    let final_path = nested.join("destination.wav");
    fs::rename(&created, &final_path).unwrap();
    expect_path(&rx, &final_path);

    watch.set_roots([]);
    while rx.try_recv().is_ok() {}
    fs::write(nested.join("after-removal.wav"), b"fixture").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    watch.set_roots([root.to_owned()]);
    let remounted = nested.join("after-remount.wav");
    fs::write(&remounted, b"fixture").unwrap();
    expect_path(&rx, &remounted);
    watch.shutdown();
    while rx.try_recv().is_ok() {}
    watch.set_roots([root.to_owned()]);
    fs::write(nested.join("after-shutdown.wav"), b"fixture").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
}

fn expect_path(rx: &mpsc::Receiver<PathBuf>, expected: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let path = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if path == expected {
            break;
        }
    }
}
