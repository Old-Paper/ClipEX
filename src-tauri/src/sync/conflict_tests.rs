// 职责：复现媒体冲突身份、路径防护与常规双端收敛。
// 输入：无 OAuth 的本机 Rclone 或进程独占的临时目录。
// 输出：未触碰真实交换端的回归证据。
use super::*;

#[test]
fn recognizes_only_numbered_exact_side_suffixes() {
    assert_eq!(
        candidate("dir/片段.clipex-conflict-local1.WAV"),
        Some((true, "dir/片段.WAV".into()))
    );
    assert_eq!(
        candidate("clip.clipex-conflict-remote20.mp4"),
        Some((false, "clip.mp4".into()))
    );
    for bad in [
        "../clip.clipex-conflict-local1.wav",
        "clip.clipex-conflict-local01.wav",
        "clip.clipex-conflict-local0.wav",
        "clip.clipex-conflict-local.wav",
        "clip.clipex-conflict-local123-extra.wav",
        "clip.clipex-conflict-local1.txt",
        "clip.clipex-conflict-local1.wav:secret",
        "NUL.clipex-conflict-remote1.wav",
    ] {
        assert_eq!(candidate(bad), None, "{bad}");
    }
}

#[test]
fn disk_rejects_hardlink_and_different_target() {
    let temp = tempfile::Builder::new()
        .prefix("clipex-conflict-disk-")
        .tempdir()
        .unwrap();
    let cancel = CancelToken::new();
    fs::write(temp.path().join("source.wav"), "source").unwrap();
    fs::write(temp.path().join("destination.wav"), "unrelated").unwrap();
    let source = disk::target(temp.path(), "source.wav", false).unwrap();
    let destination = disk::target(temp.path(), "destination.wav", false).unwrap();
    let expected = source.hash(&cancel).unwrap().unwrap();
    assert!(destination.publish(&source, &expected, &cancel).is_err());
    assert_eq!(fs::read(destination.path).unwrap(), b"unrelated");
    fs::hard_link(&source.path, temp.path().join("alias.wav")).unwrap();
    assert!(source.retire(&expected, &cancel).is_err());
    assert!(source.path.exists());
}

#[test]
fn prior_names_only_allow_exact_requested_changes() {
    use crate::sync::rclone::conflict_remote::Entry;
    let entry = |size, hash: &str| Entry {
        size,
        md5: Some(hash.repeat(32)),
    };
    let before = baseline::Inventory::from([
        ("keep.wav".into(), entry(10, "a")),
        ("retire.wav".into(), entry(5, "b")),
    ]);
    let after = baseline::Inventory::from([("keep.wav".into(), entry(10, "a"))]);
    let modified_same_size = baseline::Inventory::from([("keep.wav".into(), entry(10, "c"))]);
    assert!(!baseline::matches(
        &modified_same_size,
        &before,
        &["retire.wav"]
    ));
    assert!(!baseline::matches(&before, &after, &[]));
    assert!(baseline::matches(&before, &after, &["retire.wav"]));
    assert!(!baseline::matches(
        &before,
        &baseline::Inventory::new(),
        &["retire.wav"]
    ));
}
