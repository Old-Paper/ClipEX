// 职责：离线验证剪辑进程避让与纯本地排序的不同权限。
// 输入：临时挂载根和模拟 Premiere、After Effects、Resolve 进程采样。
// 输出：所有磁盘变更在进程运行时拒绝且原件不受影响。
use std::fs;

use super::*;
use crate::media::scan_root;

fn integrity(state: &AppState) {
    state
        .db
        .writer()
        .execute(|conn| {
            let check = conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))?;
            assert_eq!(check, "ok");
            let foreign_keys: u32 =
                conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(foreign_keys, 0);
            assert_eq!(
                crate::db::migrate::user_version(conn).unwrap(),
                crate::db::migrate::MIGRATIONS.last().unwrap().version
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn rejected_sql_update_rolls_back_disk_and_location_without_advancing_schema() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("media");
    fs::create_dir_all(root.join("Old")).unwrap();
    fs::write(root.join("Old/file.txt"), b"preserve on failure").unwrap();
    let state = AppState::open(temp.path().join("data"), None).unwrap();
    integrity(&state);
    let id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
    assert_eq!(
        scan_root(&state, &id, false, &CancelToken::new())
            .unwrap()
            .indexed,
        1
    );
    integrity(&state);
    state.db.writer().execute(|conn| conn.execute_batch("CREATE TRIGGER fail_folder_change
        BEFORE UPDATE OF path_key ON locations BEGIN SELECT RAISE(ABORT, 'injected location failure'); END;")).unwrap();
    assert!(rename_folder(&state, &id, "Old", "New").is_err());
    assert!(trash_folder(&state, &id, "Old").is_err());
    assert_eq!(
        fs::read(root.join("Old/file.txt")).unwrap(),
        b"preserve on failure"
    );
    assert!(!root.join("New").exists());
    assert!(list_trash(&state).unwrap().is_empty());
    assert_eq!(state.db.online_folder_paths(&id).unwrap(), ["Old/file.txt"]);
    assert!(!state.data_dir.join("folder_order.json").exists());
    integrity(&state);
}

#[test]
fn disk_mutations_are_paused_for_builtin_editors_even_with_empty_config() {
    for editor in ["Adobe Premiere Pro.exe", "AfterFX.exe", "Resolve.exe"] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("media");
        fs::create_dir_all(root.join("A")).unwrap();
        fs::create_dir(root.join("B")).unwrap();
        let state = AppState::open(temp.path().join("data"), None).unwrap();
        let mount = state.db.add_root(&root, &state.data_dir).unwrap();
        let id = &mount.root_id;
        trash_folder(&state, id, "B").unwrap();
        let entry = list_trash(&state).unwrap().remove(0);
        fs::create_dir(root.join("C")).unwrap();
        let mut settings = state.settings.read().unwrap().clone();
        settings.blacklist_processes.clear();
        state.update_settings(settings).unwrap();
        state.guard.observe_editor_for_test(editor);
        for error in [
            create_folder(&state, id, "", "new").unwrap_err(),
            rename_folder(&state, id, "A", "Renamed").unwrap_err(),
            move_folder(&state, id, "A", "C", None).unwrap_err(),
            trash_folder(&state, id, "A").unwrap_err(),
            trash_assets(&state, vec![uuid::Uuid::new_v4().to_string()]).unwrap_err(),
            restore_trash(&state, id, &entry.trash_id).unwrap_err(),
            delete_trash(&state, id, &entry.trash_id, true).unwrap_err(),
            clear_trash(&state, true).unwrap_err(),
        ] {
            assert_eq!(error.code, "guard_paused", "{editor}: {error:?}");
        }
        reorder_folder(&state, id, "C", "A", false).unwrap();
        assert!(root.join("A").is_dir());
        assert_eq!(list_trash(&state).unwrap(), [entry]);
    }
}
