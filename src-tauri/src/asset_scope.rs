// 职责：管理 asset 协议的运行时目录放行，只放行重新验证过的挂载根。
// 输入：数据库中的挂载根（显示路径 + 规范键）、应用私有目录与 Tauri asset scope。
// 输出：放行/跳过报告；拒绝私有目录重叠、重解析点、离线与键漂移的根。
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::db::{AppDb, MediaRoot};
use crate::folders::paths::PinnedDir;
use crate::media::paths::{current_root, keys_overlap, path_key, reject_private_overlap};
use crate::models::IpcError;

/// Narrow seam over `tauri::scope::fs::Scope` so the decision logic is unit-testable.
pub trait DirectoryAllower {
    fn allow_recursive(&self, dir: &Path) -> Result<(), IpcError>;
}

impl DirectoryAllower for tauri::scope::fs::Scope {
    fn allow_recursive(&self, dir: &Path) -> Result<(), IpcError> {
        self.forbid_directory(dir.join(crate::folders::TRASH_DIR), true)
            .and_then(|()| self.allow_directory(dir, true))
            .map_err(|err| IpcError::new("scope_failed", err.to_string()))
    }
}

/// The Tauri scope only grows. Keep the exact granted spellings for revocation and
/// reject overlapping re-mounts until a new process creates a fresh scope.
#[derive(Default)]
pub(crate) struct RootScopeHistory {
    grants: Arc<Mutex<HashMap<String, BTreeSet<PathBuf>>>>,
    denied: Mutex<BTreeSet<String>>,
}

impl RootScopeHistory {
    pub(crate) fn track_grants(&self, scope: &tauri::scope::fs::Scope) {
        let grants = self.grants.clone();
        scope.listen(move |event| {
            if let tauri::scope::fs::Event::PathAllowed(dir) = event {
                if let Ok(key) = path_key(dir) {
                    grants
                        .lock()
                        .unwrap()
                        .entry(key)
                        .or_default()
                        .insert(dir.clone());
                }
            }
        });
    }

    pub(crate) fn check_mount(&self, key: &str) -> Result<(), IpcError> {
        if self
            .denied
            .lock()
            .unwrap()
            .iter()
            .any(|root| keys_overlap(root, key))
        {
            return Err(IpcError::new(
                "root_scope_restart_required",
                "请完全退出并重新启动 ClipEX，然后再挂载此目录。",
            ));
        }
        Ok(())
    }

    pub(crate) fn revoke(
        &self,
        key: &str,
        target: &Path,
        forbid: impl Fn(&Path) -> Result<(), IpcError>,
    ) -> Result<(), IpcError> {
        let mut dirs = self
            .grants
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .unwrap_or_default();
        dirs.insert(target.to_owned());
        self.denied.lock().unwrap().insert(key.to_owned());
        for dir in dirs {
            forbid(&dir)?;
        }
        Ok(())
    }
}

/// Mounted roots that were (re)validated and widened, plus the ones refused with a code.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ScopeReport {
    pub allowed: Vec<String>,
    pub skipped: Vec<(String, String)>,
}

/// Re-validate a persisted root immediately before widening the protocol scope.
/// `current_root` walks every ancestor without following reparse points and requires the
/// canonical key to equal the stored key, so a root swapped for a junction is refused.
pub(crate) fn scope_target(
    display_path: &str,
    path_key: &str,
    data_dir: &Path,
) -> Result<PathBuf, IpcError> {
    let root = current_root(display_path, path_key)?;
    reject_private_overlap(&root, data_dir)?;
    Ok(root)
}

fn grant_mount(
    root: &MediaRoot,
    data_dir: &Path,
    allower: &impl DirectoryAllower,
) -> Result<(), IpcError> {
    scope_target(&root.display_path, &root.path_key, data_dir)?;
    let checked = PinnedDir::root(root, data_dir)?;
    allower.allow_recursive(&checked.path)
}

/// Startup restore: the asset scope is in-memory only, so every launch re-adds verified roots.
/// Offline or tampered roots are skipped rather than failing the whole application start.
pub fn allow_mounted_roots(
    db: &AppDb,
    data_dir: &Path,
    allower: &impl DirectoryAllower,
) -> Result<ScopeReport, IpcError> {
    let mut report = ScopeReport::default();
    for root in db.mounted_roots()? {
        let outcome = grant_mount(&root, data_dir, allower);
        match outcome {
            Ok(()) => report.allowed.push(root.root_id),
            Err(err) => report.skipped.push((root.root_id, err.code)),
        }
    }
    Ok(report)
}

/// Widen the scope for one persisted root (after `add_root` or a successful rescan).
pub fn allow_root(
    db: &AppDb,
    data_dir: &Path,
    root_id: &str,
    allower: &impl DirectoryAllower,
) -> Result<(), IpcError> {
    let root = db
        .get_root(root_id)?
        .ok_or_else(|| IpcError::new("root_not_found", "Unknown mounted root"))?;
    grant_mount(&root, data_dir, allower)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::paths::path_key;
    use std::{cell::RefCell, fs};

    #[derive(Default)]
    struct Recorder {
        dirs: RefCell<Vec<PathBuf>>,
        fail: bool,
    }

    impl DirectoryAllower for Recorder {
        fn allow_recursive(&self, dir: &Path) -> Result<(), IpcError> {
            if self.fail {
                return Err(IpcError::new("scope_failed", "injected"));
            }
            self.dirs.borrow_mut().push(dir.to_path_buf());
            Ok(())
        }
    }

    struct Fixture {
        _temp: tempfile::TempDir,
        base: PathBuf,
        private: PathBuf,
        db: AppDb,
    }

    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let private = base.join("app");
        fs::create_dir_all(private.join("thumbs")).unwrap();
        let db = AppDb::open(&private.join("library.db")).unwrap();
        Fixture {
            _temp: temp,
            base,
            private,
            db,
        }
    }

    #[test]
    fn restores_only_online_verified_roots() {
        let fx = fixture();
        let live = fx.base.join("live");
        let gone = fx.base.join("gone");
        fs::create_dir(&live).unwrap();
        fs::create_dir(&gone).unwrap();
        let live_id = fx.db.add_root(&live, &fx.private).unwrap().root_id;
        let gone_id = fx.db.add_root(&gone, &fx.private).unwrap().root_id;
        fs::remove_dir(&gone).unwrap();

        let recorder = Recorder::default();
        let report = allow_mounted_roots(&fx.db, &fx.private, &recorder).unwrap();
        assert_eq!(report.allowed, [live_id.clone()]);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].0, gone_id);
        assert_eq!(*recorder.dirs.borrow(), [fs::canonicalize(&live).unwrap()]);

        allow_root(&fx.db, &fx.private, &live_id, &recorder).unwrap();
        assert_eq!(recorder.dirs.borrow().len(), 2);
        assert!(allow_root(&fx.db, &fx.private, &gone_id, &recorder).is_err());
        let unknown = "00000000-0000-4000-8000-000000000000";
        let err = allow_root(&fx.db, &fx.private, unknown, &recorder).unwrap_err();
        assert_eq!(err.code, "root_not_found");
        assert!(allow_root(&fx.db, &fx.private, "../etc", &recorder).is_err());
        assert_eq!(
            recorder.dirs.borrow().len(),
            2,
            "rejections must not widen scope"
        );
    }

    #[test]
    fn rejects_private_drifted_and_malformed_targets() {
        let fx = fixture();
        let media = fx.base.join("media");
        fs::create_dir(&media).unwrap();
        let shown = media.to_str().unwrap();
        let key = path_key(&media).unwrap();
        assert_eq!(scope_target(shown, &key, &fx.private).unwrap(), media);

        let thumbs = fx.private.join("thumbs");
        let thumbs_key = path_key(&thumbs).unwrap();
        let err = scope_target(thumbs.to_str().unwrap(), &thumbs_key, &fx.private).unwrap_err();
        assert_eq!(err.code, "private_root");
        let base_key = path_key(&fx.base).unwrap();
        let err = scope_target(fx.base.to_str().unwrap(), &base_key, &fx.private).unwrap_err();
        assert_eq!(err.code, "private_root");

        let err = scope_target(shown, "c:/somewhere/else", &fx.private).unwrap_err();
        assert_eq!(err.code, "root_changed");
        for bad in ["relative\\media", "", "C:media"] {
            assert!(scope_target(bad, &key, &fx.private).is_err(), "{bad}");
        }
    }

    #[test]
    fn allower_failure_is_reported_not_swallowed() {
        let fx = fixture();
        let media = fx.base.join("media");
        fs::create_dir(&media).unwrap();
        let id = fx.db.add_root(&media, &fx.private).unwrap().root_id;
        let failing = Recorder {
            fail: true,
            ..Recorder::default()
        };
        let report = allow_mounted_roots(&fx.db, &fx.private, &failing).unwrap();
        assert_eq!(report.skipped, [(id.clone(), "scope_failed".to_owned())]);
        assert!(allow_root(&fx.db, &fx.private, &id, &failing).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn root_replaced_by_junction_is_not_restored() {
        let fx = fixture();
        let media = fx.base.join("media");
        let outside = fx.base.join("outside");
        fs::create_dir(&media).unwrap();
        fs::create_dir(&outside).unwrap();
        let id = fx.db.add_root(&media, &fx.private).unwrap().root_id;
        fs::remove_dir(&media).unwrap();
        let status = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&media)
            .arg(&outside)
            .output()
            .unwrap()
            .status;
        assert!(status.success(), "creating a test junction failed");

        let recorder = Recorder::default();
        let report = allow_mounted_roots(&fx.db, &fx.private, &recorder).unwrap();
        assert!(report.allowed.is_empty());
        assert_eq!(report.skipped, [(id, "reparse_point".to_owned())]);
        assert!(recorder.dirs.borrow().is_empty());
        assert!(fx.db.add_root(&media, &fx.private).is_err());
    }
}
