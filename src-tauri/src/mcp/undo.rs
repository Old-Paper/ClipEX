// 职责：持久化最近 20 个 MCP 整理批次及写前恢复状态。
// 输入：有界整理计划、数据库事务和独立私有 JSON 文件。
// 输出：批次摘要、可逆前后态、冲突时不覆盖已变更的素材。
use std::path::Path;

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    store,
    tools_files::{self, FileChange},
    tools_folders::{self, FolderChange},
    tools_rights::{self, RightsChange},
    tools_tags::{self, TagChange},
};
use crate::models::{IpcError, McpBatchSummary};

pub(super) struct Plan {
    pub summary: String,
    pub affected_count: u32,
    pub preview: Value,
    pub change: Change,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "snapshot", rename_all = "snake_case")]
pub(super) enum Change {
    Tags(TagChange),
    Files(FileChange),
    Rights(RightsChange),
    Folders(FolderChange),
}

impl Change {
    pub(super) fn roots(&self, tx: &Transaction<'_>) -> Result<Vec<String>, IpcError> {
        use std::collections::BTreeSet;
        let roots: BTreeSet<_> = match self {
            Self::Tags(change) => change.assets.iter()
                .map(|asset| tools_rights::asset_roots(tx, &asset.id))
                .collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect(),
            Self::Files(change) => change.items.iter().map(|item| item.root.clone()).collect(),
            Self::Rights(change) => change.0.iter().map(|item| item.root.clone()).collect(),
            Self::Folders(change) => std::iter::once(change.root_id.clone()).collect(),
        };
        Ok(roots.into_iter().collect())
    }
    fn is_at(
        &self,
        tx: &Transaction<'_>,
        data: &Path,
        after: bool,
        online: &[String],
    ) -> Result<bool, IpcError> {
        match self {
            Self::Tags(change) => tools_tags::is_at(tx, change, after, online),
            Self::Files(change) => tools_files::is_at(tx, data, change, after, online),
            Self::Rights(change) => tools_rights::is_at(tx, change, after, online),
            Self::Folders(change) => tools_folders::is_at(tx, data, change, after, online),
        }
    }

    pub(super) fn apply(
        &self,
        tx: &Transaction<'_>,
        data: &Path,
        reverse: bool,
        online: &[String],
        device: &str,
    ) -> Result<Option<Applied>, IpcError> {
        match self {
            Self::Tags(change) => {
                tools_tags::apply(tx, change, reverse, online)?;
                Ok(None)
            }
            Self::Files(change) => Ok(Some(Applied::Files(tools_files::apply(
                tx, data, change, reverse, online,
            )?))),
            Self::Folders(change) => Ok(Some(Applied::Folders(tools_folders::apply(
                tx, data, change, reverse, online,
            )?))),
            Self::Rights(change) => {
                tools_rights::apply(tx, change, reverse, online, device)?;
                Ok(None)
            }
        }
    }
}

pub(super) enum Applied {
    Files(tools_files::AppliedFiles),
    Folders(tools_folders::Applied),
}

impl Applied {
    pub(super) fn rollback(self) -> Result<(), IpcError> {
        match self {
            Self::Files(files) => files.rollback(),
            Self::Folders(folders) => folders.rollback(),
        }
    }

    pub(super) fn commit(self) {
        if let Self::Files(files) = self {
            files.commit();
        }
    }
}

const FILE: &str = "mcp_undo.json";
const RETAINED: usize = 20;
const MAX: usize = 32 * 1024 * 1024;
const FORMAT: u32 = 1;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Batch {
    pub view: McpBatchSummary,
    pub change: Change,
}

#[derive(Serialize, Deserialize)]
struct Pending {
    batch: Batch,
    reverse: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Journal {
    version: u32,
    batches: Vec<Batch>,
    pending: Option<Pending>,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            version: 0,
            batches: vec![],
            pending: None,
        }
    }
}

impl Journal {
    pub(super) fn load(data: &Path) -> Result<Self, IpcError> {
        let Some(bytes) = store::read(data, FILE, MAX)? else {
            return Ok(Self {
                version: FORMAT,
                ..Self::default()
            });
        };
        let journal: Self = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if journal.version != FORMAT || journal.batches.len() > RETAINED {
            return Err(invalid());
        }
        Ok(journal)
    }

    pub(super) fn recover(
        &mut self,
        tx: &Transaction<'_>,
        data: &Path,
        online: &[String],
    ) -> Result<(), IpcError> {
        let Some(pending) = self.pending.as_ref() else {
            return Ok(());
        };
        // Never guess if file and database states disagree after an interruption.
        let committed = pending
            .batch
            .change
            .is_at(tx, data, !pending.reverse, online)?;
        if !committed
            && !pending
                .batch
                .change
                .is_at(tx, data, pending.reverse, online)?
        {
            return Err(IpcError::new(
                "mcp_recovery_conflict",
                "上次整理尚待恢复；素材位置或元数据与快照不一致，已暂停外部整理。",
            ));
        }
        self.finish(data, committed)
    }

    pub(super) fn views(&self) -> Vec<McpBatchSummary> {
        self.batches
            .iter()
            .rev()
            .map(|batch| batch.view.clone())
            .collect()
    }

    pub(super) fn for_undo(&self, id: &str) -> Result<Batch, IpcError> {
        self.batches
            .iter()
            .find(|batch| batch.view.batch_id == id && !batch.view.undone)
            .cloned()
            .ok_or_else(|| {
                IpcError::new(
                    "mcp_batch_unavailable",
                    "批次不存在、已撤销或超出最近 20 批。",
                )
            })
    }

    pub(super) fn preview_undo(
        &self,
        tx: &Transaction<'_>,
        data: &Path,
        online: &[String],
        id: &str,
    ) -> Result<McpBatchSummary, IpcError> {
        if self.pending.is_some() {
            return Err(IpcError::new(
                "mcp_recovery_pending",
                "请先完成上次整理恢复。",
            ));
        }
        Ok(self.checked_undo(tx, data, online, id)?.view)
    }

    pub(super) fn checked_undo(
        &self,
        tx: &Transaction<'_>,
        data: &Path,
        online: &[String],
        id: &str,
    ) -> Result<Batch, IpcError> {
        let batch = self.for_undo(id)?;
        if !batch.change.is_at(tx, data, true, online)? {
            return Err(IpcError::new(
                "mcp_undo_conflict",
                "整理后的素材已变更，无法撤销。",
            ));
        }
        if let Change::Files(change) = &batch.change {
            tools_files::check_cleanup(tx, data, change, online)?;
        }
        Ok(batch)
    }

    pub(super) fn stage(
        &mut self,
        data: &Path,
        batch: Batch,
        reverse: bool,
    ) -> Result<(), IpcError> {
        if self.pending.is_some() {
            return Err(invalid());
        }
        self.pending = Some(Pending { batch, reverse });
        self.save(data)
    }

    pub(super) fn finish(&mut self, data: &Path, committed: bool) -> Result<(), IpcError> {
        let pending = self.pending.take().ok_or_else(invalid)?;
        if committed {
            if pending.reverse {
                let view = self
                    .batches
                    .iter_mut()
                    .find(|b| b.view.batch_id == pending.batch.view.batch_id)
                    .map(|b| &mut b.view)
                    .ok_or_else(invalid)?;
                view.undone = true;
            } else {
                self.batches.push(pending.batch);
                if self.batches.len() > RETAINED {
                    self.batches.remove(0);
                }
            }
        }
        self.save(data)
    }

    fn save(&self, data: &Path) -> Result<(), IpcError> {
        let bytes = serde_json::to_vec(self).map_err(|_| invalid())?;
        if bytes.len() > MAX {
            return Err(IpcError::new(
                "mcp_snapshot_limit",
                "可逆快照超出本机容量；未执行本批整理。",
            ));
        }
        store::write(data, FILE, &bytes)
    }
}

fn invalid() -> IpcError {
    IpcError::new("mcp_journal_invalid", "撤销日志不可用；未执行整理。")
}
