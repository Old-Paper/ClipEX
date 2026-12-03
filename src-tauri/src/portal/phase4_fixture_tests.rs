// 职责：检查离线夹具只交付固定资源并拒绝旧握手和损坏输入。
// 输入：全新的临时目录、合成 marker 和极小字节样本。
// 输出：精确路径、导航上下文、内容限制和目标隔离的断言。
use super::*;

fn prepare() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("FixtureLibrary/Saved")).unwrap();
    fs::write(root.join("phase4-fixture.marker"), MARKER).unwrap();
    fs::write(root.join("phase4-chime.mp3"), b"sound").unwrap();
    fs::write(root.join("phase4-pin.jpg"), b"image").unwrap();
    temp
}

#[test]
fn exact_documents_and_media_only_and_no_reuse() {
    let temp = prepare();
    let root = || PinnedDir::existing(temp.path()).unwrap();
    let fixture = Phase4Fixture::read(root()).unwrap();
    assert!(fixture.allows_target(&temp.path().join("FixtureLibrary/Saved").canonicalize().unwrap()));
    assert!(!fixture.allows_target(temp.path()));
    for url in [SOUND_PAGE, PIN_PAGE] {
        assert!(fixture.response(url, true).unwrap().0.starts_with("text/html"));
        assert!(fixture.response(url, false).is_none());
    }
    for url in [SOUND, PIN_THUMB, PIN_ORIGINAL] {
        assert!(fixture.response(url, true).is_none());
        assert!(fixture.media(url).is_some());
        assert!(fixture.media(&format!("{url}?q=private")).is_none());
    }
    assert!(fixture.media("http://127.0.0.1/").is_none());
    assert!(Phase4Fixture::read(root()).is_err());
}

#[test]
fn marker_and_payload_size_are_required_before_handshake() {
    let temp = prepare();
    let root = || PinnedDir::existing(temp.path()).unwrap();
    fs::write(temp.path().join("phase4-fixture.marker"), b"wrong").unwrap();
    assert!(Phase4Fixture::read(root()).is_err());
    fs::write(temp.path().join("phase4-fixture.marker"), MARKER).unwrap();
    let file = fs::File::create(temp.path().join("phase4-chime.mp3")).unwrap();
    file.set_len(MAX_SAMPLE + 1).unwrap();
    drop(file);
    assert!(Phase4Fixture::read(root()).is_err());
    assert!(!temp.path().join("phase4-fixture.ready").exists());
}
