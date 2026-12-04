// 职责：离线验证物理文件夹、持久排序与回收变更后的精确索引。
// 输入：临时挂载根、实际磁盘文件、SQLite 与本地顺序配置。
// 输出：空目录、前缀边界、身份保留、冲突和无覆盖约束的断言。
#[path = "support/stage1.rs"]
mod stage1;

use std::fs;

use clipex_lib::{folders::*, models::TrashKind, state::AppState};
use stage1::Library;

fn write(lib: &Library, rel: &str, body: &[u8]) {
    let path = lib.root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn names(state: &AppState, root: &str) -> Vec<String> {
    list_folders(state, Some(root.into()))
        .unwrap()
        .into_iter()
        .map(|n| n.rel_dir)
        .collect()
}

#[test]
fn physical_folders_include_empty_children_and_count_indexed_descendants() {
    let lib = Library::new();
    write(&lib, "Clip/direct.txt", b"direct");
    write(&lib, "Clip/Sub/deep.txt", b"deep");
    write(&lib, "Clip/Empty/missing.txt", b"deleted");
    write(&lib, "ClipExtra/other.txt", b"not a descendant");
    write(&lib, ".clipex_trash/fake/do-not-index.txt", b"vault data");
    assert_eq!(lib.scan(false).indexed, 4);
    fs::remove_file(lib.root.join("Clip/Empty/missing.txt")).unwrap();
    assert_eq!(lib.scan(false).marked_missing, 1);
    fs::create_dir(lib.root.join("NeverIndexed")).unwrap();
    let rows = list_folders(&lib.state, Some(lib.root_id.clone())).unwrap();
    let rows = rows
        .into_iter()
        .map(|n| {
            (
                n.rel_dir,
                n.direct_count,
                n.total_count,
                n.modified_at.is_some(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        [
            ("Clip".into(), 1, 2, true),
            ("Clip/Empty".into(), 0, 0, true),
            ("Clip/Sub".into(), 1, 1, true),
            ("ClipExtra".into(), 1, 1, true),
            ("NeverIndexed".into(), 0, 0, true)
        ]
    );
}

#[test]
fn order_is_local_persistent_and_follows_subtree_rename_move_and_restore() {
    let lib = Library::new();
    let (s, id) = (&lib.state, &lib.root_id);
    for path in ["Target/X", "A/A1", "A/A2", "B"] {
        fs::create_dir_all(lib.root.join(path)).unwrap();
    }
    reorder_folder(s, id, "B", "A", false).unwrap();
    reorder_folder(s, id, "A/A2", "A/A1", false).unwrap();
    rename_folder(s, id, "A", "C").unwrap();
    move_folder(s, id, "C", "Target", Some("Target/X")).unwrap();
    assert_eq!(
        names(s, id),
        [
            "B",
            "Target",
            "Target/C",
            "Target/C/A2",
            "Target/C/A1",
            "Target/X"
        ]
    );
    trash_folder(s, id, "Target/C").unwrap();
    let entry = list_trash(s).unwrap().remove(0);
    assert_eq!(entry.kind, TrashKind::Folder);
    assert_eq!(entry.asset_count, 0);
    assert_eq!(
        restore_trash(s, id, &entry.trash_id).unwrap().rel_path,
        "Target/C"
    );
    let reopened = AppState::open(s.data_dir.clone(), None).unwrap();
    assert_eq!(
        names(&reopened, id),
        [
            "B",
            "Target",
            "Target/C",
            "Target/C/A2",
            "Target/C/A1",
            "Target/X"
        ]
    );
}

#[test]
fn folder_and_asset_recycle_preserve_identity_notes_rating_and_bytes() {
    let lib = Library::new();
    let (s, id) = (&lib.state, &lib.root_id);
    write(&lib, "Old/Sub/original.txt", b"same bytes");
    assert_eq!(lib.scan(false).indexed, 1);
    let asset = lib.card("original.txt").asset_id;
    s.db.upsert_note(&asset, "handwritten".into(), None, &s.device_id)
        .unwrap();
    s.db.set_asset_rating(vec![asset.clone()], 4, &s.device_id)
        .unwrap();
    assert_eq!(rename_folder(s, id, "Old", "New").unwrap().rel_path, "New");
    create_folder(s, id, "", "Parent").unwrap();
    assert_eq!(
        move_folder(s, id, "New", "Parent", None).unwrap().rel_path,
        "Parent/New"
    );
    assert_eq!(lib.card("original.txt").asset_id, asset);
    assert_eq!(lib.scan(true).indexed, 1);
    assert_eq!(trash_folder(s, id, "Parent/New").unwrap().affected, 1);
    assert_eq!(lib.page(Some(id), None, 0, 20).total, 0);
    write(&lib, "Parent/New/duplicate.txt", b"same bytes");
    lib.scan(false);
    assert_ne!(lib.card("duplicate.txt").asset_id, asset);
    let entry = list_trash(s).unwrap().remove(0);
    assert_eq!(entry.asset_count, 1);
    assert_eq!(
        restore_trash(s, id, &entry.trash_id).unwrap().rel_path,
        "Parent/New (1)"
    );
    assert_eq!(
        fs::read(lib.root.join("Parent/New (1)/Sub/original.txt")).unwrap(),
        b"same bytes"
    );
    assert_eq!(
        fs::read(lib.root.join("Parent/New/duplicate.txt")).unwrap(),
        b"same bytes"
    );
    let done = trash_assets(s, vec![asset.clone(), asset.clone()]).unwrap();
    assert_eq!(done.affected, 1);
    let entry = list_trash(s).unwrap().remove(0);
    assert_eq!(entry.kind, TrashKind::Asset);
    write(&lib, "Parent/New (1)/Sub/original.txt", b"do not overwrite");
    assert_eq!(
        restore_trash(s, id, &entry.trash_id).unwrap().rel_path,
        "Parent/New (1)/Sub/original (1).txt"
    );
    lib.scan(true);
    let restored = lib.card("original (1).txt");
    assert_eq!(restored.asset_id, asset);
    assert_eq!(restored.rating, 4);
    assert_eq!(
        s.db.get_asset_detail(&asset).unwrap().note_body,
        "handwritten"
    );
    assert_eq!(
        fs::read(lib.root.join("Parent/New (1)/Sub/original.txt")).unwrap(),
        b"do not overwrite"
    );
}

#[test]
fn collisions_invalid_paths_and_confirmation_leave_unrelated_data_intact() {
    let lib = Library::new();
    let (s, id) = (&lib.state, &lib.root_id);
    write(&lib, "A/Sub/keep.txt", b"A");
    write(&lib, "B/keep.txt", b"B");
    for name in [
        "NUL.txt",
        "CONIN$",
        "com¹.log",
        "trailing.",
        " name ",
        "Z:relative",
        "../jump",
        ".CliPex_Trash",
    ] {
        assert_eq!(
            create_folder(s, id, "", name).unwrap_err().code,
            "invalid_folder_path"
        );
    }
    assert_eq!(
        create_folder(s, id, "A/../B", "escape").unwrap_err().code,
        "invalid_folder_path"
    );
    assert_eq!(
        move_folder(s, id, "A", "A/Sub", None).unwrap_err().code,
        "invalid_folder_path"
    );
    assert_eq!(
        rename_folder(s, id, "A", "B").unwrap_err().code,
        "destination_exists"
    );
    assert_eq!(
        trash_folder(s, id, "").unwrap_err().code,
        "invalid_folder_path"
    );
    assert_eq!(trash_folder(s, id, "A").unwrap().affected, 1);
    assert_eq!(trash_folder(s, id, "B").unwrap().affected, 1);
    let entries = list_trash(s).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        delete_trash(s, id, &entries[0].trash_id, false)
            .unwrap_err()
            .code,
        "confirmation_required"
    );
    assert_eq!(
        clear_trash(s, false).unwrap_err().code,
        "confirmation_required"
    );
    assert_eq!(list_trash(s).unwrap(), entries);
    write(&lib, "outside/keep.txt", b"outside");
    assert_eq!(
        delete_trash(s, id, &entries[0].trash_id, true)
            .unwrap()
            .affected,
        1
    );
    assert_eq!(clear_trash(s, true).unwrap().affected, 1);
    assert!(list_trash(s).unwrap().is_empty());
    assert_eq!(
        fs::read(lib.root.join("outside/keep.txt")).unwrap(),
        b"outside"
    );
}

#[cfg(windows)]
#[test]
fn hidden_system_and_junction_folders_are_not_exposed_or_followed_by_purge() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
    };
    let lib = Library::new();
    let (s, id) = (&lib.state, &lib.root_id);
    for (name, attr) in [
        ("Hidden", FILE_ATTRIBUTE_HIDDEN),
        ("System", FILE_ATTRIBUTE_SYSTEM),
    ] {
        let path = lib.root.join(name);
        fs::create_dir(&path).unwrap();
        let wide = path
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        // SAFETY: the UTF-16 directory path is NUL terminated and lives across the call.
        assert_ne!(unsafe { SetFileAttributesW(wide.as_ptr(), attr) }, 0);
    }
    let outside = lib.root.with_file_name("outside");
    fs::create_dir(&outside).unwrap();
    let sentinel = outside.join("sentinel.txt");
    fs::write(&sentinel, b"never follow target").unwrap();
    fs::create_dir(lib.root.join("Normal")).unwrap();
    let junction = lib.root.join("Normal/Link");
    let status = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&junction)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(status.status.success(), "mklink /J failed: {status:?}");
    assert_eq!(names(s, id), ["Normal"]);
    assert!(create_folder(s, id, "Normal/Link", "No").is_err());
    assert!(trash_folder(s, id, "Normal/Link").is_err());
    assert_eq!(trash_folder(s, id, "Normal").unwrap().affected, 1);
    assert_eq!(clear_trash(s, true).unwrap().affected, 1);
    assert_eq!(fs::read(sentinel).unwrap(), b"never follow target");
}

#[cfg(windows)]
#[test]
fn case_only_rename_preserves_index_identity_and_physical_spelling() {
    let lib = Library::new();
    write(&lib, "Title/clip.txt", b"bytes");
    lib.scan(false);
    let asset = lib.card("clip.txt").asset_id;
    let actual = rename_folder(&lib.state, &lib.root_id, "TITLE", "title").unwrap();
    assert_eq!(actual.rel_path, "title");
    assert_eq!(names(&lib.state, &lib.root_id), ["title"]);
    lib.scan(true);
    assert_eq!(lib.card("clip.txt").asset_id, asset);
}
