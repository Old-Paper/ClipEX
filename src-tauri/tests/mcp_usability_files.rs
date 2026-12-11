// 职责：通过真实 MCP HTTP 验证移动和目录管理的文件行为。
// 输入：隔离的合成素材、其同名伴生文件与目标冲突。
// 输出：磁盘、结构化工具回执及撤销边界的回归断言。
#![cfg(windows)]

#[path = "support/mcp_usability_files/delete.rs"]
mod delete;
#[allow(dead_code, unused_imports)]
#[path = "support/mcp_usability.rs"]
mod fixture;
#[path = "support/mcp_usability_files/read.rs"]
mod read;
#[path = "support/mcp_usability_files/recycle.rs"]
mod recycle;

use crate::fixture::{call, tool_error, tool_result, Fixture};
use serde_json::{json, Value};
use std::fs;

const MOVE: &str = "clipex_batch_move_assets";
const FOLDERS: &str = "clipex_manage_folders";
const UNDO: &str = "clipex_undo_batch";
const CONTENT: &[u8] = b"ID3 fixture track";

#[test]
fn moves_and_undoes_both_sidecar_naming_forms() {
    let f = Fixture::new();
    let id = f.seed("incoming/轨迹.mp3", CONTENT);
    let sidecars: [(&str, &[u8]); 2] =
        [("轨迹.xmp", b"XMP metadata"), ("轨迹.mp3.pkf", b"waveform")];
    for (name, data) in sidecars {
        fs::write(f.library.join("incoming").join(name), data).unwrap();
    }
    fs::write(f.library.join("incoming/unrelated.xmp"), b"unrelated").unwrap();
    let c = f.client(true);
    let args = |dry_run| {
        json!({"asset_ids":[id], "target_rel_dir":"organized/audio",
        "create_dir_if_missing":true, "dry_run":dry_run})
    };
    let preview = call(&c, MOVE, args(true));
    let preview = tool_result(&preview);
    let mut planned = preview["preview"]["sidecars"].as_array().unwrap().clone();
    planned.sort_by_key(|entry| entry["from"].as_str().unwrap().to_owned());
    assert_eq!(
        planned,
        [
            json!({"asset_id":id, "from":"incoming/轨迹.mp3.pkf", "to":"organized/audio/轨迹.mp3.pkf"}),
            json!({"asset_id":id, "from":"incoming/轨迹.xmp", "to":"organized/audio/轨迹.xmp"}),
        ]
    );
    assert!(!f.library.join("organized").exists());
    for (name, data) in sidecars {
        assert_eq!(
            fs::read(f.library.join("incoming").join(name)).unwrap(),
            data
        );
    }
    let moved = call(&c, MOVE, args(false));
    let moved = tool_result(&moved);
    let mut actual = moved["sidecars"].as_array().unwrap().clone();
    actual.sort_by_key(|entry| entry["from"].as_str().unwrap().to_owned());
    assert_eq!(actual, planned);
    assert_eq!(
        fs::read(f.library.join("organized/audio/轨迹.mp3")).unwrap(),
        CONTENT
    );
    assert!(!f.library.join("incoming/轨迹.mp3").exists());
    for (name, data) in sidecars {
        assert_eq!(
            fs::read(f.library.join("organized/audio").join(name)).unwrap(),
            data
        );
        assert!(!f.library.join("incoming").join(name).exists());
    }
    let unexpected = f.library.join("incoming/轨迹.xmp");
    fs::write(&unexpected, b"outside writer").unwrap();
    let undo = json!({"batch_id":moved["batch_id"]});
    tool_error(&call(&c, UNDO, undo.clone()), "mcp_undo_conflict");
    assert_eq!(fs::read(&unexpected).unwrap(), b"outside writer");
    assert!(!f.library.join("incoming/轨迹.mp3").exists());
    for (name, data) in sidecars {
        assert_eq!(
            fs::read(f.library.join("organized/audio").join(name)).unwrap(),
            data
        );
    }
    assert_eq!(
        fs::read(f.library.join("organized/audio/轨迹.mp3")).unwrap(),
        CONTENT
    );
    fs::remove_file(unexpected).unwrap();
    let reverted = call(&c, UNDO, undo);
    assert_eq!(tool_result(&reverted)["undone"], true);
    assert_eq!(
        fs::read(f.library.join("incoming/轨迹.mp3")).unwrap(),
        CONTENT
    );
    for (name, data) in sidecars {
        assert_eq!(
            fs::read(f.library.join("incoming").join(name)).unwrap(),
            data
        );
    }
    assert_eq!(
        fs::read(f.library.join("incoming/unrelated.xmp")).unwrap(),
        b"unrelated"
    );
    assert!(!f.library.join("organized").exists());
}

#[test]
fn sidecar_target_collision_reports_orphan_and_preserves_both_files() {
    let f = Fixture::new();
    let id = f.seed("incoming/track.mp3", CONTENT);
    let source = f.library.join("incoming/track.xmp");
    let target = f.library.join("organized/track.xmp");
    fs::create_dir(target.parent().unwrap()).unwrap();
    fs::write(&source, b"source metadata").unwrap();
    fs::write(&target, b"target metadata").unwrap();
    let c = f.client(true);
    let args = |dry_run| json!({"asset_ids":[id], "target_rel_dir":"organized", "dry_run":dry_run});
    let preview = call(&c, MOVE, args(true));
    let orphan = json!([{"asset_id":id, "from":"incoming/track.xmp", "to":"organized/track.xmp",
        "reason":"target_conflict"}]);
    assert_eq!(tool_result(&preview)["preview"]["orphan_sidecars"], orphan);
    assert_eq!(tool_result(&preview)["preview"]["sidecars"], json!([]));
    let moved = call(&c, MOVE, args(false));
    let moved = tool_result(&moved);
    assert_eq!(moved["orphan_sidecars"], orphan);
    assert_eq!(fs::read(&source).unwrap(), b"source metadata");
    assert_eq!(fs::read(&target).unwrap(), b"target metadata");
    assert_eq!(
        fs::read(f.library.join("organized/track.mp3")).unwrap(),
        CONTENT
    );
    let reverted = call(&c, UNDO, json!({"batch_id":moved["batch_id"]}));
    assert_eq!(tool_result(&reverted)["undone"], true);
    assert_eq!(
        fs::read(f.library.join("incoming/track.mp3")).unwrap(),
        CONTENT
    );
    assert_eq!(fs::read(&source).unwrap(), b"source metadata");
    assert_eq!(fs::read(&target).unwrap(), b"target metadata");

    let disabled = call(
        &c,
        MOVE,
        json!({"asset_ids":[id], "target_rel_dir":"organized",
        "move_sidecar_files":false}),
    );
    assert_eq!(tool_result(&disabled)["sidecars"], json!([]));
    assert_eq!(fs::read(&source).unwrap(), b"source metadata");
    assert_eq!(
        fs::read(f.library.join("organized/track.mp3")).unwrap(),
        CONTENT
    );
}

#[test]
fn folder_removal_lists_direct_blockers_and_ignores_only_sidecar_files() {
    let f = Fixture::new();
    let folder = f.library.join("review");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(folder.join("subfolder.xmp")).unwrap();
    fs::write(folder.join("project.xmp"), b"metadata").unwrap();
    fs::write(folder.join("track.mp3.pkf"), b"waveform").unwrap();
    fs::write(folder.join("keep.txt"), b"reference").unwrap();
    let c = f.client(true);
    let mut args = json!({"op":"remove_empty", "root_id":f.root_id, "relative_path":"review"});
    let blocks = |args: Value| {
        let response = call(&c, FOLDERS, args);
        let error = tool_error(&response, "mcp_folder_not_empty");
        let mut actual = error["blocking_entries"].as_array().unwrap().clone();
        actual.sort_by_key(|entry| entry.as_str().unwrap().to_owned());
        actual
    };
    assert_eq!(
        blocks(args.clone()),
        ["keep.txt", "project.xmp", "subfolder.xmp", "track.mp3.pkf"]
    );
    args["ignore_sidecar_files"] = json!(true);
    assert_eq!(blocks(args.clone()), ["keep.txt", "subfolder.xmp"]);
    assert_eq!(fs::read(folder.join("keep.txt")).unwrap(), b"reference");
    assert!(folder.join("subfolder.xmp").is_dir());
    fs::remove_file(folder.join("keep.txt")).unwrap();
    fs::remove_dir(folder.join("subfolder.xmp")).unwrap();

    args["dry_run"] = json!(true);
    let preview = call(&c, FOLDERS, args.clone());
    assert_eq!(tool_result(&preview)["affected_count"], 1);
    assert_eq!(fs::read(folder.join("project.xmp")).unwrap(), b"metadata");
    assert_eq!(fs::read(folder.join("track.mp3.pkf")).unwrap(), b"waveform");
    args["dry_run"] = json!(false);
    let removed = call(&c, FOLDERS, args);
    let removed = tool_result(&removed);
    assert_eq!(removed["affected_count"], 1);
    assert!(!folder.exists());
    let reverted = call(&c, UNDO, json!({"batch_id":removed["batch_id"]}));
    assert_eq!(tool_result(&reverted)["undone"], true);
    assert_eq!(fs::read(folder.join("project.xmp")).unwrap(), b"metadata");
    assert_eq!(fs::read(folder.join("track.mp3.pkf")).unwrap(), b"waveform");
}
