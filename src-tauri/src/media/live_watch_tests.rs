// 职责：验证目录通知解码、过滤和 Windows 挂载监听生命周期。
// 输入：合成通知缓冲区与临时目录中的新增、删除、改名操作。
// 输出：配对和通知丢失回归证据，以及移除挂载后不再投递。
use super::{
    paths::{for_each_path, Kind},
    LiveWatch, Notice,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ACTION_ADDED as ADDED, FILE_ACTION_MODIFIED as MODIFIED, FILE_ACTION_REMOVED as REMOVED,
    FILE_ACTION_RENAMED_NEW_NAME as NEW, FILE_ACTION_RENAMED_OLD_NAME as OLD,
};

fn encode(records: &[(u32, &str)]) -> Vec<u8> {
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
    buffer
}

#[test]
fn parses_removal_and_rename_without_pairing_across_filtered_records() {
    let records = [
        (ADDED, r"子目录\新增.wav"),
        (MODIFIED, "edited.mp4"),
        (OLD, "renamed-from.wav"),
        (NEW, "renamed-to.wav"),
        (REMOVED, "deleted.wav"),
        (OLD, "old-to-hidden.wav"),
        (NEW, r".BF\clip.wav"),
        (OLD, "another-old.wav"),
        (MODIFIED, r"nested\clip.mp3.part"),
        (NEW, "new-without-old.wav"),
        (OLD, r"$Recycle.Bin\clip.wav"),
        (NEW, "new-from-hidden.wav"),
        (ADDED, r"nested\..\escape.wav"),
        (ADDED, r"\absolute.wav"),
        (ADDED, r"clip.wav:stream"),
        (ADDED, "sidecar.xmp"),
        (OLD, "last-old.wav"),
    ];
    let mut paths = Vec::new();
    for_each_path(&encode(&records), |path, old, unpaired| {
        paths.push((path, old, unpaired))
    })
    .unwrap();
    assert_eq!(
        paths,
        [
            (r"子目录\新增.wav", None),
            ("edited.mp4", None),
            ("renamed-to.wav", Some("renamed-from.wav")),
            ("deleted.wav", None),
            ("old-to-hidden.wav", None),
            ("another-old.wav", None),
            ("new-without-old.wav", None),
            ("new-from-hidden.wav", None),
            ("sidecar.xmp", None),
            ("last-old.wav", None),
        ]
        .map(|(path, old)| (
            PathBuf::from(path),
            old.map(PathBuf::from),
            match path {
                "new-without-old.wav" | "new-from-hidden.wav" => Kind::UnpairedDestination,
                "edited.mp4" => Kind::Modified,
                _ => Kind::Name,
            }
        ))
    );
}

#[test]
fn malformed_completion_signals_loss() {
    let normal = encode(&[(ADDED, "good.wav"), (MODIFIED, "another.wav")]);
    let mut offset = normal.clone();
    offset[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut final_offset = normal.clone();
    final_offset[..4].copy_from_slice(&0u32.to_le_bytes());
    let mut action = normal.clone();
    action[4..8].copy_from_slice(&99u32.to_le_bytes());
    for corrupt in [&[][..], &offset, &normal[..13], &final_offset, &action] {
        assert!(for_each_path(corrupt, |_, _, _| panic!(
            "accepted an invalid first record"
        ))
        .is_err());
    }
    let mut valid_before_loss = Vec::new();
    assert!(
        for_each_path(&normal[..normal.len() - 4], |path, _, _| valid_before_loss
            .push(path))
        .is_err()
    );
    assert_eq!(valid_before_loss, [PathBuf::from("good.wav")]);
}

#[test]
fn native_watch_reports_nested_names_removal_and_rename_and_can_remount() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    let existing = nested.join("existing.wav");
    fs::write(&existing, b"untouched before watch").unwrap();
    let (tx, rx) = mpsc::channel();
    let watch = LiveWatch::new(move |notice| {
        let _ = tx.send(notice);
    });
    watch.set_roots([root.to_owned(), root.to_owned()]);
    watch.set_roots([root.to_owned()]);
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    fs::write(&existing, b"modified after watch").unwrap();
    expect_path(&rx, root, &existing);
    let created = nested.join("片段.wav");
    fs::write(&created, b"event fixture").unwrap();
    expect_path(&rx, root, &created);
    let final_path = nested.join("destination.wav");
    fs::rename(&created, &final_path).unwrap();
    expect_path(&rx, root, &final_path);
    let moved_dir = root.join("directory-name");
    fs::rename(&nested, &moved_dir).unwrap();
    expect_path(&rx, root, &moved_dir);
    while rx.try_recv().is_ok() {}
    let moved_file = moved_dir.join("destination.wav");
    fs::remove_file(&moved_file).unwrap();
    expect_path(&rx, root, &moved_file);

    watch.set_roots([]);
    while rx.try_recv().is_ok() {}
    fs::write(moved_dir.join("after-removal.wav"), b"fixture").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    watch.set_roots([root.to_owned()]);
    let remounted = moved_dir.join("after-remount.wav");
    fs::write(&remounted, b"fixture").unwrap();
    expect_path(&rx, root, &remounted);
    watch.shutdown();
    while rx.try_recv().is_ok() {}
    watch.set_roots([root.to_owned()]);
    fs::write(moved_dir.join("after-shutdown.wav"), b"fixture").unwrap();
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
}

fn expect_path(rx: &mpsc::Receiver<Notice>, expected_root: &Path, expected_path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let notice = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if let Notice::Path { root, path, .. } = notice {
            assert_eq!(root, expected_root);
            if path == expected_path {
                break;
            }
        }
    }
}
