// 职责：用可控时钟验证实况队列在丢失、重试和停机时的调度。
// 输入：合成原生通知、归档路径及工作结果。
// 输出：根级对账不丢失、不饿死且在噪声下有界的回归证据。
use super::{
    pending::{DEBOUNCE, MAX_PENDING},
    *,
};
use crate::media::{live_index::Retry, live_watch::Notice};
use std::{path::Path, time::Duration};

fn root(leaf: &str) -> PathBuf {
    #[cfg(windows)]
    let volume = r"C:\";
    #[cfg(not(windows))]
    let volume = "/";
    Path::new(volume).join(leaf)
}

fn mounted(roots: &[&Path]) -> Pending {
    let mut pending = Pending::default();
    pending.set_roots(
        roots
            .iter()
            .map(|path| (paths::path_key(path).unwrap(), path.to_path_buf()))
            .collect(),
    );
    pending
}

fn notice(pending: &mut Pending, root: &Path, path: &str, old: Option<&str>, now: Instant) {
    assert!(pending.notice(
        Notice::Path {
            root: root.to_owned(),
            path: root.join(path),
            renamed_from: old.map(|old| root.join(old)),
            modified_only: false,
        },
        now
    ));
}

fn loss(pending: &mut Pending, root: &Path, now: Instant) {
    assert!(pending.notice(
        Notice::Rescan {
            root: root.to_owned()
        },
        now
    ));
}

fn deadline(pending: &mut Pending, now: Instant) -> Instant {
    match pending.next(now) {
        Next::Sleep(due) => due,
        _ => panic!("expected a future deadline"),
    }
}

fn take_root(pending: &mut Pending, now: Instant, expected: &Path) -> String {
    let Next::Root(root_key, root_path) = pending.next(now) else {
        panic!("expected a root reconciliation")
    };
    assert_eq!(root_path, expected);
    root_key
}

#[test]
fn old_side_cannot_run_before_rename_and_writes_cannot_erase_pair() {
    let root = root("rename");
    let now = Instant::now();
    let mut pending = mounted(&[&root]);
    notice(&mut pending, &root, "origin.wav", None, now);
    let later = now + Duration::from_millis(100);
    notice(&mut pending, &root, "dest.wav", Some("origin.wav"), later);
    let later = later + Duration::from_millis(80);
    notice(&mut pending, &root, "dest.wav", None, later);
    assert_eq!(deadline(&mut pending, now + DEBOUNCE), later + DEBOUNCE);
    let Next::Path(_, job) = pending.next(later + DEBOUNCE) else {
        panic!("expected paired rename")
    };
    assert_eq!(job.path, root.join("dest.wav"));
    assert_eq!(job.renamed_from, Some(root.join("origin.wav")));
    let Next::Path(_, job) = pending.next(later + DEBOUNCE) else {
        panic!("expected old-side event")
    };
    assert_eq!(job.path, root.join("origin.wav"));
}

#[test]
fn os_loss_and_queue_full_coalesce_only_the_affected_root() {
    let other = root("other");
    let affected = root("affected");
    let now = Instant::now();
    let mut pending = mounted(&[&other, &affected]);
    for i in 0..MAX_PENDING {
        notice(&mut pending, &other, &format!("{i}.wav"), None, now);
    }
    let filed = affected.join("filed.wav");
    let key = paths::path_key(&filed).unwrap();
    let root = pending.root_for(&key).unwrap();
    assert!(pending.filed(key, filed, (root, None), now));
    for i in 0..100 {
        notice(
            &mut pending,
            &affected,
            &format!("dropped-{i}.wav"),
            None,
            now,
        );
        loss(&mut pending, &affected, now);
    }
    let paths_due = now + DEBOUNCE;
    for _ in 0..MAX_PENDING {
        let Next::Path(_, job) = pending.next(paths_due) else {
            panic!("admitted work must not be evicted")
        };
        assert!(job.path.starts_with(&other));
    }
    let due = deadline(&mut pending, paths_due);
    let key = take_root(&mut pending, due, &affected);
    pending.root_result(&key, false, due);
    assert!(matches!(
        pending.next(due + Duration::from_secs(600)),
        Next::Stop
    ));
}

#[test]
fn noisy_roots_have_a_fixed_deadline_and_one_trailing_pass_during_scan() {
    let root = root("live");
    let now = Instant::now();
    let mut pending = mounted(&[&root]);
    loss(&mut pending, &root, now);
    let due = deadline(&mut pending, now);
    for i in 1..100 {
        loss(&mut pending, &root, now + Duration::from_millis(i));
    }
    assert_eq!(deadline(&mut pending, now), due);
    let key = take_root(&mut pending, due, &root);
    for _ in 0..10 {
        loss(&mut pending, &root, due);
    }
    let completed = due + Duration::from_secs(1);
    pending.root_result(&key, false, completed);
    let trailing = deadline(&mut pending, completed);
    assert!(trailing > completed);
    let key = take_root(&mut pending, trailing, &root);
    pending.root_result(&key, false, trailing);
    assert!(matches!(pending.next(trailing), Next::Stop));
}

#[test]
fn retry_cannot_be_silently_lost_to_queue_saturation() {
    let busy = root("busy");
    let other = root("fill");
    let now = Instant::now();
    let mut pending = mounted(&[&busy, &other]);
    notice(&mut pending, &busy, "busy.wav", None, now);
    let moved = now + DEBOUNCE;
    let Next::Path(key, job) = pending.next(moved) else {
        panic!("expected retry fixture")
    };
    for i in 0..MAX_PENDING {
        notice(&mut pending, &other, &format!("{i}.wav"), None, moved);
    }
    pending.path_result(key, job, Some(Retry::Busy), moved);
    let paths_due = moved + DEBOUNCE;
    for _ in 0..MAX_PENDING {
        assert!(matches!(pending.next(paths_due), Next::Path(_, _)));
    }
    let due = deadline(&mut pending, paths_due);
    take_root(&mut pending, due, &busy);
}

#[test]
fn loss_and_rejected_paths_reconcile_real_disk() {
    use std::fs;

    use crate::{cancel::CancelToken, state::AppState};

    let temp = tempfile::Builder::new()
        .prefix("clipex-live-loss-")
        .tempdir()
        .unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("library");
    fs::create_dir(&root).unwrap();
    let state = AppState::open(base.join("data"), None).unwrap();
    let id = state.db.add_root(&root, &state.data_dir).unwrap().root_id;
    let source = root.join("gone.wav");
    fs::write(&source, b"initial bytes").unwrap();
    let cancel = CancelToken::new();
    live_index::reconcile_root(&state, &root, &cancel).unwrap();
    fs::remove_file(source).unwrap();
    fs::write(root.join("dropped.wav"), b"other bytes").unwrap();

    let now = Instant::now();
    let mut pending = mounted(&[&root]);
    for i in 0..MAX_PENDING {
        notice(&mut pending, &root, &format!("{i}.wav"), None, now);
    }
    notice(&mut pending, &root, "dropped.wav", None, now);
    loss(&mut pending, &root, now);
    let paths_due = now + DEBOUNCE;
    for _ in 0..MAX_PENDING {
        let Next::Path(_, job) = pending.next(paths_due) else {
            panic!("expected admitted path")
        };
        assert!(matches!(
            live_index::apply_notice(
                &state,
                &job.path,
                job.renamed_from.as_deref(),
                job.modified_only
            ),
            Ok(live_index::Change::None)
        ));
    }
    let due = deadline(&mut pending, paths_due);
    let key = take_root(&mut pending, due, &root);
    assert_eq!(
        live_index::reconcile_root(&state, &root, &cancel),
        Ok(Some(id))
    );
    pending.root_result(&key, false, due);
    assert!(matches!(pending.next(due), Next::Stop));
    let rows = state.db.scan_snapshot().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .any(|row| row.rel_path == "gone.wav" && row.missing));
    assert!(rows
        .iter()
        .any(|row| row.rel_path == "dropped.wav" && !row.missing));
}

#[test]
fn root_failure_backs_off_and_unmount_clears_retries() {
    let root = root("unmount");
    let now = Instant::now();
    let mut pending = mounted(&[&root]);
    loss(&mut pending, &root, now);
    let first = deadline(&mut pending, now);
    let key = take_root(&mut pending, first, &root);
    pending.root_result(&key, true, first);
    let second = deadline(&mut pending, first);
    loss(&mut pending, &root, first);
    assert_eq!(deadline(&mut pending, first), second);
    let key = take_root(&mut pending, second, &root);
    pending.root_result(&key, true, second);
    let third = deadline(&mut pending, second);
    assert!(third - second > second - first);
    pending.set_roots(HashMap::new());
    assert!(matches!(pending.next(third), Next::Stop));
    assert!(!pending.notice(Notice::Rescan { root }, third));
}
