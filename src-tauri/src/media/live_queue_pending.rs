// 职责：在同一调度器合并单路径任务、改名证据与挂载根级对账。
// 输入：授权挂载根快照、文件/丢失通知及执行重试结果。
// 输出：有界路径队列、每根一份待对账记录和下一任务的执行时刻。
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use super::{
    super::{live_index::Retry, live_watch::Notice, paths},
    below,
};

pub(super) const DEBOUNCE: Duration = Duration::from_millis(400);
const MAX_DEBOUNCE: Duration = Duration::from_secs(2);
const FILE_BACKOFF: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(1500)];
const GUARD_WAIT: Duration = Duration::from_secs(2);
const ROOT_QUIET: Duration = Duration::from_secs(1);
const ROOT_COOLDOWN: Duration = Duration::from_secs(5);
const MAX_AGE: Duration = Duration::from_secs(30 * 60);
pub(super) const MAX_PENDING: usize = 256;

pub(super) struct Job {
    root: String,
    pub(super) path: PathBuf,
    pub(super) renamed_from: Option<PathBuf>,
    pub(super) modified_only: bool,
    old_key: Option<String>,
    due: Instant,
    first: Instant,
    expires: Instant,
    attempts: usize,
}

struct Root {
    path: PathBuf,
    due: Option<Instant>,
    not_before: Option<Instant>,
    attempts: usize,
}

#[derive(Default)]
pub(super) struct Pending {
    jobs: HashMap<String, Job>,
    roots: HashMap<String, Root>,
    pub(super) running: bool,
    pub(super) stopped: bool,
}

pub(super) enum Next {
    Stop,
    Sleep(Instant),
    Path(String, Job),
    Root(String, PathBuf),
}

impl Pending {
    fn mount(&mut self, key: String, path: PathBuf) {
        self.roots
            .entry(key)
            .and_modify(|root| root.path = path.clone())
            .or_insert(Root {
                path,
                due: None,
                not_before: None,
                attempts: 0,
            });
    }

    pub(super) fn set_roots(&mut self, roots: HashMap<String, PathBuf>) {
        if self.stopped {
            return;
        }
        self.roots.retain(|key, _| roots.contains_key(key));
        self.jobs.retain(|_, job| roots.contains_key(&job.root));
        for (key, path) in roots {
            self.mount(key, path);
        }
    }

    pub(super) fn root_for(&self, path_key: &str) -> Option<String> {
        self.roots.keys().find(|key| below(key, path_key)).cloned()
    }

    pub(super) fn filed(
        &mut self,
        key: String,
        path: PathBuf,
        root: (String, Option<PathBuf>),
        now: Instant,
    ) -> bool {
        if let (root, Some(path)) = &root {
            self.mount(root.clone(), path.clone());
        }
        self.insert(key, root.0, path, None, false, now)
    }

    pub(super) fn notice(&mut self, notice: Notice, now: Instant) -> bool {
        match notice {
            Notice::Rescan { root } => {
                paths::path_key(&root).is_ok_and(|root| self.dirty(&root, now))
            }
            Notice::Path {
                root,
                path,
                renamed_from,
                modified_only,
            } => {
                let (Ok(root), Ok(key)) = (paths::path_key(&root), paths::path_key(&path)) else {
                    return false;
                };
                let old = renamed_from.clone().and_then(|old| {
                    let old_key = paths::path_key(&old).ok()?;
                    (old_key != key).then_some((old_key, old))
                });
                let inserted =
                    self.insert(key, root.clone(), path, renamed_from, modified_only, now);
                if let Some((old_key, old)) = old {
                    self.insert(old_key, root, old, None, false, now);
                }
                inserted
            }
        }
    }

    fn insert(
        &mut self,
        key: String,
        root: String,
        path: PathBuf,
        renamed_from: Option<PathBuf>,
        modified_only: bool,
        now: Instant,
    ) -> bool {
        if !self.roots.contains_key(&root) {
            return false;
        }
        if let Some(job) = self.jobs.get_mut(&key) {
            job.due = (now + DEBOUNCE).min(job.first + MAX_DEBOUNCE);
            job.path = path;
            job.modified_only &= modified_only;
            if let Some(old) = renamed_from {
                let old_key = paths::path_key(&old).ok();
                let ambiguous = job.old_key.is_some() && job.old_key != old_key;
                job.renamed_from = Some(old);
                job.old_key = old_key;
                if ambiguous {
                    self.dirty(&root, now);
                }
            }
        } else if self.jobs.len() >= MAX_PENDING {
            // Preserve admitted evidence. Any rejected path is covered by its own root scan.
            self.dirty(&root, now);
        } else {
            self.jobs.insert(
                key,
                Job {
                    root,
                    path,
                    old_key: renamed_from
                        .as_deref()
                        .and_then(|old| paths::path_key(old).ok()),
                    renamed_from,
                    modified_only,
                    due: now + DEBOUNCE,
                    first: now,
                    expires: now + MAX_AGE,
                    attempts: 0,
                },
            );
        }
        true
    }

    fn dirty(&mut self, root: &str, now: Instant) -> bool {
        let Some(root) = self.roots.get_mut(root) else {
            return false;
        };
        // A fixed first dirtiness deadline prevents a continuous burst from starving scans.
        root.due
            .get_or_insert((now + ROOT_QUIET).max(root.not_before.unwrap_or(now)));
        true
    }

    pub(super) fn path_result(
        &mut self,
        key: String,
        mut job: Job,
        result: Option<Retry>,
        now: Instant,
    ) {
        if !self.roots.contains_key(&job.root) {
            return;
        }
        let delay = match result {
            Some(Retry::Busy) => Some(GUARD_WAIT),
            Some(Retry::File) => {
                let delay = FILE_BACKOFF.get(job.attempts).copied();
                job.attempts += 1;
                delay
            }
            None => None,
        };
        let Some(delay) = delay.filter(|delay| now + *delay < job.expires) else {
            self.dirty(&job.root, now);
            return;
        };
        let due = now + delay;
        if let Some(next) = self.jobs.get_mut(&key) {
            next.attempts = job.attempts;
            next.expires = job.expires;
            next.due = next.due.max(due);
            next.modified_only &= job.modified_only;
            if next.renamed_from.is_none() {
                next.renamed_from = job.renamed_from;
                next.old_key = job.old_key;
            } else if job.old_key.is_some() && job.old_key != next.old_key {
                self.dirty(&job.root, now);
            }
        } else if self.jobs.len() < MAX_PENDING {
            job.due = due;
            self.jobs.insert(key, job);
        } else {
            self.dirty(&job.root, now);
        }
    }

    pub(super) fn root_result(&mut self, key: &str, retry: bool, now: Instant) {
        if let Some(root) = self.roots.get_mut(key) {
            let delay = if retry {
                let shift = root.attempts.min(4);
                root.attempts = (root.attempts + 1).min(4);
                ROOT_COOLDOWN * (1 << shift)
            } else {
                root.attempts = 0;
                ROOT_COOLDOWN
            };
            let due = now + delay;
            root.not_before = Some(due);
            if retry || root.due.is_some() {
                root.due = Some(due);
            }
        }
    }

    pub(super) fn stop(&mut self) {
        self.stopped = true;
        self.jobs.clear();
        self.roots.clear();
    }

    pub(super) fn next(&mut self, now: Instant) -> Next {
        loop {
            // Defer ordinary old-side jobs until their known paired destinations have run.
            let old: HashSet<_> = self
                .jobs
                .values()
                .filter_map(|job| job.old_key.as_ref())
                .collect();
            let path = self
                .jobs
                .iter()
                .filter(|(key, job)| job.renamed_from.is_some() || !old.contains(key))
                .min_by_key(|(_, job)| (job.due.min(job.expires), job.renamed_from.is_none()));
            let root = self
                .roots
                .iter()
                .filter_map(|(key, root)| root.due.map(|due| (key, due)))
                .min_by_key(|(_, due)| *due);
            if let Some((key, due)) =
                root.filter(|(_, due)| path.is_none_or(|(_, job)| *due <= job.due.min(job.expires)))
            {
                if due > now {
                    return Next::Sleep(due);
                }
                let key = key.clone();
                let root = self.roots.get_mut(&key).unwrap();
                root.due = None;
                return Next::Root(key, root.path.clone());
            }
            if let Some((key, job)) = path {
                let due = job.due.min(job.expires);
                if due > now {
                    return Next::Sleep(due);
                }
                let key = key.clone();
                let job = self.jobs.remove(&key).unwrap();
                if job.expires <= now {
                    self.dirty(&job.root, now);
                    continue;
                }
                return Next::Path(key, job);
            }
            self.running = false;
            return Next::Stop;
        }
    }
}
