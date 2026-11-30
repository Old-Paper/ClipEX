// 职责：回归验证 open_asset_external 只对在线、已入库的媒体素材放行。
// 输入：临时素材库中的 PNG、可执行文件、文本及离线/删除场景。
// 输出：确认未入库、畸形、非媒体、离线与已删除项在调用系统 Shell 之前即被拒绝。
use std::fs;

use clipex_lib::external::{external_open_target, open_asset_external};
use image::{ImageFormat, Rgb, RgbImage};

#[path = "support/stage1.rs"]
mod support;
use support::Library;

const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

#[test]
fn external_open_requires_an_online_indexed_media_asset() {
    let lib = Library::new();
    let png = lib.root.join("clip.png");
    RgbImage::from_pixel(32, 16, Rgb([10, 20, 30]))
        .save_with_format(&png, ImageFormat::Png)
        .unwrap();
    fs::write(lib.root.join("tool.exe"), b"MZ not a real program").unwrap();
    fs::write(lib.root.join("notes.txt"), b"plain text").unwrap();
    lib.scan(false);
    let (db, data_dir) = (&lib.state.db, &lib.state.data_dir);

    let image = lib.card("clip.png");
    let target = external_open_target(db, data_dir, &image.asset_id).unwrap();
    assert_eq!(
        fs::canonicalize(&target).unwrap(),
        fs::canonicalize(&png).unwrap()
    );

    // Non-media entries never reach ShellExecuteW, even through the public command entry.
    for name in ["tool.exe", "notes.txt"] {
        let id = lib.card(name).asset_id;
        let err = external_open_target(db, data_dir, &id).unwrap_err();
        assert_eq!(err.code, "unsupported_type", "{name}");
        let err = open_asset_external(db, data_dir, &id).unwrap_err();
        assert_eq!(err.code, "unsupported_type", "{name}");
    }

    // Never indexed or malformed identifiers.
    let err = open_asset_external(db, data_dir, UNKNOWN).unwrap_err();
    assert_eq!(err.code, "asset_not_found");
    for bad in ["not-a-uuid", "../../Windows/notepad.exe", "", UNKNOWN.to_uppercase().as_str()] {
        assert!(open_asset_external(db, data_dir, bad).is_err(), "{bad:?}");
    }

    // Offline root: the indexed location remains but must not be opened.
    let parked = lib.root.with_file_name("media-offline");
    fs::rename(&lib.root, &parked).unwrap();
    assert!(external_open_target(db, data_dir, &image.asset_id).is_err());
    assert!(open_asset_external(db, data_dir, &image.asset_id).is_err());
    fs::rename(&parked, &lib.root).unwrap();
    assert!(external_open_target(db, data_dir, &image.asset_id).is_ok());

    // Deleted after indexing (no rescan yet): resolution re-checks the file on disk.
    fs::remove_file(&png).unwrap();
    assert!(open_asset_external(db, data_dir, &image.asset_id).is_err());
}
