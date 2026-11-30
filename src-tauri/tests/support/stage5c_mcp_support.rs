// 职责：为 MCP 集成测试复用合成资产与回环客户端。
// 输入：临时数据库、已挂载临时库及服务实例。
// 输出：有索引的测试素材和仅访问回环的客户端。
use clipex_lib::{db::AppDb, mcp::McpService, media::fast_fingerprint, models::McpConfig};
use rusqlite::params;
use serde_json::Value;
use std::{fs, path::Path, time::UNIX_EPOCH};
use uuid::Uuid;

#[path = "stage5c_mcp_client.rs"]
pub mod client;
use client::Client;

pub fn client(service: &McpService, allow_writes: bool) -> Client {
    service
        .save_config(McpConfig {
            enabled: true,
            port: 0,
            allow_writes,
            ..Default::default()
        })
        .unwrap();
    let config = service.copy_client_config().unwrap();
    let config: Value = serde_json::from_str(&config.client_config).unwrap();
    let server = &config["mcpServers"]["clipex"];
    let url = url::Url::parse(server["url"].as_str().unwrap()).unwrap();
    assert_eq!(url.scheme(), "http");
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    assert_eq!(url.path(), "/mcp");
    let auth = server["headers"]["Authorization"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(auth
        .strip_prefix("Bearer ")
        .is_some_and(|token| token.len() >= 32));
    Client {
        port: url.port().unwrap(),
        auth,
    }
}

pub fn seed(
    db: &AppDb,
    library: &Path,
    root_id: &str,
    device: &str,
    relative: &str,
    content: &[u8],
) -> String {
    let file = library.join(relative);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, content).unwrap();
    let fingerprint = fast_fingerprint(&file).unwrap();
    let metadata = file.metadata().unwrap();
    let mtime = metadata
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        / 100;
    let size = i64::try_from(metadata.len()).unwrap();
    let mtime = i64::try_from(mtime).unwrap();
    let root = root_id.to_owned();
    let device = device.to_owned();
    let relative = relative.to_owned();
    let id = Uuid::new_v4().to_string();
    let asset = id.clone();
    db.writer()
        .execute(move |conn| {
            let path_key: String = conn.query_row(
                "SELECT path_key FROM roots WHERE root_id=?1",
                [&root],
                |r| r.get(0),
            )?;
            let path_key = format!("{path_key}/{relative}");
            let path_key = if cfg!(windows) {
                path_key.to_lowercase()
            } else {
                path_key
            };
            let name = relative.rsplit('/').next().unwrap();
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
                    VALUES(?1,?2,?3,1,?4)",
                params![asset, size, fingerprint, device],
            )?;
            tx.execute(
                "INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key)
                    VALUES(?1,?2,?3,?4,?5,?6)",
                params![asset, root, relative, name, mtime, path_key],
            )?;
            tx.execute(
                "INSERT INTO media_meta(asset_id,media_type,ext,duration_ms,indexed_at)
                    VALUES(?1,'audio','mp3',1880,1)",
                [&asset],
            )?;
            tx.commit()
        })
        .unwrap();
    id
}
