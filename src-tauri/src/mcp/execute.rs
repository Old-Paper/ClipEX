// 职责：执行 MCP 批次预览、写前日志、事务提交与失败回滚。
// 输入：单写者事务、已验证在线根、工具参数与设备标识。
// 输出：工具结果和可选批次事件；提交前失败则回滚磁盘。
use rusqlite::Transaction;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{
    engine::Mutation,
    tool_error::ToolError,
    tools_files, tools_folders, tools_rights, tools_tags,
    undo::{Batch, Journal},
};
use crate::{db::AppDb, models::McpBatchSummary};

pub(super) fn execute(
    db: &AppDb,
    tx: Transaction<'_>,
    data: &std::path::Path,
    online: &[String],
    mutation: &Mutation,
    device_id: &str,
) -> Result<(Value, Option<McpBatchSummary>), ToolError> {
    let mut journal = Journal::load(data)?;
    let (batch, reverse, fields) = match mutation {
        Mutation::Undo { id, dry_run: true } => {
            let view = journal.preview_undo(&tx, data, online, id)?;
            let mut output = json!(view);
            output["dry_run"] = json!(true);
            return Ok((output, None));
        }
        Mutation::Undo { id, dry_run: false } => {
            journal.recover(&tx, data, online)?;
            let mut batch = journal.checked_undo(&tx, data, online, id)?;
            if let super::undo::Change::Files(change) = &mut batch.change {
                change.prepare_undo_notes(&tx, device_id)?;
            }
            (batch, true, json!({}))
        }
        Mutation::Delete { .. } => unreachable!("deletion owns its writer transactions"),
        Mutation::Organize {
            name,
            args,
            dry_run,
        } => {
            if *dry_run {
                journal.check_no_pending()?;
            } else {
                journal.recover(&tx, data, online)?;
            }
            let plan = plan(db, &tx, data, online, name, args.clone(), device_id)?;
            let mut fields = plan.preview;
            if *dry_run {
                let preview = fields.clone();
                fields["preview"] = preview;
            }
            if *dry_run || plan.affected_count == 0 {
                fields["dry_run"] = json!(dry_run);
                fields["summary"] = json!(plan.summary);
                fields["affected_count"] = json!(plan.affected_count);
                fields["batch_id"] = Value::Null;
                return Ok((fields, None));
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
                fields,
            )
        }
    };
    journal.stage(data, batch.clone(), reverse)?;
    let files = match batch.change.apply(&tx, data, reverse, online, device_id) {
        Ok(files) => files,
        Err(error) => {
            drop(tx);
            if !matches!(
                error.base.code.as_str(),
                "file_rollback_failed" | "folder_rollback_failed"
            ) {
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
    // Commit is durable; failed publication leaves the staged snapshot recoverable.
    let mut view = batch.view;
    view.undone = reverse;
    let mut output = fields;
    output
        .as_object_mut()
        .unwrap()
        .extend(json!(&view).as_object().unwrap().clone());
    output["dry_run"] = json!(false);
    if journal.finish(data, true).is_err() {
        output["journal_pending"] = json!(true);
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
) -> Result<super::undo::Plan, ToolError> {
    Ok(match name {
        "clipex_merge_or_rename_tags" | "clipex_batch_tag_assets" => {
            tools_tags::plan(db, tx, name, args, online, device_id)?
        }
        "clipex_batch_fill_rights" => tools_rights::plan(tx, args, online)?,
        "clipex_manage_folders" => tools_folders::plan(tx, data, args, online)?,
        _ => tools_files::plan(db, tx, data, name, args, online, device_id)?,
    })
}

pub(super) fn delete(
    conn: &mut rusqlite::Connection,
    data: &std::path::Path,
    online: &[String],
    args: Value,
    dry_run: bool,
) -> Result<Value, ToolError> {
    let mut journal = Journal::load(data)?;
    if dry_run {
        journal.check_no_pending()?;
    } else {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        journal.recover(&tx, data, online)?;
        tx.commit()?;
    }
    let receipt = super::tools_delete::delete(conn, data, online, args, dry_run)?;
    if receipt["failed_count"].as_u64().unwrap_or(0) > 0 {
        return Err(ToolError::with_details(
            crate::models::IpcError::new(
                "mcp_delete_incomplete",
                "部分素材无法完成删除。请查看 receipt.items，只重试未完成的素材。",
            ),
            json!({"receipt":receipt}),
        ));
    }
    Ok(receipt)
}
