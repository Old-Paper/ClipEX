// 职责：回归验证本地扫描屏蔽和历史索引清理。
// 输入：合成素材目录、故意误入库的文件及其 SQLite 关联。
// 输出：屏蔽范围、摘要计数、级联及原文件保留断言。
use std::{fs, path::Path};

use clipex_lib::{media::fast_fingerprint, models::MediaType};
use rusqlite::params;

#[path = "support/stage1.rs"]
mod support;
use support::Library;

#[test]
fn scan_skips_mixed_case_sidecars_temporaries_system_names_and_bf_directories() {
    let lib = Library::new();
    let excluded = [
        "clip.XmP",
        "clip.PeK",
        "clip.CfA",
        "clip.PkF",
        "clip.SfK",
        "clip.SfAp0",
        "clip.TmP",
        "clip.TeMp",
        "clip.PaRt",
        "clip.CrDoWnLoAd",
        "clip.DoWnLoAd",
        "~$clip.mp4",
        "ThUmBs.Db",
        "DeSkToP.InI",
        ".dS_sToRe",
        "sub/.bF/deep/clip.mp4",
    ];
    for name in excluded {
        let file = lib.root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, name.as_bytes()).unwrap();
    }
    for name in [
        "video.MP4",
        "sound.WaV",
        "still.PnG",
        "archives.bf/Thumbs.db.png",
        "cache.tmp/clip.png",
    ] {
        let file = lib.root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, name.as_bytes()).unwrap();
    }
    let summary = lib.scan(false);
    assert_eq!((summary.files_seen, summary.indexed), (5, 5));
    assert_eq!(summary.removed_ignored, 0);
    assert_eq!(lib.card("video.MP4").media_type, Some(MediaType::Video));
    assert_eq!(lib.card("sound.WaV").media_type, Some(MediaType::Audio));
    assert_eq!(lib.card("still.PnG").media_type, Some(MediaType::Image));
    let err = lib
        .state
        .db
        .add_root(&lib.root.join("sub/.bF/deep"), &lib.state.data_dir)
        .unwrap_err();
    assert_eq!(err.code, "ignored_path");
}

#[test]
fn rescan_removes_legacy_index_and_dependencies_without_touching_originals() {
    let lib = Library::new();
    let other = lib.root.with_file_name("other");
    fs::create_dir(&other).unwrap();
    let other_id = lib
        .state
        .db
        .add_root(&other, &lib.state.data_dir)
        .unwrap()
        .root_id;
    let rows = [
        seed(&lib, &lib.root_id, &lib.root, "ClIp.PeK", false),
        seed(&lib, &lib.root_id, &lib.root, "ThUmBs.DB", true),
        seed(&lib, &lib.root_id, &lib.root, ".Bf/Nested/still.png", false),
    ];
    let unaffected = seed(&lib, &other_id, &other, "KeEp.PeK", false);
    assert_cascade_count(&lib, &rows, 1);
    // Same bytes as the old sidecar; excluded history cannot supply a rebound UUID.
    fs::write(lib.root.join("new.mp4"), b"ClIp.PeK").unwrap();

    let summary = lib.scan(false);
    assert_eq!((summary.removed_ignored, summary.marked_missing), (3, 0));
    assert_eq!(
        (summary.rebound, summary.ambiguous, summary.indexed),
        (0, 0, 1)
    );
    assert_eq!(lib.page(Some(&lib.root_id), None, 0, 20).total, 1);
    assert_cascade_count(&lib, &rows, 0);
    assert_cascade_count(&lib, &[unaffected], 1);
    for name in ["ClIp.PeK", "ThUmBs.DB", ".Bf/Nested/still.png", "new.mp4"] {
        let expected = if name == "new.mp4" { "ClIp.PeK" } else { name };
        assert_eq!(fs::read(lib.root.join(name)).unwrap(), expected.as_bytes());
    }
    assert_eq!(fs::read(other.join("KeEp.PeK")).unwrap(), b"KeEp.PeK");
    assert_eq!(lib.scan(false).removed_ignored, 0);
}

#[test]
fn sidecar_preference_controls_scan_and_reconcile_but_not_junk() {
    let lib = Library::new();
    let sidecars = [
        "one.XmP",
        "two.PeK",
        "three.CfA",
        "four.pkf",
        "five.sfk",
        "six.sfap0",
    ];
    let junk = [
        "clip.tmp",
        "clip.crdownload",
        "~$clip.mp4",
        "Thumbs.DB",
        ".bf/deep/test.png",
    ];
    for name in sidecars.into_iter().chain(junk) {
        let path = lib.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name).unwrap();
    }
    assert_eq!(lib.scan(false).files_seen, 0);

    let mut requested = lib.state.settings.read().unwrap().clone();
    requested.ignore_sidecar_files = false;
    lib.state.update_settings(requested.clone()).unwrap();
    let summary = lib.scan(false);
    assert_eq!(summary.files_seen, sidecars.len() as u32);
    assert_eq!(summary.indexed, sidecars.len() as u32);
    assert_eq!(lib.card("one.XmP").media_type, Some(MediaType::Other));
    let id = lib.card("one.XmP").asset_id;
    fs::rename(lib.root.join("one.XmP"), lib.root.join("renamed.xmp")).unwrap();
    assert_eq!(lib.scan(false).rebound, 1);
    assert_eq!(lib.card("renamed.xmp").asset_id, id);

    requested.ignore_sidecar_files = true;
    lib.state.update_settings(requested).unwrap();
    let summary = lib.scan(false);
    assert_eq!((summary.files_seen, summary.marked_missing), (0, 0));
    assert_eq!(summary.removed_ignored, sidecars.len() as u32);
    assert_eq!(fs::read(lib.root.join("renamed.xmp")).unwrap(), b"one.XmP");
}

fn seed(lib: &Library, root_id: &str, root: &Path, name: &str, missing: bool) -> String {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, name.as_bytes()).unwrap();
    let fp = fast_fingerprint(&file).unwrap();
    let key = file
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let id = uuid::Uuid::new_v4().to_string();
    let row_id = id.clone();
    let root_id = root_id.to_owned();
    let name = name.to_owned();
    let device = lib.state.device_id.clone();
    lib.state.db.writer().execute(move |conn| {
        let tx = conn.transaction()?;
        let leaf = name.rsplit('/').next().unwrap();
        tx.execute("INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
                    VALUES (?1,?2,?3,1,?4)", params![row_id, name.len(), fp, device])?;
        tx.execute("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing)
                    VALUES (?1,?2,?3,?4,0,?5,?6)", params![row_id, root_id, name, leaf, key, missing])?;
        tx.execute("INSERT INTO media_meta(asset_id,media_type,ext,indexed_at) VALUES (?1,'other','pek',1)", [&row_id])?;
        tx.execute("INSERT INTO label_sets(asset_id,updated_at,device_id) VALUES (?1,1,?2)", params![row_id, device])?;
        tx.execute("INSERT INTO asset_tags(asset_id,tag) VALUES (?1,'test')", [&row_id])?;
        tx.execute("INSERT INTO asset_colors(asset_id,slot,l,a,b) VALUES (?1,0,42,0,0)", [&row_id])?;
        tx.execute("INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES (?1,?1,1,?2)", params![row_id, device])?;
        tx.execute("INSERT INTO asset_rights(asset_id,updated_at,device_id) VALUES (?1,1,?2)", params![row_id, device])?;
        tx.execute("INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,keywords_json,
                    media_traits,provider_kind,model_id,source_fingerprint,analyzed_at,updated_at)
                    VALUES (?1,'ready','其他','test','[\"test\"]','[]','','local','fixture',?2,1,1)", params![row_id, fp])?;
        tx.commit()
    }).unwrap();
    id
}

fn assert_cascade_count(lib: &Library, ids: &[String], expected: u32) {
    let ids = ids.to_vec();
    lib.state
        .db
        .writer()
        .execute(move |conn| {
            for id in &ids {
                for table in [
                    "assets",
                    "locations",
                    "media_meta",
                    "label_sets",
                    "asset_tags",
                    "asset_colors",
                    "notes",
                    "asset_ai",
                    "asset_ai_fts",
                    "asset_rights",
                ] {
                    let sql = format!("SELECT count(*) FROM {table} WHERE asset_id=?1");
                    let count: u32 = conn.query_row(&sql, [id], |row| row.get(0))?;
                    assert_eq!(count, expected, "unexpected row count in {table}");
                }
                let fts: u32 = conn.query_row(
                    "SELECT count(*) FROM note_fts WHERE note_fts MATCH ?1",
                    [format!("\"{id}\"")],
                    |row| row.get(0),
                )?;
                assert_eq!(fts, expected, "unexpected note_fts hit count");
            }
            let violations: u32 =
                conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
                    row.get(0)
                })?;
            assert_eq!(violations, 0);
            Ok(())
        })
        .unwrap();
}
