// 职责：完整扫描后静默导入一次历史整理信息，失败时允许后续重试。
// 输入：已扫描的挂载根、应用私有排序记录和只读历史快照。
// 输出：去重标记与无路径／无内容的成功通知；失败只记本地日志。
use rusqlite::TransactionBehavior;

use super::{map_folders, snapshot, BillfishImportRequest, BillfishNotePolicy};
use crate::{folders::order::FolderOrder, models::IpcError, state::AppState};

pub(crate) fn import_after_scan(state: &AppState, root_id: &str) {
    match import_once(state, root_id) {
        Ok(true) => state.hooks.on_historical_metadata_imported(),
        Ok(false) => (),
        Err(err) => eprintln!(
            "ClipEX: historical metadata import: {} ({})",
            err.message, err.code
        ),
    }
}

fn import_once(state: &AppState, root_id: &str) -> Result<bool, IpcError> {
    let _operation = super::lock(state)?;
    let Some(mount) = state.db.get_root(root_id)? else {
        return Ok(false);
    };
    let mut order = FolderOrder::load(&state.data_dir)?;
    if order.historical_import_done(root_id) {
        return Ok(false);
    }
    let root = crate::folders::paths::PinnedDir::root(&mount, &state.data_dir)?;
    let lib = match snapshot::read(&root) {
        Ok(lib) => lib,
        Err(err) if err.code == "billfish_not_found" => return Ok(false),
        Err(err) => return Err(err),
    };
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
    let matched = state.db.writer().execute(move |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let plan = super::metadata::plan(&tx, &lib, &req)?;
        let matched = plan.preview.matched;
        plan.apply(&tx, &device)?;
        tx.commit()?;
        Ok(matched)
    })?;
    if matched == 0 && groups == 0 {
        // No material or mapped directory was available yet; allow a later scan to match it.
        return Ok(false);
    }
    // Only save the completion mark after the SQL commit. A failed JSON save is retried;
    // the SQL plan skips existing notes, ratings and bindings on that retry.
    order.mark_historical_import(root_id.to_owned());
    order.save(&state.data_dir)?;
    Ok(true)
}
