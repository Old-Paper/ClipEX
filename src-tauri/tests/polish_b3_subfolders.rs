// 职责：验证递归计数、封面选择、缓存回退和移动安全边界。
// 输入：真实 SQLite、合成素材和临时挂载目录。
// 输出：对公开查询与移动服务的无跳过断言。
#[path = "support/stage1.rs"]
mod stage1;

use std::{collections::BTreeMap, fs, path::PathBuf};

use clipex_lib::{
    folders::{list_subfolder_covers, move_assets_recorded},
    models::{AssetCardQuery, SubfolderCoverKind},
};
use rusqlite::params;
use stage1::Library;

fn write(lib: &Library, rel: &str, body: &[u8]) {
    let path = lib.root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn recursive_and_direct_counts_respect_literal_folder_boundaries_and_default() {
    let lib = Library::new();
    for rel in ["root.txt", "a/b%_/direct.txt", "a/b%_/c/deep.txt", "a/b%_c/neighbor.txt", "a/bxy/neighbor2.txt"] {
        write(&lib, rel, rel.as_bytes());
    }
    assert_eq!(lib.scan(false).indexed, 5);
    for (folder, switch, count) in [
        (None, None, 5), (None, Some(false), 1),
        (Some("a/b%_"), None, 2), (Some("a/b%_"), Some(true), 2),
        (Some("a/b%_"), Some(false), 1),
    ] {
        let mut raw = serde_json::json!({"root_id":lib.root_id,"folder_rel_path":folder,"offset":0,"limit":50});
        if let Some(value) = switch { raw["include_subfolders"] = value.into(); }
        let query: AssetCardQuery = serde_json::from_value(raw).unwrap();
        let page = lib.state.db.list_asset_cards(query).unwrap();
        assert_eq!(page.total, count);
        assert_eq!(page.items.len(), count as usize);
    }
    let children = list_subfolder_covers(&lib.state, lib.root_id.clone(), Some("a".into())).unwrap();
    let counts: BTreeMap<_, _> = children.into_iter().map(|entry| (entry.rel_dir, entry.total_count)).collect();
    assert_eq!(counts, BTreeMap::from([("a/b%_".into(), 2), ("a/b%_c".into(), 1), ("a/bxy".into(), 1)]));
}

fn cached(lib: &Library, name: &str, kind: &'static str, imported: i64, exists: bool) -> (String, PathBuf) {
    let id = lib.card(name).asset_id;
    let rel = format!("{}/{id}.webp", &id[..2]);
    let file = lib.state.data_dir.join("thumbs").join(&rel);
    if exists {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 20, 50, 255])).save(&file).unwrap();
    }
    let info = id.clone();
    lib.state.db.writer().execute(move |db| {
        db.execute("UPDATE assets SET imported_at=?2 WHERE asset_id=?1", params![info, imported])?;
        db.execute("UPDATE media_meta SET media_type=?2, thumb_status='ready', thumb_rel_path=?3 WHERE asset_id=?1", params![info, kind, rel])?;
        Ok(())
    }).unwrap();
    (id, file)
}

#[test]
fn cover_uses_newest_usable_visual_then_waveform_and_handles_empty_folder() {
    let lib = Library::new();
    for rel in ["C/old.txt", "C/deep/new.txt", "C/missing.txt", "C/audio.txt", "Adjacent/other.txt"] {
        write(&lib, rel, rel.as_bytes());
    }
    fs::create_dir_all(lib.root.join("Empty")).unwrap();
    lib.scan(false);
    let (old, old_cache) = cached(&lib, "old.txt", "image", 100, true);
    let (new, new_cache) = cached(&lib, "new.txt", "video", 200, true);
    let _ = cached(&lib, "missing.txt", "image", 300, false);
    let (audio, audio_cache) = cached(&lib, "audio.txt", "audio", 400, true);
    let _ = cached(&lib, "other.txt", "image", 500, true);
    let results = || list_subfolder_covers(&lib.state, lib.root_id.clone(), None).unwrap();
    let cover = || results().into_iter().find(|entry| entry.rel_dir == "C").unwrap();
    let first = cover();
    assert_eq!(first.total_count, 4);
    assert_eq!(first.cover_asset_id, Some(new));
    assert_eq!(first.cover_kind, Some(SubfolderCoverKind::Thumbnail));
    fs::remove_file(new_cache).unwrap();
    assert_eq!(cover().cover_asset_id, Some(old));
    fs::remove_file(old_cache).unwrap();
    let wave = cover();
    assert_eq!(wave.cover_asset_id, Some(audio));
    assert_eq!(wave.cover_kind, Some(SubfolderCoverKind::Waveform));
    fs::remove_file(audio_cache).unwrap();
    let fallback = cover();
    assert_eq!((fallback.cover_asset_id, fallback.cover_kind, fallback.thumb_rel_path), (None, None, None));
    let empty = results().into_iter().find(|entry| entry.rel_dir == "Empty").unwrap();
    assert_eq!((empty.total_count, empty.cover_asset_id, empty.cover_kind, empty.thumb_rel_path), (0, None, None, None));
}

#[test]
fn move_categorizes_normal_assets_but_rejects_conflicts_and_other_roots_atomically() {
    let lib = Library::new();
    let other = Library::new();
    for rel in ["a/same.txt", "b/same.txt", "b/distinct.txt"] { write(&lib, rel, rel.as_bytes()); }
    write(&other, "other.txt", b"other");
    fs::create_dir(lib.root.join("target")).unwrap();
    lib.scan(false);
    let ids = lib.page(Some(&lib.root_id), None, 0, 20).items.into_iter()
        .filter(|card| card.file_name.as_deref() == Some("same.txt")).map(|card| card.asset_id).collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    let move_to = |ids: &[String]| move_assets_recorded(&lib.state, &lib.root_id, ids, "target", false);
    assert!(move_to(&ids).is_err());
    assert_eq!(lib.root.join("target").read_dir().unwrap().count(), 0);
    assert_eq!(fs::read(lib.root.join("a/same.txt")).unwrap(), b"a/same.txt");
    assert_eq!(fs::read(lib.root.join("b/same.txt")).unwrap(), b"b/same.txt");
    let other_root = lib.state.db.add_root(&other.root, &lib.state.data_dir).unwrap();
    clipex_lib::media::scan_root(&lib.state, &other_root.root_id, false, &clipex_lib::cancel::CancelToken::new()).unwrap();
    let foreign = lib.page(Some(&other_root.root_id), None, 0, 5).items[0].asset_id.clone();
    let distinct = lib.card("distinct.txt").asset_id;
    assert_eq!(move_to(&[distinct.clone(), foreign]).unwrap_err().code, "asset_not_in_root");
    assert_eq!(lib.root.join("target").read_dir().unwrap().count(), 0);
    assert_eq!(fs::read(other.root.join("other.txt")).unwrap(), b"other");
    let selected = std::slice::from_ref(&distinct);
    assert_eq!(
        move_assets_recorded(&lib.state, &lib.root_id, selected, "target", true).unwrap_err().code,
        "asset_not_in_inbox"
    );
    let receipts = move_to(selected).unwrap();
    assert_eq!(receipts.len(), 1);
    let receipt = &receipts[0];
    assert_eq!((receipt.asset_id.as_str(), receipt.before.as_str(), receipt.after.as_str()),
        (distinct.as_str(), "b/distinct.txt", "target/distinct.txt"));
    assert_eq!(fs::read(lib.root.join("target/distinct.txt")).unwrap(), b"b/distinct.txt");
    assert!(!lib.root.join("b/distinct.txt").exists());
    assert_eq!(lib.card("distinct.txt").asset_id, distinct);
}
