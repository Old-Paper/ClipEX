// 职责：维护 MCP 服务的本机生命周期、密钥更新与受控用户接口。
// 输入：应用状态或隔离测试库、私有目录、显式设置与用户操作。
// 输出：脱敏状态、监听服务、一键复制片段及最近整理批次。
mod ai_status;
mod asset_scope;
mod config;
mod engine;
mod execute;
mod http;
mod protocol;
mod read_rights_filter;
mod schema;
mod server;
mod store;
mod token;
mod tool_error;
mod tools_ai;
mod tools_delete;
mod tools_files;
mod tools_folders;
mod tools_read;
mod tools_rights;
mod tools_tags;
mod undo;
mod write_budget;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use serde_json::json;
use tauri::{Emitter, EventTarget};

use self::{
    config::{validate_port, Settings},
    engine::Engine,
    server::Server,
    token::Token,
};
use crate::{
    db::AppDb,
    models::{IpcError, McpBatchSummary, McpClientConfig, McpConfig, McpStatus},
    state::AppState,
};

pub(crate) use store::DIR as PRIVATE_DIR;

pub struct McpService {
    engine: Arc<Engine>,
    control: Mutex<Control>,
    ephemeral_port: bool,
}

#[derive(Default)]
struct Control {
    settings: Settings,
    server: Option<Server>,
    token_present: bool,
    suffix: Option<String>,
    startup_error: Option<String>,
}

impl McpService {
    /// Standalone service for synthetic integration libraries; supports ephemeral ports.
    pub fn new(db: Arc<AppDb>, data_dir: PathBuf) -> Self {
        Self::standalone(db, data_dir, None)
    }

    /// Standalone service with the real AI queue, without a desktop app handle.
    pub fn standalone(
        db: Arc<AppDb>,
        data_dir: PathBuf,
        ai: Option<Arc<crate::ai::AiService>>,
    ) -> Self {
        let engine = Engine::new(
            db,
            data_dir,
            Default::default(),
            Default::default(),
            None,
            uuid::Uuid::new_v4().to_string(),
        );
        let engine = match ai {
            Some(ai) => engine.with_ai(ai),
            None => engine,
        };
        Self::open(engine, true)
    }

    pub(crate) fn for_app(state: &AppState, app: tauri::AppHandle, isolated: bool) -> Self {
        let engine = Engine::new(
            state.db.clone(),
            state.data_dir.clone(),
            state.import_slot.clone(),
            state.scan_slot.clone(),
            Some(state.guard.clone()),
            state.device_id.clone(),
        );
        let engine = engine.with_ai(state.ai.clone());
        engine.set_sink(Arc::new(move |batch| {
            let _ = app.emit_to(
                EventTarget::webview_window("main"),
                "mcp-batch-changed",
                batch,
            );
        }));
        Self::open(engine, isolated)
    }

    fn open(engine: Engine, ephemeral_port: bool) -> Self {
        let mut control = Control::default();
        let result = Settings::load(&engine.data);
        let engine = Arc::new(engine);
        match result {
            Ok(settings) => {
                control.settings = settings;
                let startup = (|| {
                    validate_port(control.settings.config.port, ephemeral_port)?;
                    let token = Token::load(&engine.data)?;
                    if let Some(token) = &token {
                        control.note_token(token);
                    }
                    if control.settings.config.enabled {
                        let token = Arc::new(
                            token
                                .map(Ok)
                                .unwrap_or_else(|| Token::rotate(&engine.data))?,
                        );
                        control.note_token(&token);
                        let config = control.settings.config;
                        control.server = Some(Server::start(
                            config.port,
                            token,
                            config.allow_writes,
                            engine.clone(),
                        )?);
                    }
                    Ok::<_, IpcError>(())
                })();
                control.startup_error = startup.err().map(|e| e.message);
            }
            Err(e) => control.startup_error = Some(e.message),
        }
        Self {
            engine,
            control: Mutex::new(control),
            ephemeral_port,
        }
    }

    pub fn status(&self) -> McpStatus {
        self.control.lock().unwrap().status()
    }

    pub fn save_config(&self, config: McpConfig) -> Result<McpStatus, IpcError> {
        validate_port(config.port, self.ephemeral_port)?;
        let mut ctl = self.control.lock().unwrap();
        let token = if config.enabled {
            let token = Token::load(&self.engine.data)?
                .map(Ok)
                .unwrap_or_else(|| Token::rotate(&self.engine.data))?;
            ctl.note_token(&token);
            Some(Arc::new(token))
        } else {
            None
        };
        let reuse = ctl.server.is_some() && ctl.settings.config.port == config.port;
        let mut replacement = if let Some(token) = token.as_ref().filter(|_| !reuse) {
            Some(Server::start(
                config.port,
                token.clone(),
                config.allow_writes,
                self.engine.clone(),
            )?)
        } else {
            None
        };
        let previous = ctl.settings.config;
        ctl.settings.config = config;
        if let Err(error) = ctl.settings.save(&self.engine.data) {
            ctl.settings.config = previous;
            return Err(error);
        }
        if let Some(token) = token.filter(|_| reuse) {
            if let Some(server) = &ctl.server {
                server.reconfigure(token, config.allow_writes);
            }
        } else {
            ctl.server = replacement.take();
        }
        ctl.startup_error = None;
        Ok(ctl.status())
    }

    pub fn rotate_token(&self) -> Result<McpStatus, IpcError> {
        let mut ctl = self.control.lock().unwrap();
        if !ctl.settings.config.enabled {
            return Err(off());
        }
        let token = Arc::new(Token::rotate(&self.engine.data)?);
        ctl.note_token(&token);
        if let Some(server) = &ctl.server {
            server.reconfigure(token, ctl.settings.config.allow_writes);
        }
        Ok(ctl.status())
    }

    pub fn copy_client_config(&self) -> Result<McpClientConfig, IpcError> {
        let ctl = self.control.lock().unwrap();
        let port = ctl.server.as_ref().ok_or_else(off)?.port();
        let token = Token::load(&self.engine.data)?.ok_or_else(off)?;
        let client_config = serde_json::to_string_pretty(&json!({"mcpServers":{"clipex":{
            "type":"http", "url":format!("http://127.0.0.1:{port}/mcp"),
            "headers":{"Authorization":format!("Bearer {}", token.clear())}
        }}}))
        .expect("fixed configuration is serializable");
        Ok(McpClientConfig { client_config })
    }

    pub fn list_batches(&self) -> Result<Vec<McpBatchSummary>, IpcError> {
        self.engine.list()
    }

    // Local undo remains available with the server or its remote write grant off.
    pub fn undo_batch(&self, batch_id: String) -> Result<McpBatchSummary, IpcError> {
        self.engine.undo(batch_id)
    }

    pub(crate) fn shutdown(&self) {
        self.engine.clear_sink();
        self.control.lock().unwrap().server.take();
    }
}

impl Control {
    fn note_token(&mut self, token: &Token) {
        self.token_present = true;
        self.suffix = Some(token.suffix());
    }

    fn status(&self) -> McpStatus {
        McpStatus {
            config: self.settings.config,
            listening_port: self.server.as_ref().map(Server::port),
            has_token: self.token_present,
            token_suffix: self.suffix.clone(),
            startup_error: self.startup_error.clone(),
        }
    }
}

fn off() -> IpcError {
    IpcError::new("mcp_disabled", "请先启用本机 MCP 服务。")
}

#[cfg(test)]
mod polish_b2_mcp_tools;
