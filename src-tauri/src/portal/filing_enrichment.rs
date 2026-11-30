// 职责：在资源守护允许时，串行补提本次归档素材的媒体元数据。
// 输入：已提交的素材 UUID、当前索引位置以及闲时和暂停状态。
// 输出：经版本复核的缩略图与探测结果；未处理记录仍可由扫描补提。
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

use rusqlite::{params, OptionalExtension};
use tauri::{AppHandle, Manager};

use crate::{
    cancel::CancelToken,
    db::notes::unix_ms,
    folders::paths::{name, PinnedDir},
    media::{
        fingerprint::{current_version, fingerprint, Stamp},
        probe::{classify, probe, MediaTools},
    },
    models::{IpcError, MediaType, PortalChange, ThumbStatus},
    state::AppState,
};

use super::{notify, Portal};

const MAX_PENDING: usize = 32;
const MAX_WAIT: Duration = Duration::from_secs(30 * 60);
const POLL: Duration = Duration::from_secs(2);

#[derive(Clone)]
struct Job {
    asset_id: String,
    since: Instant,
}

#[derive(Default)]
pub(super) struct Enrichment {
    running: bool,
    foreground: usize,
    active: Option<CancelToken>,
    pending: VecDeque<Job>,
}

impl Enrichment {
    pub(super) fn clear(&mut self) {
        if let Some(cancel) = &self.active {
            cancel.cancel();
        }
        self.pending.clear();
    }
}

pub(super) struct Foreground<'a>(&'a Mutex<Enrichment>);

impl Drop for Foreground<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().foreground -= 1;
    }
}

pub(super) fn foreground(queue: &Mutex<Enrichment>) -> Foreground<'_> {
    let mut state = queue.lock().unwrap();
    state.foreground += 1;
    if let Some(cancel) = &state.active {
        cancel.cancel();
    }
    Foreground(queue)
}

pub(super) fn schedule(app: &AppHandle, asset_id: &str, window: &CancelToken) {
    let portal = app.state::<Portal>();
    let mut queue = portal.enrichment.lock().unwrap();
    let full = queue.pending.len() >= MAX_PENDING;
    if window.is_cancelled() || full || queue.pending.iter().any(|j| j.asset_id == asset_id) {
        return;
    }
    queue.pending.push_back(Job {
        asset_id: asset_id.into(),
        since: Instant::now(),
    });
    if !queue.running {
        queue.running = true;
        tauri::async_runtime::spawn(run(app.clone()));
    }
}

fn next(queue: &Mutex<Enrichment>) -> Option<Job> {
    let mut queue = queue.lock().unwrap();
    queue.pending.retain(|job| job.since.elapsed() < MAX_WAIT);
    if queue.pending.is_empty() {
        queue.running = false;
    }
    queue.pending.front().cloned()
}

async fn run(app: AppHandle) {
    let portal = app.state::<Portal>();
    while let Some(job) = next(&portal.enrichment) {
        if !app.state::<AppState>().guard.status().idle_ready {
            tokio::time::sleep(POLL).await;
            continue;
        }
        let worker = app.clone();
        let id = job.asset_id.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            enrich(
                &worker.state::<AppState>(),
                &worker.state::<Portal>().enrichment,
                &id,
            )
        })
        .await;
        let retry = matches!(&result, Ok(Ok(Outcome::Retry)));
        let live = {
            let mut queue = portal.enrichment.lock().unwrap();
            queue.active = None;
            let live = queue
                .pending
                .front()
                .is_some_and(|head| head.asset_id == job.asset_id);
            if live && !retry {
                queue.pending.pop_front();
            }
            live
        };
        if live {
            if let Ok(Ok(Outcome::Updated(root_id))) = result {
                notify(
                    &app,
                    PortalChange {
                        root_id: Some(root_id),
                        asset_id: Some(job.asset_id),
                        notice: None,
                    },
                );
            }
            if retry {
                tokio::time::sleep(POLL).await;
            }
        }
    }
}

enum Outcome {
    Retry,
    Done,
    Updated(String),
}

struct IndexedFile {
    root_id: String,
    rel_path: String,
    path_key: String,
    fingerprint: String,
    stamp: Stamp,
}

fn pending_file(s: &AppState, id: &str) -> Result<Option<IndexedFile>, IpcError> {
    Ok(s.db.read(|conn| {
        Ok(conn
            .query_row(
                "SELECT root_id,rel_path,path_key,fingerprint,size_bytes,file_mtime
               FROM locations l JOIN assets a USING(asset_id) JOIN media_meta m USING(asset_id)
               WHERE l.asset_id=?1 AND l.missing=0 AND m.thumb_status='pending'",
                [id],
                |row| {
                    Ok(IndexedFile {
                        root_id: row.get(0)?,
                        rel_path: row.get(1)?,
                        path_key: row.get(2)?,
                        fingerprint: row.get(3)?,
                        stamp: Stamp {
                            size: row.get(4)?,
                            mtime: row.get(5)?,
                        },
                    })
                },
            )
            .optional()?)
    })?)
}

fn enrich(s: &AppState, queue: &Mutex<Enrichment>, id: &str) -> Result<Outcome, IpcError> {
    let Ok(work) = s.guard.begin_work() else {
        return Ok(Outcome::Retry);
    };
    if !s.guard.status().idle_ready {
        return Ok(Outcome::Retry);
    }
    {
        let mut queue = queue.lock().unwrap();
        if queue.foreground > 0
            || !queue
                .pending
                .front()
                .is_some_and(|head| head.asset_id == id)
        {
            return Ok(Outcome::Retry);
        }
        queue.active = Some(work.cancel.clone());
    }
    let Some(file) = pending_file(s, id)? else {
        return Ok(Outcome::Done);
    };
    let Some(root) = s.db.get_root(&file.root_id)? else {
        return Ok(Outcome::Done);
    };
    let mut dir = PinnedDir::root(&root, &s.data_dir)?;
    let (parent, leaf) = file
        .rel_path
        .rsplit_once('/')
        .unwrap_or(("", &file.rel_path));
    dir.descend(parent)?;
    name(leaf)?;
    let path = dir.path.join(leaf);
    let (kind, ext) = classify(&path);
    let tools = if matches!(kind, MediaType::Audio | MediaType::Video) {
        MediaTools::discover(s.sidecar_dir.as_deref(), &work.cancel)
    } else {
        MediaTools::default()
    };
    if work.cancel.is_cancelled() || !s.guard.status().idle_ready {
        return Ok(Outcome::Retry);
    }
    // Pin the leaf as well as its parents; a decoder must not follow a replaced reparse point.
    let _leaf_guard = super::filing::open_published_for_probe(&path)?;
    let (digest, version) = fingerprint(&path, file.stamp)?;
    if digest != file.fingerprint {
        return Ok(Outcome::Done);
    }
    if work.cancel.is_cancelled() {
        return Ok(Outcome::Retry);
    }
    let Ok(_scan) = s.scan_slot.try_lock() else {
        return Ok(Outcome::Retry);
    };
    let result = probe(
        &path,
        id,
        &s.data_dir.join("thumbs"),
        kind,
        &ext,
        &tools,
        &work.cancel,
    );
    if work.cancel.is_cancelled() {
        return Ok(Outcome::Retry);
    }
    if current_version(&path)? != version {
        return Ok(Outcome::Done);
    }
    let status = match result.thumb_status {
        ThumbStatus::Pending => "pending",
        ThumbStatus::Ready => "ready",
        ThumbStatus::Failed => "failed",
        ThumbStatus::Unsupported => "unsupported",
    };
    let update_id = id.to_owned();
    let root_id = file.root_id.clone();
    let cancel = work.cancel.clone();
    let changed = s.db.writer().execute(move |conn| {
        if cancel.is_cancelled() {
            return Ok(0);
        }
        conn.execute(
            "UPDATE media_meta SET width=?1,height=?2,duration_ms=?3,video_codec=?4,
                    thumb_status=?5,thumb_rel_path=?6,indexed_at=?7
               WHERE asset_id=?8 AND thumb_status='pending' AND EXISTS (
                       SELECT 1 FROM locations l JOIN assets a USING(asset_id)
                       WHERE l.asset_id=?8 AND l.root_id=?9 AND l.path_key=?10 AND l.missing=0
                         AND l.file_mtime=?11 AND a.fingerprint=?12 AND a.size_bytes=?13)",
            params![
                result.width,
                result.height,
                result.duration_ms,
                result.video_codec,
                status,
                result.thumb_rel_path,
                unix_ms(),
                update_id,
                file.root_id,
                file.path_key,
                file.stamp.mtime,
                file.fingerprint,
                file.stamp.size
            ],
        )
    })?;
    if changed == 0 {
        return Ok(if work.cancel.is_cancelled() {
            Outcome::Retry
        } else {
            Outcome::Done
        });
    }
    s.hooks.on_asset_indexed(id, &work.cancel);
    Ok(Outcome::Updated(root_id))
}
