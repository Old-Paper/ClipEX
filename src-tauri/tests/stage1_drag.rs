// 职责：start_asset_drag 的前置校验集成测试（不发起系统拖拽）：数量、格式、去重、未入库、离线、删除、联接点。
// 输入：临时素材库中的 PNG/文本文件，以及改名断开根目录、删除原件、mklink /J 替换子目录等场景。
// 输出：确认合法请求得到去 `\\?\` 前缀且可重新解析回原件的路径，非法请求在 OLE 之前即返回对应 IpcError。
use std::fs;
use std::path::Path;

use clipex_lib::drag::{encode_drop_files, prepare_drag, MAX_DRAG_ITEMS};
use image::{ImageFormat, Rgb, RgbImage};

#[path = "support/stage1.rs"]
mod support;
use support::Library;

const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn png(path: &Path) {
    RgbImage::from_pixel(16, 16, Rgb([200, 40, 40]))
        .save_with_format(path, ImageFormat::Png)
        .unwrap();
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn drag_paths_are_plain_deduplicated_and_resolve_to_the_originals() {
    let lib = Library::new();
    png(&lib.root.join("a.png"));
    fs::create_dir(lib.root.join("子目录")).unwrap();
    png(&lib.root.join("子目录").join("镜头 b.png"));
    fs::write(lib.root.join("notes.txt"), b"plain text").unwrap();
    lib.scan(false);
    let (db, data_dir) = (&lib.state.db, &lib.state.data_dir);
    let a = lib.card("a.png").asset_id;
    let b = lib.card("镜头 b.png").asset_id;
    let txt = lib.card("notes.txt").asset_id;

    let paths = prepare_drag(db, data_dir, &ids(&[&b, &a, &b, &txt, &a])).unwrap();
    assert_eq!(paths.len(), 3, "duplicates collapse in first-seen order: {paths:?}");
    let originals = [
        lib.root.join("子目录").join("镜头 b.png"),
        lib.root.join("a.png"),
        lib.root.join("notes.txt"),
    ];
    for (plain, original) in paths.iter().zip(&originals) {
        assert!(!plain.starts_with(r"\\?\"), "verbatim prefix must be stripped: {plain}");
        assert!(Path::new(plain).is_absolute(), "{plain}");
        assert_eq!(
            fs::canonicalize(plain).unwrap(),
            fs::canonicalize(original).unwrap()
        );
    }
    // The validated list encodes into a well-formed CF_HDROP payload.
    let payload = encode_drop_files(&paths).unwrap();
    assert_eq!(&payload[16..20], &1u32.to_le_bytes(), "fWide");
    assert_eq!(&payload[payload.len() - 4..], &[0, 0, 0, 0]);
}

#[test]
fn malformed_oversized_and_unknown_requests_are_refused() {
    let lib = Library::new();
    png(&lib.root.join("a.png"));
    lib.scan(false);
    let (db, data_dir) = (&lib.state.db, &lib.state.data_dir);
    let a = lib.card("a.png").asset_id;

    assert_eq!(prepare_drag(db, data_dir, &[]).unwrap_err().code, "drag_empty");
    let too_many = vec![a.clone(); MAX_DRAG_ITEMS + 1];
    assert_eq!(prepare_drag(db, data_dir, &too_many).unwrap_err().code, "drag_too_many");
    let at_limit = vec![a.clone(); MAX_DRAG_ITEMS];
    assert_eq!(prepare_drag(db, data_dir, &at_limit).unwrap().len(), 1);

    let upper = a.to_uppercase();
    for bad in ["not-a-uuid", "", "../../Windows/notepad.exe", upper.as_str()] {
        let err = prepare_drag(db, data_dir, &ids(&[&a, bad])).unwrap_err();
        assert_eq!(err.code, "invalid_id", "{bad:?}");
    }
    // One unknown id poisons the whole request: nothing is returned for the valid one.
    let err = prepare_drag(db, data_dir, &ids(&[&a, UNKNOWN])).unwrap_err();
    assert_eq!(err.code, "asset_not_found");
    assert!(err.message.contains(UNKNOWN), "{}", err.message);
}

#[test]
fn offline_root_and_deleted_file_are_refused() {
    let lib = Library::new();
    png(&lib.root.join("a.png"));
    png(&lib.root.join("b.png"));
    lib.scan(false);
    let (db, data_dir) = (&lib.state.db, &lib.state.data_dir);
    let a = lib.card("a.png").asset_id;
    let b = lib.card("b.png").asset_id;

    // Disk unplugged / folder renamed: the indexed location still says missing = 0.
    let parked = lib.root.with_file_name("media-offline");
    fs::rename(&lib.root, &parked).unwrap();
    let err = prepare_drag(db, data_dir, &ids(&[&a])).unwrap_err();
    assert_eq!(err.code, "asset_unavailable", "{err:?}");
    fs::rename(&parked, &lib.root).unwrap();
    assert_eq!(prepare_drag(db, data_dir, &ids(&[&a, &b])).unwrap().len(), 2);

    // Deleted after indexing, before any rescan: the file is re-checked on disk.
    fs::remove_file(lib.root.join("b.png")).unwrap();
    let err = prepare_drag(db, data_dir, &ids(&[&a, &b])).unwrap_err();
    assert_eq!(err.code, "asset_unavailable", "{err:?}");
    assert!(err.message.contains(&b), "{}", err.message);

    // After a rescan the location is marked missing and the asset has no online location.
    lib.scan(false);
    let err = prepare_drag(db, data_dir, &ids(&[&b])).unwrap_err();
    assert_eq!(err.code, "asset_not_found", "{err:?}");
}

#[cfg(windows)]
#[test]
fn junction_swapped_into_the_root_is_refused() {
    let lib = Library::new();
    let sub = lib.root.join("sub");
    fs::create_dir(&sub).unwrap();
    png(&sub.join("clip.png"));
    lib.scan(false);
    let id = lib.card("clip.png").asset_id;

    // Replace the indexed directory with a junction to an outside folder holding the same name.
    let outside = lib.root.with_file_name("outside");
    fs::create_dir(&outside).unwrap();
    png(&outside.join("clip.png"));
    fs::rename(&sub, lib.root.join("sub-real")).unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&sub)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(status.status.success(), "mklink /J failed: {status:?}");

    let err = prepare_drag(&lib.state.db, &lib.state.data_dir, &ids(&[&id])).unwrap_err();
    assert_eq!(err.code, "reparse_point", "{err:?}");
    fs::remove_dir(&sub).unwrap();
}
