// 职责：协调挂载根的历史元数据导入，保留原有预览与应用逻辑供回归验证。
// 输入：已完成扫描的挂载根 UUID，或内部导入开关。
// 输出：脱敏计数；元数据由单写者提交，文件夹顺序和自动导入标记原子保存。
mod automatic;
mod background;
mod metadata;

pub(crate) use automatic::import_after_scan;
pub(crate) use background::HistoricalJobs;
mod snapshot;
mod source;

use std::collections::BTreeMap;

use rusqlite::TransactionBehavior;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    folders::{order::FolderOrder, paths::PinnedDir},
    models::IpcError,
    state::AppState,
};
use source::Library;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BillfishNotePolicy {
    #[default]
    SkipExisting,
    AppendExisting,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
pub struct BillfishImportRequest {
    pub root_id: String,
    pub import_notes: bool,
    pub import_ratings: bool,
    pub import_tags: bool,
    pub import_folder_order: bool,
    #[serde(default)]
    pub note_policy: BillfishNotePolicy,
}

#[derive(Debug, Default, Deserialize, Serialize, TS)]
pub struct BillfishImportPreview {
    pub matched: u32,
    pub unmatched: u32,
    pub notes_add: u32,
    pub notes_skip: u32,
    pub ratings_add: u32,
    pub ratings_skip: u32,
    pub tags_create: u32,
    pub tag_bindings: u32,
    pub folder_groups: u32,
    pub reordered_folders: u32,
}

#[derive(Debug, Default, Deserialize, Serialize, TS, PartialEq, Eq)]
pub struct BillfishImportResult {
    pub notes_updated: u32,
    pub ratings_updated: u32,
    pub tags_created: u32,
    pub tag_bindings_added: u32,
    pub folder_groups_updated: u32,
    pub folders_reordered: u32,
}

/// 快速索引返回后才触发轻量通知；所有本机入口共用相同的完整性判定。
pub fn scan_and_notify(
    state: &AppState,
    root_id: &str,
    force_rehash: bool,
    cancel: &crate::cancel::CancelToken,
) -> Result<crate::models::ScanSummary, IpcError> {
    let summary = crate::media::scan_root_fast(state, root_id, force_rehash, cancel)?;
    if summary.complete && summary.deferred == 0 && !cancel.is_cancelled() {
        state.hooks.on_root_index_complete(root_id);
    }
    Ok(summary)
}

pub fn preview(state: &AppState, root_id: &str) -> Result<BillfishImportPreview, IpcError> {
    let _operation = lock(state)?;
    let root = mounted(state, root_id)?;
    let lib = snapshot::read(&root)?;
    let req = BillfishImportRequest {
        root_id: root_id.into(),
        import_notes: true,
        import_ratings: true,
        import_tags: true,
        import_folder_order: true,
        note_policy: BillfishNotePolicy::SkipExisting,
    };
    let mut preview = state.db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        Ok(metadata::plan(&tx, &lib, &req)?.preview)
    })?;
    let (_, groups, folders) = folder_plan(state, &root, root_id, &lib)?;
    preview.folder_groups = groups;
    preview.reordered_folders = folders;
    Ok(preview)
}

pub fn apply(
    state: &AppState,
    req: BillfishImportRequest,
) -> Result<BillfishImportResult, IpcError> {
    let _operation = lock(state)?;
    let root = mounted(state, &req.root_id)?;
    let lib = snapshot::read(&root)?;
    // Validate and stage the independent JSON before touching the metadata writer.
    let folder_order = req
        .import_folder_order
        .then(|| folder_plan(state, &root, &req.root_id, &lib))
        .transpose()?;
    let mut result = if req.import_notes || req.import_ratings || req.import_tags {
        let device = state.device_id.clone();
        state.db.writer().execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let result = metadata::plan(&tx, &lib, &req)?.apply(&tx, &device)?;
            tx.commit()?;
            Ok(result)
        })?
    } else {
        BillfishImportResult::default()
    };
    if let Some((order, groups, folders)) = folder_order.filter(|(_, groups, _)| *groups != 0) {
        order.save(&state.data_dir).map_err(|_| {
            IpcError::new(
                "billfish_order_write",
                "文件夹顺序未能保存；已选择的备注、星级和标签可能已导入，可安全重试。",
            )
        })?;
        result.folder_groups_updated = groups;
        result.folders_reordered = folders;
    }
    Ok(result)
}

fn mounted(state: &AppState, root_id: &str) -> Result<PinnedDir, IpcError> {
    let root = state
        .db
        .get_root(root_id)?
        .ok_or_else(|| IpcError::new("root_not_found", "找不到已挂载的素材根目录。"))?;
    PinnedDir::root(&root, &state.data_dir).map_err(|_| {
        IpcError::new(
            "billfish_root_unavailable",
            "所选挂载根不可用，请检查连接后重试。",
        )
    })
}

fn lock(state: &AppState) -> Result<std::sync::MutexGuard<'_, ()>, IpcError> {
    state
        .import_slot
        .try_lock()
        .map_err(|_| IpcError::new("folder_busy", "另一项素材或目录操作正在进行。"))
}

fn folder_plan(
    state: &AppState,
    root: &PinnedDir,
    root_id: &str,
    lib: &Library,
) -> Result<(FolderOrder, u32, u32), IpcError> {
    let mut order = FolderOrder::load(&state.data_dir)?;
    let (groups, folders) = map_folders(state, root, root_id, lib, &mut order)?;
    Ok((order, groups, folders))
}

fn map_folders(
    state: &AppState,
    root: &PinnedDir,
    root_id: &str,
    lib: &Library,
    order: &mut FolderOrder,
) -> Result<(u32, u32), IpcError> {
    let mut groups: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for folder in &lib.folders {
        let (parent, leaf) = folder.path.rsplit_once('/').unwrap_or(("", &folder.path));
        groups
            .entry(parent)
            .or_default()
            .push((folder.seq, folder.id, leaf));
    }
    let mut changed_groups = 0;
    let mut changed_folders = 0;
    for (parent, mut children) in groups {
        children.sort_by(|a, b| {
            // All seq values are finite. SQLite treats -0.0 and 0.0 as equal.
            a.0.partial_cmp(&b.0).unwrap().then_with(|| a.1.cmp(&b.1))
        });
        let leaves: Vec<_> = children
            .into_iter()
            .map(|(_, _, leaf)| leaf.to_owned())
            .collect();
        if let Some(n) = order.import_siblings(root_id, root, parent, &leaves, &state.device_id)? {
            changed_groups += 1;
            changed_folders += n;
        }
    }
    Ok((changed_groups, changed_folders))
}
