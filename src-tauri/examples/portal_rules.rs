// 职责：让 Node 离线断言直接调用生产版素材网纯规则。
// 输入：stdin 上的 JSON 用例数组与合成页面元数据。
// 输出：stdout 上的 JSON 结果；不启动 Tauri、不访问数据库或网络。
use std::io::{self, Read};

use clipex_lib::portal::{metadata, sites, transfer::PageMetadata};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "snake_case")]
enum Case {
    Presets,
    Custom {
        url: String,
    },
    Media {
        site: String,
        page: String,
        filename: String,
        metadata: PageMetadata,
    },
    Certificate {
        text: String,
    },
}

fn check(case: Case) -> Value {
    match case {
        Case::Presets => json!(sites::builtins()),
        Case::Custom { url } => match sites::validate_custom_url(&url) {
            Ok(url) => json!({"url":url.as_str()}),
            Err(err) => json!({"error":err.code}),
        },
        Case::Media {
            site,
            page,
            filename,
            metadata: meta,
        } => {
            let site = sites::normalize_builtin(&site).expect("built-in test site");
            match metadata::derive(&site, &page, &filename, &meta, false) {
                Ok(item) => json!(item),
                Err(err) => json!({"error":err.code}),
            }
        }
        Case::Certificate { text } => match metadata::parse_certificate(&text) {
            Ok(id) => json!({"id":id}),
            Err(err) => json!({"error":err.code}),
        },
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let cases: Vec<Case> = serde_json::from_str(&input)?;
    let results: Vec<_> = cases.into_iter().map(check).collect();
    serde_json::to_writer(io::stdout().lock(), &results)?;
    Ok(())
}
