// 职责：按 UUID 读取在线素材的完整备注、标签及可公开的元数据。
// 输入：有限数量的 UUID、已挂载在线根和只读索引/规格缓存。
// 输出：MCP 专用详情与缺失清单，不读取证书正文或返回绝对文件路径。
use std::{collections::HashSet, path::Path};

use rusqlite::{OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    fields::{Fields, DETAIL_FIELDS},
    note, online_roots, projection, specs, validate_relative,
};
use crate::{
    db::{tags::read_tags, AppDb},
    folders::paths::PinnedDir,
    identity::validate_uuid,
    models::{validate_source_url, IpcError, LicenseStatus},
    rights_rules::{EffectiveRightsBadge, CERTIFICATE_WHITESPACE},
};

pub(in crate::mcp) const DETAIL_LIMIT: usize = 500;

const QUERY: &str = "SELECT l.root_id,l.rel_path,l.file_name,COALESCE(m.media_type,'other'),
    a.rating,n.body,m.duration_ms,m.width,m.height,m.video_codec,
    x.asset_category,x.summary,x.moods_json,r.license_status,r.source_platform,r.author_name,
    r.source_url,r.license_label,COALESCE(length(CAST(trim(r.certificate_text,?2) AS BLOB))>0,0)
    FROM locations l JOIN assets a USING(asset_id)
    LEFT JOIN notes n USING(asset_id)
    LEFT JOIN media_meta m USING(asset_id)
    LEFT JOIN asset_ai x ON x.asset_id=a.asset_id AND x.status='ready'
    LEFT JOIN asset_rights r USING(asset_id)
    WHERE l.asset_id=?1 AND l.missing=0 AND l.root_id IN (SELECT value FROM json_each(?3))";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Args {
    asset_ids: Vec<String>,
    fields: Option<Vec<String>>,
}

#[derive(Serialize)]
pub(super) struct Page {
    items: Vec<Value>,
    missing: Vec<String>,
}

#[derive(Serialize)]
struct Detail {
    asset_id: String,
    root_id: String,
    relative_path: String,
    file_name: String,
    media_kind: String,
    rating: u8,
    tags: Vec<String>,
    has_note: bool,
    note_summary: Option<String>,
    note_body: String,
    specs: specs::Summary,
    ai: Option<Insight>,
    rights: Rights,
}

#[derive(Serialize)]
struct Insight {
    category: String,
    summary: Option<String>,
    moods: Vec<String>,
}

#[derive(Serialize)]
struct Rights {
    rights_status: LicenseStatus,
    effective_badge: EffectiveRightsBadge,
    source_platform: Option<String>,
    author: Option<String>,
    source_url: Option<String>,
    has_certificate: bool,
}

pub(super) fn get(db: &AppDb, data: &Path, args: Args) -> Result<Page, IpcError> {
    let fields = Fields::new(args.fields, DETAIL_FIELDS)?;
    let mut ids = args.asset_ids;
    if !(1..=DETAIL_LIMIT).contains(&ids.len()) {
        return Err(IpcError::new(
            "mcp_detail_limit",
            format!("asset_ids 必须包含 1 至 {DETAIL_LIMIT} 个素材 ID。"),
        ));
    }
    for id in &ids {
        validate_uuid(id)?;
    }
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let roots = online_roots(db, data)?;
    let scope = serde_json::json!(roots.iter().map(|root| &root.root_id).collect::<Vec<_>>());
    let mut page = Page {
        items: vec![],
        missing: vec![],
    };
    let mut items = db.read(|conn| {
        let mut items = Vec::new();
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(QUERY)?;
            let scope = scope.to_string();
            for id in ids {
                let item = stmt
                    .query_row([id.as_str(), CERTIFICATE_WHITESPACE, &scope], |row| {
                        read(row, &id, &fields)
                    })
                    .optional()?;
                let Some(mut item) = item.filter(|item| {
                    validate_relative(&item.relative_path).is_ok()
                        && !item.relative_path.is_empty()
                        && item.relative_path.rsplit('/').next() == Some(&item.file_name)
                }) else {
                    page.missing.push(id);
                    continue;
                };
                if fields.includes("tags") {
                    item.tags = read_tags(&tx, &id)?
                        .into_iter()
                        .map(|tag| note::redact_paths(&tag).into_owned())
                        .collect();
                }
                items.push(item);
            }
        }
        tx.commit()?;
        Ok(items)
    })?;
    if fields.includes("specs") {
        enrich(data, &roots, &mut items);
    }
    page.items = fields.project(items)?;
    Ok(page)
}

fn enrich(data: &Path, roots: &[crate::db::MediaRoot], items: &mut [Detail]) {
    if let Ok(cache) = PinnedDir::existing(&data.join("cache/media_preview")) {
        for item in items {
            if let Some(root) = roots.iter().find(|root| root.root_id == item.root_id) {
                if let Some(specs) =
                    specs::cached(&cache, root, data, &item.asset_id, &item.relative_path)
                {
                    item.specs.enrich(specs);
                }
            }
        }
    }
}

fn read(row: &Row<'_>, id: &str, fields: &Fields) -> rusqlite::Result<Detail> {
    let body = projection::text(row, 5)?;
    let facts = projection::rule_input(row, [13, 14, 17, 18])?;
    let ai = projection::safe_text(row.get(10)?, 64)
        .map(|category| -> rusqlite::Result<_> {
            Ok(Insight {
                category,
                summary: projection::safe_text(row.get(11)?, 500),
                moods: projection::safe_words(row.get(12)?, 5),
            })
        })
        .transpose()?;
    Ok(Detail {
        asset_id: id.to_owned(),
        root_id: row.get(0)?,
        relative_path: row.get(1)?,
        file_name: row.get(2)?,
        media_kind: row.get(3)?,
        rating: row.get(4)?,
        tags: Vec::new(),
        has_note: !body.trim().is_empty(),
        note_summary: note::summary(body),
        note_body: if fields.includes("note_body") {
            note::redact_paths(body).into_owned()
        } else {
            String::new()
        },
        specs: specs::Summary {
            duration_ms: row.get(6)?,
            width: row.get(7)?,
            height: row.get(8)?,
            video_codec: projection::safe_text(row.get(9)?, 64),
            ..Default::default()
        },
        ai,
        rights: Rights {
            rights_status: facts.status,
            effective_badge: facts.badge(),
            source_platform: projection::safe_text(row.get(14)?, 128),
            author: projection::safe_text(row.get(15)?, 256),
            source_url: source_url(projection::text(row, 16)?),
            has_certificate: facts.has_certificate,
        },
    })
}

fn source_url(raw: &str) -> Option<String> {
    let mut url = validate_source_url(raw).ok()?;
    // Query strings and fragments can carry signed credentials or local metadata.
    url.set_query(None);
    url.set_fragment(None);
    let value = url.to_string();
    (note::redact_paths(&value).as_ref() == value).then_some(value)
}
