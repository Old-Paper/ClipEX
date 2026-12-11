// 职责：经 MCP 验证合成资产的系统回收、外部缺失清理与离线保护。
// 输入：临时挂载的合成音频、版权记录、已缺失文件与离线根。
// 输出：磁盘、回收站、索引及结构化删除回执断言。
use std::{fs, path::Path, time::UNIX_EPOCH};

use clipex_lib::models::{LicenseStatus, SaveAssetRightsRequest};
use serde_json::json;

use crate::{
    fixture::{call, tool_error, tool_result, Fixture},
    recycle::RecycledFile,
    CONTENT,
};

const DELETE: &str = "clipex_delete_assets";
const SEARCH: &str = "clipex_search_assets";

#[test]
fn deletion_recycles_original_and_clears_index_for_a_missing_file() {
    let f = Fixture::new();
    let recycled_rel = "incoming/回收样本.mp3";
    let missing_rel = "incoming/missing.mp3";
    let recycled = f.seed(recycled_rel, CONTENT);
    let missing = f.seed(missing_rel, b"external removal");
    let kept = f.seed("incoming/keep.mp3", b"untouched");
    let recycle = RecycledFile::new(f.library.parent().unwrap(), recycled_rel).unwrap();
    f.db.save_asset_rights(
        SaveAssetRightsRequest {
            asset_id: recycled.clone(),
            license_status: LicenseStatus::RoyaltyFree,
            source_platform: "Pixabay".into(),
            author_name: "Synthetic author".into(),
            source_url: "https://pixabay.com/music/example-1234/".into(),
            source_asset_id: "1234".into(),
            license_label: "Pixabay Content License".into(),
            downloaded_at: None,
            certificate_text: Some("SYNTHETIC_RECYCLE_CERT".into()),
        },
        &f.device,
    )
    .unwrap();
    fs::remove_file(f.library.join(missing_rel)).unwrap();
    f.db.writer()
        .execute({
            let missing = missing.clone();
            move |conn| {
                conn.execute(
                    "UPDATE locations SET missing=1 WHERE asset_id=?1",
                    [&missing],
                )
            }
        })
        .unwrap();

    let c = f.client(true);
    let normal = call(&c, SEARCH, json!({"root_id":f.root_id}));
    assert_eq!(tool_result(&normal)["total"], 2);
    let missing_args = json!({"root_id":f.root_id, "missing":true});
    let only_missing = call(&c, SEARCH, missing_args.clone());
    let only_missing = tool_result(&only_missing);
    assert_eq!(only_missing["total"], 1);
    assert_eq!(only_missing["items"][0]["asset_id"], missing);
    assert_eq!(only_missing["items"][0]["relative_path"], missing_rel);
    assert_eq!(only_missing["items"][0]["missing"], true);

    let preview = call(
        &c,
        DELETE,
        json!({"asset_ids":[recycled, missing], "dry_run":true}),
    );
    let preview = tool_result(&preview);
    assert_eq!(preview["affected_count"], 2);
    assert_eq!(preview["index_removed_count"], 0);
    assert_eq!(preview["trashed_count"], 0);
    assert_eq!(preview["missing_count"], 0);
    assert_eq!(preview["would_trash_count"], 1);
    assert_eq!(preview["would_clear_missing_count"], 1);
    assert_eq!(preview["items"][0]["status"], "would_trash");
    assert_eq!(preview["items"][1]["status"], "would_clear_missing");
    assert_eq!(fs::read(f.library.join(recycled_rel)).unwrap(), CONTENT);
    assert!(f.db.get_asset_rights(&recycled).unwrap().is_some());
    let still_missing = call(&c, SEARCH, missing_args.clone());
    assert_eq!(tool_result(&still_missing)["total"], 1);

    let deleted = call(&c, DELETE, json!({"asset_ids":[recycled, missing]}));
    let deleted = tool_result(&deleted);
    assert_eq!(deleted["affected_count"], 2);
    assert_eq!(deleted["index_removed_count"], 2);
    assert_eq!(deleted["trashed_count"], 1);
    assert_eq!(deleted["deleted_count"], 0);
    assert_eq!(deleted["missing_count"], 1);
    assert_eq!(deleted["failed_count"], 0);
    assert_eq!(deleted["items"][0]["asset_id"], recycled);
    assert_eq!(deleted["items"][0]["status"], "trashed");
    assert_eq!(deleted["items"][0]["index_removed"], true);
    assert_eq!(deleted["items"][1]["asset_id"], missing);
    assert_eq!(deleted["items"][1]["status"], "cleared_missing");
    assert_eq!(deleted["items"][1]["index_removed"], true);
    assert!(!f.library.join(recycled_rel).exists());
    assert!(!f.library.join(missing_rel).exists());
    recycle.assert_payload(CONTENT);
    recycle.cleanup().unwrap();
    let rights_rows =
        f.db.writer()
            .execute(move |conn| {
                conn.query_row(
                    "SELECT count(*) FROM asset_rights WHERE asset_id=?1",
                    [&recycled],
                    |row| row.get::<_, u32>(0),
                )
            })
            .unwrap();
    assert_eq!(rights_rows, 0);
    assert_eq!(
        fs::read(f.library.join("incoming/keep.mp3")).unwrap(),
        b"untouched"
    );
    let normal = call(&c, SEARCH, json!({"root_id":f.root_id}));
    let normal = tool_result(&normal);
    assert_eq!(normal["total"], 1);
    assert_eq!(normal["items"][0]["asset_id"], kept);
    let no_missing = call(&c, SEARCH, missing_args);
    assert_eq!(tool_result(&no_missing)["total"], 0);
}

#[test]
fn delete_can_skip_offline_assets_and_permanently_delete_online_assets() {
    let f = Fixture::new();
    let offline_root = f.library.parent().unwrap().join("offline-root");
    let parked_root = offline_root.with_file_name("parked-root");
    fs::create_dir(&offline_root).unwrap();
    let root_id = f.db.add_root(&offline_root, &f.data_dir).unwrap().root_id;
    let offline_rel = "offline.mp3";
    let offline = f.seed_at(&offline_root, &root_id, offline_rel, b"parked");
    fs::rename(&offline_root, &parked_root).unwrap();
    let online_rel = "delete-permanently.mp3";
    let online = f.seed(online_rel, b"temporary test bytes");
    let recycle = RecycledFile::new(f.library.parent().unwrap(), online_rel).unwrap();
    let c = f.client(true);
    let deleted = call(
        &c,
        DELETE,
        json!({"asset_ids":[online, offline],
        "to_trash":false, "skip_offline":true}),
    );
    let deleted = tool_result(&deleted);
    assert_eq!(deleted["affected_count"], 1);
    assert_eq!(deleted["deleted_count"], 1);
    assert_eq!(deleted["trashed_count"], 0);
    assert_eq!(deleted["skipped_count"], 1);
    assert_eq!(
        deleted["skipped_assets"],
        json!([{"asset_id":offline,"reason":"root_offline"}])
    );
    assert_eq!(deleted["items"][0]["status"], "deleted");
    assert_eq!(deleted["items"][1]["status"], "skipped_offline");
    assert!(!f.library.join(online_rel).exists());
    recycle.assert_absent();
    assert_eq!(fs::read(parked_root.join(offline_rel)).unwrap(), b"parked");
    fs::rename(&parked_root, &offline_root).unwrap();
    let remaining = call(&c, SEARCH, json!({"root_id":root_id}));
    assert_eq!(tool_result(&remaining)["items"][0]["asset_id"], offline);
}

#[test]
fn replaced_original_is_refused_without_touching_disk_or_index() {
    let f = Fixture::new();
    let rel = "incoming/替换样本.mp3";
    let id = f.seed(rel, CONTENT);
    let path = f.library.join(rel);
    // 导入后同路径写入不同内容：大小、mtime 与 fp1 指纹均不再匹配。
    fs::write(&path, b"replaced after import with a different payload").unwrap();
    let c = f.client(true);
    let replace = RecycledFile::new(f.library.parent().unwrap(), rel).unwrap();
    let preview = call(&c, DELETE, json!({"asset_ids":[id], "dry_run":true}));
    assert_replaced(&preview);
    assert_eq!(fs::read(&path).unwrap(), b"replaced after import with a different payload");
    replace.assert_absent();

    let deleted = call(&c, DELETE, json!({"asset_ids":[id]}));
    assert_replaced(&deleted);
    assert!(path.is_file());
    replace.assert_absent();
    let after = f.db.get_asset_detail(&id);
    assert!(after.is_ok(), "replaced asset keeps its index row: {after:?}");
    assert_eq!(
        fs::read(&path).unwrap(),
        b"replaced after import with a different payload"
    );
    let still_indexed = call(&c, SEARCH, json!({"root_id":f.root_id}));
    assert_eq!(tool_result(&still_indexed)["items"][0]["asset_id"], id);
    replace.cleanup().unwrap();
}

#[test]
fn equal_size_replacement_with_restored_mtime_is_caught_by_the_fingerprint() {
    let f = Fixture::new();
    let rel = "incoming/同尺寸替换.mp3";
    let id = f.seed(rel, CONTENT);
    let path = f.library.join(rel);
    let original_mtime = modified_ticks(&path);
    let original_size = fs::metadata(&path).unwrap().len();
    let mut replacement = CONTENT.to_vec();
    replacement[0] = b'I';
    replacement[1] = b'D';
    replacement[2] = b'X';
    fs::write(&path, &replacement).unwrap();
    // 同大小且还原 mtime 后只剩 fp1 指纹能分辨替换。
    restore_mtime(&path, original_mtime);
    assert_eq!(fs::metadata(&path).unwrap().len(), original_size);
    assert_eq!(modified_ticks(&path), original_mtime);
    let c = f.client(true);
    let replace = RecycledFile::new(f.library.parent().unwrap(), rel).unwrap();
    let deleted = call(&c, DELETE, json!({"asset_ids":[id]}));
    assert_replaced(&deleted);
    assert_eq!(fs::read(&path).unwrap(), replacement);
    replace.assert_absent();
    replace.cleanup().unwrap();
}

fn assert_replaced(response: &serde_json::Value) {
    // 批次级错误包住单项错误：真实 code 在 receipt.items[0] 里。
    let error = tool_error(response, "mcp_delete_incomplete");
    let receipt = &error["receipt"];
    assert_eq!(receipt["failed_count"], 1, "{response}");
    assert_eq!(receipt["affected_count"], 0, "{response}");
    assert_eq!(receipt["items"][0]["error"]["code"], "mcp_delete_replaced", "{response}");
    assert_eq!(receipt["items"][0]["status"], "failed", "{response}");
    assert_eq!(receipt["items"][0]["index_removed"], false, "{response}");
    assert_eq!(receipt["items"][0]["file_action"], "none", "{response}");
}

fn modified_ticks(path: &Path) -> u64 {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    u64::try_from(modified.duration_since(UNIX_EPOCH).unwrap().as_nanos() / 100).unwrap()
}

fn restore_mtime(path: &Path, ticks: u64) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::FILETIME, Storage::FileSystem::SetFileTime};

    // FILETIME 从 1601 年起算，与索引保存的 Unix 100ns 刻度相差该常数。
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    let value = ticks + EPOCH_DIFF;
    let stamp = FILETIME {
        dwLowDateTime: value as u32,
        dwHighDateTime: (value >> 32) as u32,
    };
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    // SAFETY: the handle stays open for the call and the FILETIME out-pointer is valid.
    let changed = unsafe {
        SetFileTime(
            file.as_raw_handle(),
            std::ptr::null(),
            std::ptr::null(),
            &stamp,
        )
    };
    assert_ne!(changed, 0, "SetFileTime failed: {}", std::io::Error::last_os_error());
}
