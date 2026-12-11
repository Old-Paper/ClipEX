// 职责：汇总 SQLite 连接、迁移、单写者与只读句柄子模块。
// 输入：本地应用数据目录下的库文件路径。
// 输出：对外暴露 AppDb / DbWriter / 迁移入口；不在此写 SQL 业务。
pub(crate) mod ai;
mod ai_search;
mod ai_search_page;
mod ai_search_rank;
mod cards;
mod cards_options;
mod cards_query;
pub(crate) mod colors;
pub mod connection;
mod copyright_evidence;
mod copyright_status;
pub(crate) mod enrichment;
pub mod error;
mod edit_history;
pub(crate) mod fast_index;
mod fast_rebind;
pub(crate) mod folder_index;
mod folders;
pub mod handle;
pub(crate) mod index;
pub(crate) mod live_index;
pub mod migrate;
mod natural_sort;
pub(crate) mod notes;
pub(crate) mod rights;
mod roots;
pub(crate) mod sync_meta;
pub(crate) mod tags;
pub mod writer;

pub use error::DbError;
pub use handle::{AppDb, DbHealth};
pub(crate) use notes::next_note_version;
pub(crate) use roots::MediaRoot;
pub use writer::DbWriter;
mod subfolder_covers;
