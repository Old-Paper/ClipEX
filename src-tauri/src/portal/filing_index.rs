// 职责：将归档媒体、索引、标签和版权置于同一提交边界。
// 输入：待归档卡、操作者选项、目标库与取消令牌。
// 输出：成功提交的素材标识，或保留待归档文件的失败结果。
use super::{disk, memory::DirectoryMemory, ArchiveOptions, Pending};
use crate::{
    cancel::CancelToken,
    db::{notes::unix_ms, rights, tags},
    folders,
    models::{AssetRights, IpcError, MediaType, PortalArchiveRequest, PortalDownloadView},
    state::AppState,
};
use rusqlite::{params, TransactionBehavior};
use std::{
    collections::BTreeSet,
    sync::{Mutex, MutexGuard, TryLockError},
    time::{Duration, Instant},
};

pub(super) fn file_media(
    s: &AppState,
    pending: &Pending,
    request: PortalArchiveRequest,
    options: ArchiveOptions,
    portal_cancel: &CancelToken,
) -> Result<super::routes::FiledMedia, IpcError> {
    match file_or_duplicate(s, pending, request, options, false, portal_cancel)? {
        FileOutcome::Saved(filed) => Ok(filed),
        FileOutcome::Duplicate(_) => unreachable!("deduplication is disabled for queued archives"),
    }
}

#[derive(Debug)]
pub(in crate::portal) enum FileOutcome {
    Saved(super::routes::FiledMedia),
    Duplicate(String),
}

pub(super) fn file_or_duplicate(
    s: &AppState,
    pending: &Pending,
    request: PortalArchiveRequest,
    options: ArchiveOptions,
    deduplicate: bool,
    portal_cancel: &CancelToken,
) -> Result<FileOutcome, IpcError> {
    let tags = archive_tags(request.tags)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = unix_ms();
    let certificate_text = if options.include_certificate {
        pending
            .certificate
            .as_ref()
            .map(|c| c.data.text.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let draft = AssetRights {
        asset_id: id.clone(),
        license_status: request.license_status,
        source_platform: pending.view.source_platform.clone(),
        author_name: request.author_name,
        source_url: pending.view.source_url.clone(),
        source_asset_id: pending.view.source_asset_id.clone(),
        license_label: request.license_label,
        downloaded_at: Some(pending.downloaded_at),
        certificate_saved_at: (!certificate_text.is_empty()).then_some(now),
        certificate_text,
        updated_at: now,
        device_id: s.device_id.clone(),
    };
    draft.validate()?;
    let file = || {
        let _scan = wait_for_slot(&s.scan_slot, portal_cancel, || {
            IpcError::new("scan_busy", "正在扫描素材，稍后可重试归档。")
        })?;
        // Foreground publication and the index transaction do not acquire a guard work token.
        // Media metadata stays pending for guarded enrichment.
        let duplicate_source =
            (deduplicate && !draft.source_url.is_empty()).then_some(draft.source_url.as_str());
        let publication = match disk::publish(
            s,
            &pending.staged.0,
            &request.destination,
            &request.stem,
            &pending.view.extension,
            options.use_default.then_some(pending.view.content_kind),
            duplicate_source,
            portal_cancel,
        )? {
            disk::PublishOutcome::Published(publication) => publication,
            disk::PublishOutcome::Duplicate(id) => return Ok(FileOutcome::Duplicate(id)),
        };
        disk::ready(portal_cancel)?;
        let memory_target = publication
            .rel_path
            .rsplit_once('/')
            .map_or("", |(dir, _)| dir);
        let memory = options.remember.then(|| {
            (
                request.destination.root_id.clone(),
                memory_target.to_owned(),
            )
        });
        index(
            s,
            &publication,
            request.destination.root_id,
            &pending.view,
            draft,
            tags,
        )?;
        let path = publication.commit();
        // Do not return a filing error after a durable commit: that would leave a retryable duplicate.
        let notice = memory.and_then(|(root, rel)| {
            let saved = DirectoryMemory::load(&s.data_dir).and_then(|mut saved| {
                saved.remember(root, pending.view.content_kind, rel);
                saved.save(&s.data_dir)
            });
            saved.err().map(|err| err.message)
        });
        let automatic = options.include_certificate
            && pending
                .certificate
                .as_ref()
                .is_some_and(|cert| cert.automatic);
        Ok(FileOutcome::Saved((
            id,
            notice.or_else(|| automatic.then(|| super::AUTO_CERTIFICATE_BOUND.into())),
            path,
        )))
    };
    if deduplicate {
        // Adjacent quick saves should see the first durable commit instead of failing on contention.
        let _folder = wait_for_slot(&s.import_slot, portal_cancel, || {
            IpcError::new("folder_busy", "另一项素材或目录操作正在进行。")
        })?;
        file()
    } else {
        folders::serialized(s, file)
    }
}

fn wait_for_slot<'a>(
    mutex: &'a Mutex<()>,
    cancel: &CancelToken,
    busy: impl FnOnce() -> IpcError,
) -> Result<MutexGuard<'a, ()>, IpcError> {
    let start = Instant::now();
    loop {
        disk::ready(cancel)?;
        match mutex.try_lock() {
            Ok(slot) => return Ok(slot),
            Err(TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(2) => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => return Err(busy()),
        }
    }
}

fn archive_tags(raw: Vec<String>) -> Result<BTreeSet<String>, IpcError> {
    if raw.len() > 32 || raw.iter().any(|tag| tag.chars().count() > 128) {
        return Err(IpcError::new(
            "portal_invalid_tags",
            "最多可填写 32 个标签，每项最多 128 个字。",
        ));
    }
    let mut normalized = BTreeSet::new();
    for tag in raw {
        normalized.extend(tags::normalize_tag(&tag)?);
    }
    Ok(normalized)
}

fn index(
    s: &AppState,
    p: &disk::Publication,
    root_id: String,
    view: &PortalDownloadView,
    rights: AssetRights,
    topics: BTreeSet<String>,
) -> Result<(), IpcError> {
    let stamp = p.stamp;
    let file_created = p.file_created;
    let fingerprint = p.fingerprint.clone();
    let leaf = p.leaf.clone();
    let rel_path = p.rel_path.clone();
    let path_key = p.path_key.clone();
    let kind = match view.media_type {
        MediaType::Audio => "audio",
        MediaType::Video => "video",
        MediaType::Image => "image",
        MediaType::Other => unreachable!("media type is validated before staging"),
    };
    let extension = view.extension.trim_start_matches('.').to_owned();
    // The scan batch owns its own transaction. Archive must commit the card, tags
    // and rights together or roll back the exact file it published.
    s.db.writer().execute(move |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = &rights.asset_id;
        let clock = rights.updated_at;
        let device = &rights.device_id;
        tx.execute("INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id) VALUES(?1,?2,?3,?4,?5)", params![id, stamp.size, fingerprint, clock, device])?;
        tx.execute("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing,file_created) VALUES(?1,?2,?3,?4,?5,?6,0,?7)", params![id, root_id, rel_path, leaf, stamp.mtime, path_key, file_created])?;
        tx.execute("INSERT INTO media_meta(asset_id,media_type,ext,thumb_status,indexed_at) VALUES(?1,?2,?3,'pending',?4)", params![id, kind, extension, clock])?;
        if !topics.is_empty() {
            tags::touch_label_set(&tx, id, clock, device)?;
            for topic in &topics {
                tx.execute("INSERT INTO asset_tags(asset_id,tag) VALUES(?1,?2)", params![id, topic])?;
            }
        }
        rights::apply_lww(&tx, &rights)?;
        tx.commit()
    })?;
    Ok(())
}
