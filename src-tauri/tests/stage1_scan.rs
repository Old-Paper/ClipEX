// 职责：验证阶段 1 的本地素材扫描、身份重绑和卡片查询。
// 输入：临时挂载根、真实 PNG、损坏 MP4 及用户手写备注。
// 输出：核对增量计数、缩略图、重绑保护和路径解析的集成测试断言。
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clipex_lib::cancel::CancelToken;
use clipex_lib::hooks::HookSubscriber;
use clipex_lib::media::{fast_fingerprint, scan_root};
use clipex_lib::models::{MediaType, ThumbStatus};
use image::{GenericImageView, ImageFormat, ImageReader, Rgb, RgbImage};
use rusqlite::{params, TransactionBehavior};

#[path = "support/stage1.rs"]
mod support;
use support::Library;

#[derive(Default)]
struct IndexedEvents(Mutex<Vec<String>>);

impl HookSubscriber for IndexedEvents {
    fn on_asset_indexed(&self, asset_id: &str, _: &CancelToken) {
        self.0.lock().unwrap().push(asset_id.to_owned());
    }
}

#[test]
fn scan_generates_webp_and_rehashes_only_when_forced() {
    let mut lib = Library::new();
    let events = Arc::new(IndexedEvents::default());
    lib.state.hooks.subscribe(events.clone());
    let png = lib.root.join("风景.PNG");
    RgbImage::from_pixel(640, 360, Rgb([20, 100, 230]))
        .save_with_format(&png, ImageFormat::Png)
        .unwrap();
    let original = fs::read(&png).unwrap();
    let mp4 = lib.root.join("broken.mp4");
    fs::write(&mp4, b"not an MP4 container").unwrap();

    let first = lib.scan(false);
    assert_eq!(first.files_seen, 2);
    assert_eq!(first.files_hashed, 2);
    assert_eq!(first.indexed, 2);
    assert_eq!(first.unchanged, 0);
    let image = lib.card("风景.PNG");
    let video = lib.card("broken.mp4");
    assert_eq!((image.width, image.height), (Some(640), Some(360)));
    assert_eq!(image.media_type, Some(MediaType::Image));
    assert_eq!(image.ext.as_deref(), Some("png"));
    assert_eq!(image.thumb_status, Some(ThumbStatus::Ready));
    assert_eq!(video.media_type, Some(MediaType::Video));
    assert_eq!(video.ext.as_deref(), Some("mp4"));
    let (status, counts) = if first.ffmpeg_available {
        (ThumbStatus::Failed, (0, 1))
    } else {
        (ThumbStatus::Pending, (1, 0))
    };
    assert_eq!(video.thumb_status, Some(status));
    assert_eq!((first.thumbs_pending, first.thumbs_failed), counts);
    assert!(video.thumb_rel_path.is_none());
    assert_eq!(
        (video.width, video.height, video.duration_ms),
        (None, None, None)
    );

    let path = lib
        .state
        .db
        .resolve_asset_path(&image.asset_id, &lib.state.data_dir)
        .unwrap();
    assert_eq!(Path::new(&path.abs_path), png.canonicalize().unwrap());
    let rel = image.thumb_rel_path.as_deref().unwrap();
    let thumb = PathBuf::from(path.thumb_abs_path.unwrap());
    let cache_file = lib
        .state
        .data_dir
        .join("thumbs")
        .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    assert_eq!(thumb, cache_file.canonicalize().unwrap());
    let reader = ImageReader::open(&thumb)
        .unwrap()
        .with_guessed_format()
        .unwrap();
    assert_eq!(reader.format(), Some(ImageFormat::WebP));
    assert_eq!(reader.decode().unwrap().dimensions(), (320, 180));
    assert_eq!(fs::read(&png).unwrap(), original);
    assert_eq!(fs::read(&mp4).unwrap().as_slice(), b"not an MP4 container");
    let mut ids = events.0.lock().unwrap().clone();
    ids.sort();
    let mut expected = [image.asset_id.clone(), video.asset_id.clone()];
    expected.sort();
    assert_eq!(ids, expected);

    let incremental = lib.scan(false);
    assert_eq!(
        (
            incremental.files_seen,
            incremental.files_hashed,
            incremental.unchanged
        ),
        (2, 0, 2)
    );
    let forced = lib.scan(true);
    assert_eq!(
        (forced.files_hashed, forced.unchanged, forced.indexed),
        (2, 0, 2)
    );
    assert_eq!(forced.rebound, 0);
    assert_eq!(lib.card("风景.PNG").asset_id, image.asset_id);
    assert_eq!(lib.card("broken.mp4").asset_id, video.asset_id);
}

#[test]
fn moving_and_renaming_a_unique_file_preserves_its_identity_and_user_edits() {
    let lib = Library::new();
    let original = lib.root.join("old.txt");
    fs::write(&original, b"unique bytes for one-to-one matching").unwrap();
    let fingerprint = fast_fingerprint(&original).unwrap();
    assert_eq!(lib.scan(false).indexed, 1);
    let before = lib.card("old.txt");
    let asset_id = before.asset_id.clone();
    let device_id = lib.state.device_id.clone();
    let note = "手写备注：保留原文 **不覆盖**";
    lib.state
        .db
        .writer()
        .execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "UPDATE assets SET rating = 5 WHERE asset_id = ?1",
                [&asset_id],
            )?;
            tx.execute(
                "INSERT INTO notes (asset_id, body, updated_at, device_id) VALUES (?1, ?2, 42, ?3)",
                params![asset_id, note, device_id],
            )?;
            tx.commit()
        })
        .unwrap();

    let renamed = lib.root.join("子目录").join("renamed.txt");
    fs::create_dir(renamed.parent().unwrap()).unwrap();
    fs::rename(&original, &renamed).unwrap();
    assert_eq!(fast_fingerprint(&renamed).unwrap(), fingerprint);
    assert!(lib
        .state
        .db
        .resolve_asset_path(&before.asset_id, &lib.state.data_dir)
        .is_err());
    let summary = lib.scan(false);
    assert_eq!((summary.rebound, summary.ambiguous), (1, 0));

    let after = lib.card("renamed.txt");
    assert_eq!(after.asset_id, before.asset_id);
    assert_eq!(after.rating, 5);
    assert!(after.has_note);
    let resolved = lib
        .state
        .db
        .resolve_asset_path(&after.asset_id, &lib.state.data_dir)
        .unwrap();
    assert_eq!(
        Path::new(&resolved.abs_path),
        renamed.canonicalize().unwrap()
    );
    let reader = rusqlite::Connection::open_with_flags(
        lib.state.db.path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let count: i64 = reader
        .query_row("SELECT count(*) FROM assets", [], |row| row.get(0))
        .unwrap();
    let stored: (String, i64, String) = reader
        .query_row(
            "SELECT body, updated_at, device_id FROM notes WHERE asset_id = ?1",
            [&after.asset_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(stored, (note.to_owned(), 42, lib.state.device_id.clone()));
}

#[test]
fn duplicates_never_steal_live_or_ambiguous_missing_identities() {
    let lib = Library::new();
    let a = lib.root.join("a.txt");
    let b = lib.root.join("b.txt");
    let c = lib.root.join("c.txt");
    let d = lib.root.join("d.txt");
    fs::write(&a, b"duplicate bytes").unwrap();
    lib.scan(false);
    let a_id = lib.card("a.txt").asset_id;

    fs::copy(&a, &b).unwrap();
    let copied = lib.scan(false);
    let b_id = lib.card("b.txt").asset_id;
    assert_eq!(copied.rebound, 0);
    assert_ne!(a_id, b_id);
    assert_eq!(lib.card("a.txt").asset_id, a_id);

    fs::rename(&a, &c).unwrap();
    let with_live_duplicate = lib.scan(false);
    let c_id = lib.card("c.txt").asset_id;
    assert_eq!(
        (with_live_duplicate.rebound, with_live_duplicate.ambiguous),
        (0, 1)
    );
    assert_ne!(c_id, a_id);
    assert_ne!(c_id, b_id);
    assert_eq!(lib.card("b.txt").asset_id, b_id);

    fs::remove_file(&b).unwrap();
    fs::rename(&c, &d).unwrap();
    let with_missing_duplicates = lib.scan(false);
    assert_eq!(
        (
            with_missing_duplicates.rebound,
            with_missing_duplicates.ambiguous
        ),
        (0, 1)
    );
    let d_id = lib.card("d.txt").asset_id;
    assert!(![&a_id, &b_id, &c_id].contains(&&d_id));
    assert_eq!(lib.page(None, None, 0, 10).total, 1);
    for missing in [&a_id, &b_id, &c_id] {
        let error = lib
            .state
            .db
            .resolve_asset_path(missing, &lib.state.data_dir)
            .unwrap_err();
        assert_eq!(error.code, "asset_not_found");
    }
}

#[test]
fn cards_apply_root_and_media_filters_before_paginating() {
    let lib = Library::new();
    let other = lib.root.with_file_name("other");
    fs::create_dir(&other).unwrap();
    let mount = lib.state.db.add_root(&other, &lib.state.data_dir).unwrap();
    for (name, value) in [("a.png", 1), ("b.png", 2)] {
        RgbImage::from_pixel(3, 5, Rgb([value, 0, 0]))
            .save(lib.root.join(name))
            .unwrap();
    }
    fs::write(lib.root.join("misc.txt"), b"unrelated text").unwrap();
    RgbImage::from_pixel(3, 5, Rgb([3, 0, 0]))
        .save(other.join("c.png"))
        .unwrap();
    lib.scan(false);
    scan_root(&lib.state, &mount.root_id, false, &CancelToken::new()).unwrap();

    assert_eq!(lib.page(None, None, 0, 10).total, 4);
    assert_eq!(lib.page(None, Some(MediaType::Image), 0, 10).total, 3);
    let first = lib.page(Some(&lib.root_id), Some(MediaType::Image), 0, 1);
    let second = lib.page(Some(&lib.root_id), Some(MediaType::Image), 1, 1);
    let past_end = lib.page(Some(&lib.root_id), Some(MediaType::Image), 2, 1);
    for page in [&first, &second, &past_end] {
        assert_eq!(page.total, 2);
    }
    assert_eq!((first.items.len(), second.items.len()), (1, 1));
    assert!(past_end.items.is_empty());
    let both = lib.page(Some(&lib.root_id), Some(MediaType::Image), 0, 2);
    assert_eq!(both.items.len(), 2);
    assert_eq!(first.items[0].asset_id, both.items[0].asset_id);
    assert_eq!(second.items[0].asset_id, both.items[1].asset_id);
    let mut names = [
        first.items[0].file_name.as_deref().unwrap(),
        second.items[0].file_name.as_deref().unwrap(),
    ];
    names.sort();
    assert_eq!(names, ["a.png", "b.png"]);
    let outside = lib.page(Some(&mount.root_id), Some(MediaType::Image), 0, 10);
    assert_eq!((outside.total, outside.items.len()), (1, 1));
    assert_eq!(outside.items[0].file_name.as_deref(), Some("c.png"));
}
