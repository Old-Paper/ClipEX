// 职责：验证从目录菜单设置默认归档目的地。
// 输入：临时挂载库、有效目录和越界路径。
// 输出：五类归档目录记忆及失败后原值断言。
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;
use clipex_lib::portal::filing::{directory_memory, set_default_directory};

#[test]
fn selected_folder_applies_to_all_kinds_and_invalid_target_preserves_memory() {
    let lib = stage1::Library::new();
    std::fs::create_dir(lib.root.join("素材")).unwrap();
    for rel in ["素材", ""] {
        set_default_directory(&lib.state, &lib.root_id, rel).unwrap();
        assert!(set_default_directory(&lib.state, &lib.root_id, "../invalid").is_err());
        let rows = directory_memory(&lib.state, &lib.root_id).unwrap();
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|row| row.rel_dir == rel));
    }
}
