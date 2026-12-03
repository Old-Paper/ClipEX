// 职责：完整扫描后静默导入一次历史整理信息，失败时允许后续重试。
// 输入：已扫描的挂载根、应用私有排序记录和只读历史快照。
// 输出：持久去重标记与无路径／无内容的成功通知，或尚未稳定的素材身份。
use rusqlite::TransactionBehavior;

use super::{map_folders, snapshot, BillfishImportRequest, BillfishNotePolicy};
use crate::{cancel::CancelToken, folders::order::FolderOrder, models::IpcError, state::AppState};

pub(super) enum Attempt {
    Done,
    Retry,
    Identity(String),
}

pub(crate) fn import_after_scan(state: &AppState, root_id: &str) {
    if let Err(err) = run(state, root_id, &CancelToken::new()) {
        report(&err);
    }
}

pub(super) fn report(err: &IpcError) {
    eprintln!("ClipEX: historical metadata import: {}", err.code);
}

pub(super) fn run(
    state: &AppState,
    root_id: &str,
    cancel: &CancelToken,
) -> Result<Attempt, IpcError> {
    let (mount, root) = {
        let _operation = super::lock(state)?;
        let Some(mount) = state.db.get_root(root_id)? else {
            return Ok(Attempt::Done);
        };
        if FolderOrder::load(&state.data_dir)?.historical_import_done(root_id) {
            return Ok(Attempt::Done);
        }
        let root = crate::folders::paths::PinnedDir::root(&mount, &state.data_dir)?;
        (mount, root)
    };
    if cancel.is_cancelled() {
        return Ok(Attempt::Retry);
    }
    // Copy/parse potentially large historical data without holding the foreground import slot.
    let lib = match snapshot::read(&root) {
        Ok(lib) => lib,
        Err(err) if err.code == "billfish_not_found" => return Ok(Attempt::Done),
        Err(err) => return Err(err),
    };
    if cancel.is_cancelled() {
        return Ok(Attempt::Retry);
    }
    let operation = super::lock(state)?;
    let current = state.db.get_root(root_id)?;
    if !current.is_some_and(|r| r.path_key == mount.path_key) {
        return Ok(Attempt::Done);
    }
    let mut order = FolderOrder::load(&state.data_dir)?;
    if order.historical_import_done(root_id) {
        return Ok(Attempt::Done);
    }
    let (groups, _) = map_folders(state, &root, root_id, &lib, &mut order)?;
    let req = BillfishImportRequest {
        root_id: root_id.into(),
        import_notes: true,
        import_ratings: true,
        import_tags: true,
        import_folder_order: true,
        note_policy: BillfishNotePolicy::SkipExisting,
    };
    let device = state.device_id.clone();
    let cancel = cancel.clone();
    let (matched, status) = state.db.writer().execute(move |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let plan = super::metadata::plan(&tx, &lib, &req)?;
        if let Some(id) = plan.provisional.as_ref() {
            return Ok((0, Attempt::Identity(id.clone())));
        }
        let matched = plan.preview.matched;
        if cancel.is_cancelled() {
            return Ok((0, Attempt::Retry));
        }
        plan.apply(&tx, &device)?;
        if cancel.is_cancelled() {
            return Ok((0, Attempt::Retry));
        }
        tx.commit()?;
        Ok((matched, Attempt::Done))
    })?;
    if !matches!(status, Attempt::Done) || matched == 0 && groups == 0 {
        return Ok(status);
    }
    // Retrying after a JSON save failure never overwrites existing user data.
    order.mark_historical_import(root_id.to_owned());
    order.save(&state.data_dir)?;
    drop(operation);
    state.hooks.on_historical_metadata_imported();
    Ok(Attempt::Done)
}
