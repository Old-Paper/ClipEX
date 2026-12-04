// 职责：执行 MCP 批次预览、写前日志、事务提交与失败回滚。
// 输入：单写者事务、已验证在线根、工具参数与设备标识。
// 输出：工具结果和可选批次事件；提交前失败则回滚磁盘。
use rusqlite::Transaction;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{
    engine::Mutation,
    tools_files, tools_folders, tools_rights, tools_tags,
    undo::{Batch, Journal},
};
use crate::{
    db::AppDb,
    models::{IpcError, McpBatchSummary},
};

pub(super) fn execute(
    db: &AppDb,
    tx: Transaction<'_>,
    data: &std::path::Path,
    online: &[String],
    mutation: &Mutation,
    device_id: &str,
) -> Result<(Value, Option<McpBatchSummary>), IpcError> {
    if let Mutation::Organize {
        name,
        args,
        dry_run: true,
    } = mutation
    {
        let plan = plan(db, &tx, data, online, name, args.clone(), device_id)?;
        return Ok((
            json!({"dry_run": true, "summary": plan.summary, "affected_count": plan.affected_count, "preview": plan.preview}),
            None,
        ));
    }
    let mut journal = Journal::load(data)?;
    if let Mutation::Undo { id, dry_run: true } = mutation {
        let view = journal.preview_undo(&tx, data, online, id)?;
        let mut preview = json!(view);
        preview["dry_run"] = json!(true);
        return Ok((preview, None));
    }
    journal.recover(&tx, data, online)?;
    let mut fields = json!({});
    let (batch, reverse) = match mutation {
        Mutation::Undo { id, .. } => {
            let mut batch = journal.checked_undo(&tx, data, online, id)?;
            if let super::undo::Change::Files(change) = &mut batch.change {
                change.prepare_undo_notes(&tx, device_id)?;
            }
            (batch, true)
        }
        Mutation::Organize { name, args, .. } => {
            let plan = plan(db, &tx, data, online, name, args.clone(), device_id)?;
            if matches!(
                name.as_str(),
                "clipex_batch_fill_rights" | "clipex_manage_folders"
            ) {
                fields = plan.preview;
                if plan.affected_count == 0 {
                    fields["affected_count"] = json!(0);
                    return Ok((fields, None));
                }
            }
            (
                Batch {
                    view: McpBatchSummary {
                        batch_id: Uuid::new_v4().to_string(),
                        summary: plan.summary,
                        affected_count: plan.affected_count,
                        undone: false,
                        root_ids: plan.change.roots(&tx)?,
                    },
                    change: plan.change,
                },
                false,
            )
        }
    };
    journal.stage(data, batch.clone(), reverse)?;
    let files = match batch.change.apply(&tx, data, reverse, online, device_id) {
        Ok(files) => files,
        Err(error) => {
            drop(tx);
            if error.code != "file_rollback_failed" {
                let _ = journal.finish(data, false);
            }
            return Err(error);
        }
    };
    if let Err(error) = tx.commit() {
        if let Some(files) = files {
            files.rollback()?;
        }
        let _ = journal.finish(data, false);
        return Err(error.into());
    }
    if let Some(files) = files {
        files.commit();
    }
    // Commit is durable; if publication fails, the staged snapshot remains recoverable.
    let _ = journal.finish(data, true);
    let mut view = batch.view;
    view.undone = reverse;
    let mut output = json!(&view);
    for (key, value) in fields.as_object().expect("fixed preview object") {
        output[key] = value.clone();
    }
    Ok((output, Some(view)))
}

fn plan(
    db: &AppDb,
    tx: &Transaction<'_>,
    data: &std::path::Path,
    online: &[String],
    name: &str,
    args: Value,
    device_id: &str,
) -> Result<super::undo::Plan, IpcError> {
    match name {
        "clipex_merge_or_rename_tags" | "clipex_batch_tag_assets" => {
            tools_tags::plan(db, tx, name, args, online, device_id)
        }
        "clipex_batch_fill_rights" => tools_rights::plan(tx, args, online),
        "clipex_manage_folders" => tools_folders::plan(tx, data, args, online),
        _ => tools_files::plan(db, tx, data, name, args, online, device_id),
    }
}
