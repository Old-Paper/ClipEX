// 职责：验证独立音视频版权标识的迁移、IPC、筛选和本地文件身份。
// 输入：临时 SQLite 库、历史证书与备注、合成媒体路径及固定预设。
// 输出：回滚、读写、分页、移动与替换语义的可复现断言。
use std::{fs, path::PathBuf};

use clipex_lib::{
    cancel::CancelToken,
    db::{
        connection::open_writer,
        migrate::{run_migrations, run_with, user_version, MIGRATIONS},
        DbError,
    },
    media::scan_root,
    models::{
        AssetCardPage, AssetCardQuery, AssetCardView, CopyrightStatus, IpcError, ScanSummary,
        SetAssetCopyrightStatusesRequest,
    },
    state::AppState,
};
use rusqlite::{ffi, params, Connection};
use serde_json::{json, Value};

use CopyrightStatus::*;

const DEVICE: &str = "11223344-2233-4233-8233-aabbccddeeff";
const PRESETS: [(&str, CopyrightStatus); 7] = [
    ("copyright_free", CopyrightFree),
    ("licensed_with_cert", LicensedWithCert),
    ("licensed_missing_cert", LicensedMissingCert),
    ("attribution_required", AttributionRequired),
    ("non_commercial", NonCommercial),
    ("copyrighted", Copyrighted),
    ("unknown_pending", UnknownPending),
];

fn tempdir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("clipex-copyright-")
        .tempdir()
        .unwrap()
}

fn status(conn: &Connection, asset: &str) -> Option<CopyrightStatus> {
    conn.query_row(
        "SELECT copyright_status FROM assets WHERE asset_id=?1",
        [asset],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn v7_migrates_a_v6_disk_database_without_touching_certificates_or_note_index() {
    let temp = tempdir();
    let mut conn = open_writer(&temp.path().join("v6.db")).unwrap();
    run_with(&mut conn, &MIGRATIONS[..6]).unwrap();
    let marker = |device: &str| {
        json!({"x-clipex-copyright-status":{"status":"copyrighted","updated_at":20,"device_id":device}}).to_string()
    };
    conn.execute(
        "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id,extra_json) VALUES
          ('legacy',1,'legacy',42,?1,'{}'),('valid',1,'valid',42,?1,?2),('invalid',1,'invalid',42,?1,?3)",
        params![DEVICE, marker(DEVICE), marker(&DEVICE.to_ascii_uppercase())],
    ).unwrap();
    let certificate = "license\r\nbyte exact\0";
    conn.execute("INSERT INTO asset_rights(asset_id,license_status,certificate_text,certificate_saved_at,updated_at,device_id)
                  VALUES('legacy','royalty_free',?1,7,42,?2)", params![certificate,DEVICE]).unwrap();
    conn.execute("INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES('legacy','indexed original',42,?1)", [DEVICE]).unwrap();
    let mut broken = MIGRATIONS.to_vec();
    broken[6].sql = format!("{}\nCREATE TABLE roots(duplicate);", broken[6].sql).leak();
    assert!(matches!(
        run_with(&mut conn, &broken),
        Err(DbError::MigrationFailed { version: 7, .. })
    ));
    assert_eq!(user_version(&conn).unwrap(), 6);
    assert!(conn.prepare("SELECT copyright_status FROM assets").is_err());

    assert_eq!(run_migrations(&mut conn).unwrap().applied, [7]);
    assert!(run_migrations(&mut conn).unwrap().applied.is_empty());
    assert_eq!(status(&conn, "legacy"), None);
    assert_eq!(status(&conn, "valid"), Some(Copyrighted));
    assert_eq!(status(&conn, "invalid"), None);
    let got: (String, String, i64) = conn.query_row(
        "SELECT license_status,certificate_text,certificate_saved_at FROM asset_rights WHERE asset_id='legacy'",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).unwrap();
    assert_eq!(got, ("royalty_free".into(), certificate.into(), 7));
    for (token, preset) in PRESETS {
        conn.execute(
            "UPDATE assets SET copyright_status=?1 WHERE asset_id='legacy'",
            [token],
        )
        .unwrap();
        assert_eq!(status(&conn, "legacy"), Some(preset));
    }
    for (sql, expected) in [
        (
            "UPDATE assets SET copyright_status='unverified' WHERE asset_id='legacy'",
            ffi::SQLITE_CONSTRAINT_CHECK,
        ),
        (
            "INSERT INTO asset_rights(asset_id,updated_at,device_id) VALUES('orphan',42,'device')",
            ffi::SQLITE_CONSTRAINT_FOREIGNKEY,
        ),
    ] {
        let error = conn.execute(sql, []).unwrap_err();
        assert_eq!(error.sqlite_error().unwrap().extended_code, expected);
    }

    let mut fts = conn
        .prepare("SELECT rowid FROM note_fts WHERE note_fts MATCH ?1")
        .unwrap();
    assert!(fts.exists(["original"]).unwrap());
    conn.execute(
        "UPDATE notes SET body='indexed replacement' WHERE asset_id='legacy'",
        [],
    )
    .unwrap();
    assert!(!fts.exists(["original"]).unwrap());
    assert!(fts.exists(["replacement"]).unwrap());
}

#[test]
fn ipc_accepts_seven_presets_and_requires_explicit_null_to_clear() {
    for (token, preset) in PRESETS {
        let value = json!({"asset_ids":[DEVICE], "copyright_status":token});
        let request: SetAssetCopyrightStatusesRequest =
            serde_json::from_value(value.clone()).unwrap();
        assert_eq!(request.copyright_status, Some(preset));
        assert_eq!(serde_json::to_value(request).unwrap(), value);
    }
    let clear: SetAssetCopyrightStatusesRequest =
        serde_json::from_value(json!({"asset_ids":[DEVICE], "copyright_status":null})).unwrap();
    assert!(clear.copyright_status.is_none());
    for invalid in [
        json!({"asset_ids":[DEVICE]}),
        json!({"copyright_status":null}),
        json!({"asset_ids":[DEVICE],"copyright_status":"unverified"}),
        json!({"asset_ids":[DEVICE],"copyright_status":1}),
    ] {
        assert!(serde_json::from_value::<SetAssetCopyrightStatusesRequest>(invalid).is_err());
    }
    assert!(
        serde_json::from_value::<AssetCardQuery>(json!({"copyright_statuses":["unfilled"]}))
            .is_err()
    );
}

struct Library {
    state: AppState,
    root: PathBuf,
    root_id: String,
    _temp: tempfile::TempDir,
}

impl Library {
    fn new() -> Self {
        let temp = tempdir();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("media");
        fs::create_dir(&root).unwrap();
        let state = AppState::open(base.join("app"), None).unwrap();
        let root_id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
        Self {
            state,
            root,
            root_id,
            _temp: temp,
        }
    }

    fn scan(&self) -> ScanSummary {
        let result = scan_root(&self.state, &self.root_id, false, &CancelToken::new()).unwrap();
        assert!(result.complete, "{result:?}");
        result
    }

    fn page(&self, mut query: Value, offset: u32, limit: u32) -> AssetCardPage {
        query["root_id"] = json!(self.root_id);
        query["sort_field"] = json!("name");
        query["sort_dir"] = json!("asc");
        query["offset"] = json!(offset);
        query["limit"] = json!(limit);
        self.state
            .db
            .list_asset_cards(serde_json::from_value(query).unwrap())
            .unwrap()
    }

    fn card(&self, name: &str) -> AssetCardView {
        self.page(json!({}), 0, 20)
            .items
            .into_iter()
            .find(|card| card.file_name.as_deref() == Some(name))
            .unwrap()
    }

    fn set(&self, ids: &[&str], copyright_status: Option<CopyrightStatus>) -> Result<(), IpcError> {
        self.state.db.set_asset_copyright_statuses(
            SetAssetCopyrightStatusesRequest {
                asset_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
                copyright_status,
            },
            &self.state.device_id,
        )
    }
}

#[test]
fn audio_video_batch_sets_and_clears_and_invalid_selections_leave_all_rows_unchanged() {
    let lib = Library::new();
    for name in ["a.wav", "b.mp4", "c.png"] {
        fs::write(lib.root.join(name), name).unwrap();
    }
    lib.scan();
    let audio = lib.card("a.wav").asset_id;
    let video = lib.card("b.mp4").asset_id;
    let image = lib.card("c.png").asset_id;
    lib.set(&[&audio, &video], Some(LicensedWithCert)).unwrap();
    for (ids, code) in [
        ([audio.as_str(), image.as_str()], "invalid_copyright_asset"),
        ([audio.as_str(), audio.as_str()], "invalid_batch"),
    ] {
        assert_eq!(lib.set(&ids, Some(Copyrighted)).unwrap_err().code, code);
    }
    let badges = || ["a.wav", "b.mp4", "c.png"].map(|name| lib.card(name).copyright_status);
    assert_eq!(
        badges(),
        [Some(LicensedWithCert), Some(LicensedWithCert), None]
    );
    lib.set(&[&audio, &video], None).unwrap();
    assert_eq!(badges(), [None, None, None]);
}

#[test]
fn status_choices_or_together_then_compose_with_media_and_paginate() {
    let lib = Library::new();
    for name in ["a.wav", "b.mp4", "c.wav", "d.wav", "e.png"] {
        fs::write(lib.root.join(name), name).unwrap();
    }
    lib.scan();
    for (name, preset) in [
        ("a.wav", CopyrightFree),
        ("b.mp4", LicensedWithCert),
        ("d.wav", NonCommercial),
    ] {
        lib.set(&[&lib.card(name).asset_id], Some(preset)).unwrap();
    }
    let query = json!({"copyright_statuses":["copyright_free", "licensed_with_cert", null]});
    for (offset, expected) in [
        (0, Some("a.wav")),
        (1, Some("b.mp4")),
        (2, Some("c.wav")),
        (3, None),
    ] {
        let page = lib.page(query.clone(), offset, 1);
        assert_eq!(page.total, 3);
        assert_eq!(
            page.items.first().and_then(|row| row.file_name.as_deref()),
            expected
        );
    }
    let mut by_kind = query;
    by_kind["media_kinds"] = json!(["audio"]);
    let page = lib.page(by_kind, 0, 10);
    assert_eq!(page.total, 2);
    let [first, second] = page.items.as_slice() else {
        panic!("expected two audio assets")
    };
    assert_eq!(first.file_name.as_deref(), Some("a.wav"));
    assert_eq!(second.file_name.as_deref(), Some("c.wav"));
    assert_eq!(lib.page(json!({"copyright_statuses":[]}), 0, 10).total, 5);
}

#[test]
fn moved_bytes_keep_the_badge_but_a_new_version_at_the_same_path_does_not_inherit_it() {
    let lib = Library::new();
    let original = lib.root.join("original.mp4");
    let renamed = lib.root.join("sub").join("renamed.mp4");
    fs::create_dir(renamed.parent().unwrap()).unwrap();
    fs::write(&original, b"unique video bytes").unwrap();
    lib.scan();
    let id = lib.card("original.mp4").asset_id;
    lib.set(&[&id], Some(AttributionRequired)).unwrap();
    fs::rename(&original, &renamed).unwrap();
    assert_eq!(lib.scan().rebound, 1);
    let after_move = lib.card("renamed.mp4");
    assert_eq!(after_move.asset_id, id);
    assert_eq!(after_move.copyright_status, Some(AttributionRequired));

    fs::write(&renamed, b"different bytes and size at the same path").unwrap();
    lib.scan();
    let replacement = lib.card("renamed.mp4");
    assert_ne!(replacement.asset_id, id);
    assert_eq!(replacement.copyright_status, None);
    assert_eq!(
        status(&Connection::open(lib.state.db.path()).unwrap(), &id),
        Some(AttributionRequired)
    );
}
