// 职责：通过 MCP 列表工具验证计数字段的 JSON 整数类型。
// 输入：含空目录和多级子目录的临时库及合成标签绑定。
// 输出：库、未分类、目录和标签计数的回归断言。
use std::fs;

use serde_json::json;

use crate::fixture::{call, tool_result, Fixture};

#[test]
fn library_folder_and_tag_counts_are_json_integers() {
    let f = Fixture::new();
    let inbox = f.seed("未分类/root.mp3", b"ID3-inbox");
    let child = f.seed("未分类/child/nested.mp3", b"ID3-child");
    fs::create_dir(f.library.join("empty")).unwrap();
    for id in [&inbox, &child] {
        f.db.set_asset_tags(id, vec!["fixture".into()], &f.device)
            .unwrap();
    }
    let client = f.client(false);
    let response = call(&client, "clipex_list_libraries", json!({}));
    let library = &tool_result(&response)["items"][0];
    assert_eq!(library["root_id"], f.root_id);
    assert_eq!(library["total_count"].as_u64(), Some(2));
    assert_eq!(library["uncategorized_count"].as_u64(), Some(1));
    let response = call(&client, "clipex_list_folders", json!({"root_id":f.root_id}));
    let folders = tool_result(&response)["items"].as_array().unwrap();
    for (path, direct, total) in [("empty", 0, 0), ("未分类", 1, 2), ("未分类/child", 1, 1)] {
        let folder = folders.iter().find(|row| row["rel_dir"] == path).unwrap();
        assert_eq!(folder["direct_count"].as_u64(), Some(direct));
        assert_eq!(folder["total_count"].as_u64(), Some(total));
    }
    let response = call(&client, "clipex_list_tags", json!({"root_id":f.root_id}));
    let tag = &tool_result(&response)["items"][0];
    assert_eq!(tag["tag"], "fixture");
    assert_eq!(tag["asset_count"].as_u64(), Some(2));
}
