// 职责：汇总所有 Tauri IPC 命令（窄接口，薄层转发）。
// 输入：前端 invoke 调用与托管的 AppState。
// 输出：可注册到 generate_handler! 的命令函数；新增命令须同步 build.rs 清单与 capability。
pub(crate) mod ai;
pub(crate) mod ai_search;
pub(crate) mod browser_tabs;
pub mod drag;
pub mod folders;
pub mod health;
pub mod import;
pub mod library;
pub(crate) mod mcp;
pub mod media;
pub(crate) mod media_engine;
pub(crate) mod media_specs;
pub mod metadata;
pub(crate) mod onboarding;
pub(crate) mod portal;
pub(crate) mod reveal_asset;
pub(crate) mod rights;
pub mod shell;
pub(crate) mod sniffer;
pub mod still;
pub mod sync;
pub mod trash;
pub(crate) mod update;
pub mod video;
