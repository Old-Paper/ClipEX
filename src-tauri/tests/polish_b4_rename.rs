// 职责：覆盖真实磁盘改名、索引联动、拒绝及反向补偿。
// 输入：临时挂载库内两份不同内容的图片及可控 SQLite 失败。
// 输出：可复现的安全断言，不修改任何用户原件。
#[path = "support/stage1.rs"]
mod stage1;

use clipex_lib::folders::rename_asset;
use stage1::Library;
use std::fs;

fn library() -> Library {
    let lib = Library::new();
    fs::create_dir(lib.root.join("nested")).unwrap();
    for (name, color) in [("a.b.png", [0u8, 0, 0]), ("existing.png", [0u8, 0, 100])] {
        image::RgbImage::from_pixel(8, 8, image::Rgb(color))
            .save(lib.root.join("nested").join(name))
            .unwrap();
    }
    lib.scan(false);
    lib
}

#[test]
fn rename_keeps_uuid_bytes_directory_extension_and_case() {
    let lib = library();
    let dir = lib.root.join("nested");
    let id = lib.card("a.b.png").asset_id;
    let bytes = fs::read(dir.join("a.b.png")).unwrap();
    assert_eq!(
        rename_asset(&lib.state, &id, "a.b.png", "另一个.v2").unwrap(),
        "另一个.v2.png"
    );
    assert!(!dir.join("a.b.png").exists());
    assert_eq!(fs::read(dir.join("另一个.v2.png")).unwrap(), bytes);
    assert_eq!(lib.card("另一个.v2.png").asset_id, id);
    assert_eq!(
        rename_asset(&lib.state, &id, "另一个.v2.png", "另一个.V2").unwrap(),
        "另一个.V2.png"
    );
    assert_eq!(lib.card("另一个.V2.png").asset_id, id);
    assert!(fs::read_dir(dir)
        .unwrap()
        .any(|v| v.unwrap().file_name() == "另一个.V2.png"));
}

#[test]
fn conflicts_and_rejected_leafs_keep_both_originals() {
    let lib = library();
    let dir = lib.root.join("nested");
    let source = fs::read(dir.join("a.b.png")).unwrap();
    let target = fs::read(dir.join("existing.png")).unwrap();
    assert_ne!(source, target);
    let id = lib.card("a.b.png").asset_id;
    let rename = |expected, stem| {
        rename_asset(&lib.state, &id, expected, stem)
            .unwrap_err()
            .code
    };
    assert_eq!(rename("a.b.png", "existing"), "destination_exists");
    assert_eq!(rename("old.png", "new"), "asset_rename_stale");
    for value in [
        "", "..", "x/y", "x\\y", "C:drive", "NUL", "CON .abc", "LPT²", "x.", "x ", "x\n", "x?",
        "a*x",
    ] {
        assert_eq!(rename("a.b.png", value), "invalid_asset_name", "{value:?}");
    }
    assert_eq!(fs::read(dir.join("a.b.png")).unwrap(), source);
    assert_eq!(fs::read(dir.join("existing.png")).unwrap(), target);
    assert_eq!(lib.card("a.b.png").asset_id, id);
}

#[test]
fn failed_index_update_compensates_without_leaving_target() {
    let lib = library();
    let dir = lib.root.join("nested");
    let id = lib.card("a.b.png").asset_id;
    let bytes = fs::read(dir.join("a.b.png")).unwrap();
    lib.state.db.writer().execute(|conn| conn.execute_batch(
        "CREATE TRIGGER test_deny_rename BEFORE UPDATE OF file_name ON locations\n         BEGIN SELECT RAISE(ABORT, 'test rename rollback'); END;"
    )).unwrap();
    assert!(rename_asset(&lib.state, &id, "a.b.png", "new").is_err());
    assert!(!dir.join("new.png").exists());
    assert_eq!(fs::read(dir.join("a.b.png")).unwrap(), bytes);
    assert_eq!(lib.card("a.b.png").asset_id, id);
}
