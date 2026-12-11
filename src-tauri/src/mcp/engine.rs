// 职责：串行执行 MCP 整理、预览与撤销，协调应用互斥和事务提交。
// 输入：已鉴权的工具调用、在线库、写权限及私有快照。
// 输出：结构化结果与已提交批次事件；失败时不发布成功事件。
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
};

use rusqlite::TransactionBehavior;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{
    ai_status, execute, tool_error::ToolError, tools_ai, tools_read, undo::Journal,
    write_budget::WriteBudget,
};
use crate::{
    db::AppDb,
    guard::Guard,
    models::{IpcError, McpBatchSummary},
};

pub(super) type Sink = dyn Fn(McpBatchSummary) + Send + Sync;

pub(super) struct Engine {
    pub(super) db: Arc<AppDb>,
    pub(super) data: PathBuf,
    import: Arc<Mutex<()>>,
    scan: Arc<Mutex<()>>,
    guard: Option<Arc<Guard>>,
    sink: RwLock<Option<Arc<Sink>>>,
    device_id: String,
    ai: Option<Arc<crate::ai::AiService>>,
    budget: Mutex<WriteBudget>,
}

impl Engine {
    pub(super) fn new(
        db: Arc<AppDb>,
        data: PathBuf,
        import: Arc<Mutex<()>>,
        scan: Arc<Mutex<()>>,
        guard: Option<Arc<Guard>>,
        device_id: String,
    ) -> Self {
        Self {
            db,
            data,
            import,
            scan,
            guard,
            sink: RwLock::new(None),
            device_id,
            ai: None,
            budget: Mutex::default(),
        }
    }

    pub(super) fn with_ai(mut self, ai: Arc<crate::ai::AiService>) -> Self {
        self.ai = Some(ai);
        self
    }

    pub(super) fn set_sink(&self, sink: Arc<Sink>) {
        *self.sink.write().unwrap() = Some(sink);
    }

    pub(super) fn clear_sink(&self) {
        self.sink.write().unwrap().take();
    }

    pub(super) fn list(&self) -> Result<Vec<McpBatchSummary>, IpcError> {
        Ok(Journal::load(&self.data)?.views())
    }

    pub(super) fn undo(&self, id: String) -> Result<McpBatchSummary, IpcError> {
        if Uuid::parse_str(&id).is_err() {
            return Err(invalid_args());
        }
        let result = self
            .write(Mutation::Undo { id, dry_run: false })
            .map_err(|err| err.base)?;
        serde_json::from_value(result).map_err(|_| internal())
    }

    pub(super) fn tool(
        &self,
        name: &str,
        mut args: Value,
        writes: bool,
    ) -> Result<Value, ToolError> {
        match name {
            "clipex_list_libraries"
            | "clipex_list_folders"
            | "clipex_list_tags"
            | "clipex_find_duplicates"
            | "clipex_search_assets"
            | "clipex_get_assets_detail" => Ok(tools_read::call(&self.db, &self.data, name, args)?),
            "clipex_ai_queue_status" => {
                let roots = tools_read::online_roots(&self.db, &self.data)?;
                Ok(ai_status::status(&self.db, self.ai.as_ref(), &roots, args)?)
            }
            "clipex_list_recent_batches" if args.as_object().is_some_and(|a| a.is_empty()) => {
                Ok(json!({"items": self.list()?}))
            }
            "clipex_list_recent_batches" => Err(invalid_args().into()),
            "clipex_undo_batch"
            | "clipex_merge_or_rename_tags"
            | "clipex_batch_tag_assets"
            | "clipex_batch_move_assets"
            | "clipex_enqueue_ai_analyze"
            | "clipex_manage_folders"
            | "clipex_batch_fill_rights"
            | "clipex_batch_update_assets"
            | "clipex_delete_assets" => {
                if !writes {
                    return Err(IpcError::new(
                        "mcp_write_disabled",
                        "请在 ClipEX 设置中开启「允许外部 AI 批量整理」。",
                    )
                    .into());
                }
                let fields = args.as_object_mut().ok_or_else(invalid_args)?;
                let dry_run = match fields.remove("dry_run") {
                    None => false,
                    Some(Value::Bool(value)) => value,
                    _ => return Err(invalid_args().into()),
                };
                self.budget.lock().unwrap().take()?;
                match name {
                    "clipex_undo_batch" => {
                        let id = fields
                            .remove("batch_id")
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .ok_or_else(invalid_args)?;
                        if !fields.is_empty() || Uuid::parse_str(&id).is_err() {
                            return Err(invalid_args().into());
                        }
                        self.write(Mutation::Undo { id, dry_run })
                    }
                    "clipex_delete_assets" => self.write(Mutation::Delete { args, dry_run }),
                    "clipex_enqueue_ai_analyze" => {
                        let (_import, _scan) = self.lock_operations()?;
                        let roots = tools_read::online_roots(&self.db, &self.data)?;
                        Ok(tools_ai::enqueue(
                            &self.db,
                            self.ai.as_ref(),
                            args,
                            &roots,
                            dry_run,
                        )?)
                    }
                    _ => self.write(Mutation::Organize {
                        name: name.to_owned(),
                        args,
                        dry_run,
                    }),
                }
            }
            _ => Err(IpcError::new("mcp_unknown_tool", "未注册该整理工具。").into()),
        }
    }

    fn lock_operations(
        &self,
    ) -> Result<(std::sync::MutexGuard<'_, ()>, std::sync::MutexGuard<'_, ()>), IpcError> {
        let import = self.import.try_lock().map_err(|_| {
            IpcError::new(
                "folder_busy",
                "另一项素材或目录操作正在进行，请等待完成后重试。",
            )
        })?;
        let scan = self
            .scan
            .try_lock()
            .map_err(|_| IpcError::new("scan_busy", "索引扫描正在进行，请等待扫描结束后重试。"))?;
        Ok((import, scan))
    }

    fn write(&self, mutation: Mutation) -> Result<Value, ToolError> {
        let (_import, _scan) = self.lock_operations()?;
        let work = if mutation.moves_files() {
            self.guard.as_ref().map(|g| g.begin_work()).transpose()?
        } else {
            None
        };
        let cancel = work.as_ref().map(|w| w.cancel.clone());
        let roots = tools_read::online_roots(&self.db, &self.data)?;
        let online: Vec<String> = roots.into_iter().map(|r| r.root_id).collect();
        let data = self.data.clone();
        let db = self.db.clone();
        let device_id = self.device_id.clone();
        let (value, summary) = self.db.writer().try_execute(move |conn| {
            Ok((|| {
                if cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
                    return Err(
                        IpcError::new("guard_paused", "守护已暂停磁盘整理，请稍后重试。").into(),
                    );
                }
                if let Mutation::Delete { args, dry_run } = &mutation {
                    return Ok((
                        execute::delete(conn, &data, &online, args.clone(), *dry_run)?,
                        None,
                    ));
                }
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                execute::execute(&db, tx, &data, &online, &mutation, &device_id)
            })())
        })??;
        if let Some(view) = summary {
            if let Some(sink) = self.sink.read().unwrap().as_ref() {
                sink(view);
            }
        }
        Ok(value)
    }
}

pub(super) enum Mutation {
    Undo {
        id: String,
        dry_run: bool,
    },
    Organize {
        name: String,
        args: Value,
        dry_run: bool,
    },
    Delete {
        args: Value,
        dry_run: bool,
    },
}

impl Mutation {
    fn moves_files(&self) -> bool {
        match self {
            Self::Undo { dry_run, .. } | Self::Delete { dry_run, .. } => !dry_run,
            Self::Organize { name, dry_run, .. } => {
                !dry_run
                    && matches!(
                        name.as_str(),
                        "clipex_batch_move_assets"
                            | "clipex_batch_update_assets"
                            | "clipex_manage_folders"
                    )
            }
        }
    }
}

pub(super) fn invalid_args() -> IpcError {
    IpcError::new("invalid_args", "工具参数不符合要求。")
}
fn internal() -> IpcError {
    IpcError::new("mcp_internal", "整理操作未能完成。")
}
