// 职责：回归站点快存的持久化防重与失败后的原子清理。
// 输入：彼此隔离的临时库、合成媒体和测试专用 SQLite 触发器。
// 输出：磁盘、索引、版权记录及重试结果的一致性断言。
use super::*;
use std::thread;

fn saved(outcome: sniffed::FileOutcome) -> (String, PathBuf) {
    let sniffed::FileOutcome::Saved((id, _, path)) = outcome else {
        panic!("expected new publication, got {outcome:?}");
    };
    (id, path)
}

fn counts(state: &AppState) -> (usize, usize, usize, usize) {
    state
        .db
        .read(|conn| {
            Ok(conn.query_row(
                "SELECT (SELECT count(*) FROM assets), (SELECT count(*) FROM locations),
                        (SELECT count(*) FROM media_meta), (SELECT count(*) FROM asset_rights)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?)
        })
        .unwrap()
}

#[test]
fn concurrent_saves_and_reopened_database_keep_the_first_asset() {
    let (temp, state, library, target) = fixture();
    let cancel = CancelToken::new();
    let (a, b) = thread::scope(|scope| {
        let a =
            scope.spawn(|| stage_content(&state, target.clone(), SOURCE, &wav(), true, &cancel));
        let b =
            scope.spawn(|| stage_content(&state, target.clone(), SOURCE, &wav(), true, &cancel));
        (a.join().unwrap().unwrap(), b.join().unwrap().unwrap())
    });
    let (id, duplicate_id) = match (a, b) {
        (
            sniffed::FileOutcome::Saved((id, _, _)),
            sniffed::FileOutcome::Duplicate(duplicate_id),
        )
        | (
            sniffed::FileOutcome::Duplicate(duplicate_id),
            sniffed::FileOutcome::Saved((id, _, _)),
        ) => (id, duplicate_id),
        pair => panic!("expected exactly one new file and one duplicate, got {pair:?}"),
    };
    assert_eq!(id, duplicate_id);
    assert_eq!(fs::read_dir(&library).unwrap().count(), 1);
    assert_eq!(counts(&state), (1, 1, 1, 1));
    drop(state);
    let state = AppState::open(temp.path().canonicalize().unwrap().join("data"), None).unwrap();
    let outcome = stage_content(
        &state,
        target,
        "https://www.myinstants.com/instant/fixture/?another=value#new",
        &wav(),
        true,
        &cancel,
    )
    .unwrap();
    assert!(matches!(outcome, sniffed::FileOutcome::Duplicate(existing) if existing == id));
    assert_eq!(counts(&state), (1, 1, 1, 1));
}

#[test]
fn scope_is_same_target_and_page_without_confusing_same_name_or_sample() {
    let (_temp, state, library, target) = fixture();
    let cancel = CancelToken::new();
    let mut bytes = wav();
    // Expand the PCM data beyond the sampled head and tail, keeping a valid WAV.
    bytes.resize(4 * 64 * 1024, 0);
    let size = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&(size - 8).to_le_bytes());
    bytes[40..44].copy_from_slice(&(size - 44).to_le_bytes());
    let (first_id, first_path) =
        saved(stage_content(&state, target.clone(), SOURCE, &bytes, true, &cancel).unwrap());
    let mut different = bytes.clone();
    different[2 * 64 * 1024] = 123;
    let (second_id, second_path) =
        saved(stage_content(&state, target.clone(), SOURCE, &different, true, &cancel).unwrap());
    assert_ne!(first_id, second_id);
    assert_ne!(first_path, second_path);
    assert_eq!(fs::read(&first_path).unwrap(), bytes);
    assert_eq!(fs::read(&second_path).unwrap(), different);
    assert_eq!(
        crate::media::fingerprint::fast_fingerprint(&first_path).unwrap(),
        crate::media::fingerprint::fast_fingerprint(&second_path).unwrap()
    );

    let other = "https://www.myinstants.com/instant/other/";
    let (other_id, _) =
        saved(stage_content(&state, target.clone(), other, &bytes, true, &cancel).unwrap());
    assert_ne!(first_id, other_id);
    let subdir = library.join("another");
    fs::create_dir(&subdir).unwrap();
    let mut other_target = target.clone();
    other_target.rel_dir = "another".into();
    let (dir_id, dir_path) =
        saved(stage_content(&state, other_target, SOURCE, &bytes, true, &cancel).unwrap());
    assert_ne!(first_id, dir_id);
    assert_eq!(dir_path.parent(), Some(subdir.as_path()));
    let (public_id, _) =
        saved(stage_content(&state, target, SOURCE, &bytes, false, &cancel).unwrap());
    assert_ne!(first_id, public_id);
    assert_eq!(counts(&state), (5, 5, 5, 5));
}

#[test]
fn a_replaced_or_missing_indexed_file_is_not_a_duplicate() {
    let (_temp, state, library, target) = fixture();
    let cancel = CancelToken::new();
    let (first_id, first_path) = stage(&state, target.clone(), &cancel).unwrap();
    let mut different = wav();
    different[100] ^= 1;
    fs::write(&first_path, &different).unwrap();
    let (second_id, second_path) = stage(&state, target.clone(), &cancel).unwrap();
    assert_ne!(first_id, second_id);
    assert_eq!(fs::read(&first_path).unwrap(), different);
    fs::remove_file(&second_path).unwrap();
    let (third_id, third_path) = stage(&state, target, &cancel).unwrap();
    assert_ne!(second_id, third_id);
    assert_ne!(second_path, third_path);
    assert_eq!(fs::read(&third_path).unwrap(), wav());
    assert_eq!(fs::read_dir(&library).unwrap().count(), 2);
}

#[test]
fn sqlite_failure_rolls_back_the_publication_and_clean_retry_saves_once() {
    let (_temp, state, library, target) = fixture();
    let cancel = CancelToken::new();
    let original = library.join("media_NUL.wav");
    fs::write(&original, b"keep this file").unwrap();
    state
        .db
        .writer()
        .execute(|conn| {
            conn.execute_batch(
                "CREATE TEMP TRIGGER inject_archive_failure BEFORE INSERT ON media_meta
            BEGIN SELECT RAISE(ABORT, 'injected archive failure'); END;",
            )
        })
        .unwrap();
    assert!(stage(&state, target.clone(), &cancel).is_err());
    assert_eq!(counts(&state), (0, 0, 0, 0));
    assert_eq!(fs::read_dir(&library).unwrap().count(), 1);
    assert_eq!(fs::read(&original).unwrap(), b"keep this file");
    state
        .db
        .writer()
        .execute(|conn| conn.execute_batch("DROP TRIGGER inject_archive_failure;"))
        .unwrap();
    let (id, path) = stage(&state, target.clone(), &cancel).unwrap();
    let outcome = stage_content(&state, target, SOURCE, &wav(), true, &cancel).unwrap();
    assert!(matches!(outcome, sniffed::FileOutcome::Duplicate(existing) if existing == id));
    assert_eq!(counts(&state), (1, 1, 1, 1));
    assert_eq!(fs::read_dir(&library).unwrap().count(), 2);
    assert_eq!(fs::read(&original).unwrap(), b"keep this file");
    assert_eq!(fs::read(&path).unwrap(), wav());
}
