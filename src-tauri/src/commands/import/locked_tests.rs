// 职责：验证独占的外部来源须重新选择、同批其他来源仍正常导入。
// 输入：临时数据库、临时普通文件和 Windows 独占句柄。
// 输出：互斥计数、中文提示、只复制已批准且可读文件的断言。
use super::*;
use std::{fs, os::windows::fs::OpenOptionsExt};

struct Scope;
impl DirectoryAllower for Scope {
    fn allow_recursive(&self, _: &Path) -> Result<(), IpcError> {
        Ok(())
    }
}

#[test]
fn exclusive_source_needs_reselection_without_blocking_others() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let private = base.join("private");
    let target = base.join("library");
    fs::create_dir_all(private.join("thumbs")).unwrap();
    fs::create_dir(&target).unwrap();
    let state = AppState::open(private, None).unwrap();
    state.db.add_root(&target, &state.data_dir).unwrap();
    let busy = base.join("busy.png");
    let ready = base.join("ready.png");
    fs::write(&busy, b"busy").unwrap();
    fs::write(&ready, b"ready").unwrap();
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&busy)
        .unwrap();
    let paths = [
        busy.to_str().unwrap().to_owned(),
        ready.to_str().unwrap().to_owned(),
    ];
    let result = import(&state, &Scope, &paths, target.to_str()).unwrap();
    assert_eq!(
        (
            result.copied,
            result.locked_sources,
            result.skipped,
            result.in_place
        ),
        (1, 1, 0, 0)
    );
    assert!(result
        .warnings
        .iter()
        .any(|w| w.contains("busy.png") && w.contains("重新选择")));
    assert!(result
        .warnings
        .iter()
        .all(|w| !w.contains(base.to_str().unwrap())));
    assert!(!target.join("busy.png").exists());
    assert_eq!(fs::read(target.join("ready.png")).unwrap(), b"ready");
    drop(lock);
    fs::write(&busy, b"replacement").unwrap();
    assert!(!target.join("busy.png").exists());
}

#[test]
fn shared_source_rejects_replaced_leaf_before_copy() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let first = base.join("clip.mov");
    let private = base.join("private");
    fs::create_dir(&private).unwrap();
    fs::write(&first, b"one").unwrap();
    let checked = CheckedPath::open_source(&first, &private).unwrap();
    fs::rename(&first, base.join("prior.mov")).unwrap();
    fs::write(&first, b"two").unwrap();
    assert!(checked.open_source_file().is_err());
}
