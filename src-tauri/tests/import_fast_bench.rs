// 职责：测量真实快速索引并验证第一阶段事务、占位卡片和增量合同。
// 输入：既有隔离库夹具中的 2,000 个合成 PNG，不启动后台补齐或桌面。
// 输出：BENCH_2000_MS 及实际批大小、零指纹／缩略图和重扫证据。
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ffi::{c_char, c_int, c_void, CStr},
    fs,
    io::Cursor,
    time::{Duration, Instant},
};

use clipex_lib::{
    cancel::CancelToken,
    media::scan_root_fast,
    models::{MediaType, ScanSummary, ThumbStatus},
};
use image::{ImageFormat, Rgb, RgbImage};
use rusqlite::{ffi, Connection, OpenFlags};

#[allow(dead_code)] // Share the temporary library without invoking the synchronous legacy scan.
#[path = "support/stage1.rs"]
mod support;
use support::Library;

const FILES: u32 = 2_000;
const PAGE: u32 = 200;
const TARGET: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BatchProbe {
    pending_inserts: usize,
    pending_updates: usize,
    insert_tx: usize,
    insert_rows: [usize; 4],
    metadata_tx: usize,
    metadata_rows: [usize; 4],
    rollbacks: usize,
}

// The fixture has a dedicated writer thread and no worker. Register callbacks only on that
// connection; writer-thread TLS avoids pointers to borrowed test state across SQLite callbacks.
thread_local! {
    static PROBE: Cell<BatchProbe> = Cell::new(BatchProbe::default());
}

unsafe extern "C" fn count_location_write(
    _: *mut c_void,
    op: c_int,
    _: *const c_char,
    table: *const c_char,
    _: i64,
) {
    // SAFETY: SQLite supplies a valid NUL-terminated table name for the callback's duration.
    if unsafe { CStr::from_ptr(table) }.to_bytes() == b"locations" {
        match op {
            ffi::SQLITE_INSERT => update_probe(|p| p.pending_inserts += 1),
            ffi::SQLITE_UPDATE => update_probe(|p| p.pending_updates += 1),
            _ => (),
        }
    }
}

unsafe extern "C" fn record_commit(_: *mut c_void) -> c_int {
    update_probe(|p| {
        if p.pending_inserts > 0 {
            if let Some(rows) = p.insert_rows.get_mut(p.insert_tx) {
                *rows = p.pending_inserts;
            }
            p.insert_tx += 1;
        } else {
            if let Some(rows) = p.metadata_rows.get_mut(p.metadata_tx) {
                *rows = p.pending_updates;
            }
            p.metadata_tx += 1;
        }
        p.pending_inserts = 0;
        p.pending_updates = 0;
    });
    0 // Observe without vetoing the commit.
}

unsafe extern "C" fn record_rollback(_: *mut c_void) {
    update_probe(|p| {
        p.rollbacks += 1;
        p.pending_inserts = 0;
        p.pending_updates = 0;
    });
}

fn update_probe(update: impl FnOnce(&mut BatchProbe)) {
    let _ = PROBE.try_with(|cell| {
        let mut probe = cell.get();
        update(&mut probe);
        cell.set(probe);
    });
}

fn set_probe(conn: &Connection, enable: bool) {
    let context = std::ptr::null_mut();
    // SAFETY: The fixture owns the live connection on its writer thread. Hooks use only
    // that thread's TLS, don't execute SQL or unwind, and are removed before closing it.
    unsafe {
        let db = conn.handle();
        ffi::sqlite3_update_hook(db, enable.then_some(count_location_write), context);
        ffi::sqlite3_commit_hook(db, enable.then_some(record_commit), context);
        ffi::sqlite3_rollback_hook(db, enable.then_some(record_rollback), context);
    }
}

fn fixture_files(lib: &Library) -> (BTreeSet<String>, String) {
    let mut png = Cursor::new(Vec::new());
    RgbImage::from_pixel(32, 18, Rgb([20, 40, 60]))
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let mut expected = BTreeSet::new();
    for dir in 0..4 {
        let folder = lib.root.join(format!("fixture-{dir}"));
        fs::create_dir(&folder).unwrap();
        for entry in 0..500 {
            let name = format!("clip-{dir}-{entry:03}.png");
            fs::write(folder.join(&name), &png).unwrap();
            assert!(expected.insert(name));
        }
    }
    (expected, png.len().to_string())
}

fn read_cards(lib: &Library, size: &str) -> BTreeMap<String, String> {
    let mut cards = BTreeMap::new();
    for offset in (0..FILES).step_by(PAGE as usize) {
        let page = lib.page(Some(&lib.root_id), None, offset, PAGE);
        assert_eq!(page.total, u64::from(FILES));
        assert_eq!(page.items.len(), PAGE as usize);
        for card in page.items {
            assert_eq!(card.media_type, Some(MediaType::Image));
            assert_eq!(card.ext.as_deref(), Some("png"));
            assert_eq!(card.size_bytes.as_deref(), Some(size));
            assert_eq!(card.thumb_status, Some(ThumbStatus::Pending));
            assert_eq!(card.thumb_rel_path, None);
            assert_eq!(
                (card.width, card.height, card.duration_ms),
                (None, None, None)
            );
            assert!(cards
                .insert(card.file_name.unwrap(), card.asset_id)
                .is_none());
        }
    }
    cards
}

fn assert_storage(lib: &Library) {
    assert_eq!(lib.state.db.health().unwrap().journal_mode, "wal");
    let db =
        Connection::open_with_flags(lib.state.db.path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let counts: (u32, u32, u32, u32) = db
        .query_row(
            "SELECT (SELECT count(*) FROM assets),
                    (SELECT count(*) FROM locations),
                    (SELECT count(*) FROM assets WHERE fingerprint = 'pending'),
                    (SELECT count(*) FROM media_meta
                      WHERE thumb_status = 'pending' AND thumb_rel_path IS NULL)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(counts, (FILES, FILES, FILES, FILES));
    match fs::read_dir(lib.state.data_dir.join("thumbs")) {
        Ok(mut entries) => assert!(entries.next().is_none(), "phase one wrote a cache entry"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => panic!("could not inspect isolated thumbnail cache: {error}"),
    }
}

#[test]
fn fast_import_2000_commits_four_batches_without_enrichment() {
    let lib = Library::new();
    let (expected, size) = fixture_files(&lib);
    let writer = lib.state.db.writer();
    writer
        .execute(|conn| {
            set_probe(conn, true);
            Ok(())
        })
        .unwrap();

    let cancel = CancelToken::new();
    let start = Instant::now();
    let first = scan_root_fast(&lib.state, &lib.root_id, false, &cancel).unwrap();
    let elapsed = start.elapsed();
    let probe = writer.execute(|_| Ok(PROBE.with(Cell::get))).unwrap();
    assert_eq!(
        probe,
        BatchProbe {
            insert_tx: 4,
            insert_rows: [500; 4],
            metadata_tx: 4,
            metadata_rows: [500; 4],
            ..BatchProbe::default()
        }
    );
    assert_eq!(
        first,
        ScanSummary {
            files_seen: FILES,
            indexed: FILES,
            thumbs_pending: FILES,
            complete: true,
            ..ScanSummary::default()
        }
    );
    let before = read_cards(&lib, &size);
    assert!(
        before.keys().eq(expected.iter()),
        "the indexed filenames differ from the fixture"
    );
    assert_storage(&lib);

    let second = scan_root_fast(&lib.state, &lib.root_id, false, &cancel).unwrap();
    let end = writer
        .execute(|conn| {
            set_probe(conn, false);
            Ok(PROBE.with(Cell::get))
        })
        .unwrap();
    assert_eq!(
        end, probe,
        "an unchanged scan should not write transactions"
    );
    assert_eq!(
        second,
        ScanSummary {
            files_seen: FILES,
            unchanged: FILES,
            thumbs_pending: FILES,
            complete: true,
            ..ScanSummary::default()
        }
    );
    assert_eq!(read_cards(&lib, &size), before);
    assert_storage(&lib);

    let within_target = elapsed <= TARGET;
    println!(
        "BENCH_2000_MS={:.3} INSERT_BATCHES={:?} ELIGIBILITY_BATCHES={:?} TOTAL_TX={} INDEXED={} HASHED={} THUMBS_CREATED=0 WAL=wal RESCAN_TX={} RESCAN_INDEXED={} RESCAN_UNCHANGED={} WITHIN_3S={}",
        elapsed.as_secs_f64() * 1_000.0,
        probe.insert_rows, probe.metadata_rows, probe.insert_tx + probe.metadata_tx,
        first.indexed, first.files_hashed,
        end.insert_tx + end.metadata_tx - probe.insert_tx - probe.metadata_tx,
        second.indexed, second.unchanged, within_target,
    );
    // CI and full-suite contention are outside the contract. Enforce the target on a quiet host.
    if std::env::var("CLIPEX_ENFORCE_IMPORT_BENCH").as_deref() == Ok("1") {
        assert!(
            within_target,
            "2,000-file fast index took {elapsed:?} (target ≤3s)"
        );
    }
}
