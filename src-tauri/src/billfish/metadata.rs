// 职责：匹配选中根的在线素材，规划并以既有记录时钟提交元数据。
// 输入：一致的 ClipEX SQLite 快照、Billfish 提取结果及用户开关。
// 输出：脱敏预览与真实写入计数；不触碰素材文件和物理路径。
use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection};

use super::{
    source::{windows_key, Library},
    BillfishImportPreview, BillfishImportRequest, BillfishImportResult, BillfishNotePolicy,
};
use crate::db::{notes::unix_ms, sync_meta::NOTE_LWW_CLOCK_PATH, tags::touch_label_set};

const NOTE_LIMIT: usize = 256 * 1024;

#[derive(Default)]
pub(super) struct Plan<'a> {
    pub preview: BillfishImportPreview,
    pub provisional: Option<String>,
    changes: Vec<Change<'a>>,
}

#[derive(Default)]
struct Change<'a> {
    asset_id: String,
    note: Option<String>,
    rating: Option<u8>,
    tags: Vec<&'a str>,
}

pub(super) fn plan<'a>(
    conn: &Connection,
    lib: &'a Library,
    req: &BillfishImportRequest,
) -> rusqlite::Result<Plan<'a>> {
    let mut locations = HashMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT l.rel_path,l.asset_id,a.rating,n.body,a.fingerprint FROM locations l
        JOIN assets a USING(asset_id) LEFT JOIN notes n USING(asset_id)
        WHERE l.root_id=?1 AND l.missing=0",
    )?;
    let mut rows = stmt.query([&req.root_id])?;
    while let Some(row) = rows.next()? {
        let rel: String = row.get(0)?;
        let id: String = row.get(1)?;
        let rating: u8 = row.get(2)?;
        let note: Option<String> = row.get(3)?;
        let pending = row.get_ref(4)?.as_str()? == crate::db::enrichment::PENDING_FINGERPRINT;
        locations
            .entry(windows_key(&rel))
            .and_modify(|location| *location = None)
            .or_insert(Some((id, rating, note, pending)));
    }
    let mut counts = HashMap::<&str, usize>::new();
    for key in lib.files.iter().filter_map(|file| file.key.as_deref()) {
        *counts.entry(key).or_default() += 1;
    }
    let mut plan = Plan::default();
    let mut new_tags = HashSet::new();
    let mut bound = conn.prepare_cached("SELECT tag FROM asset_tags WHERE asset_id=?1")?;
    let mut known = conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM asset_tags WHERE tag=?1)")?;
    for file in &lib.files {
        let location = file
            .key
            .as_deref()
            .filter(|key| counts[key] == 1)
            .and_then(|key| locations.remove(key))
            .flatten();
        let Some((asset_id, rating, note, pending)) = location else {
            plan.preview.unmatched += 1;
            continue;
        };
        if pending && plan.provisional.is_none() {
            plan.provisional = Some(asset_id.clone());
        }
        plan.preview.matched += 1;
        let mut change = Change {
            asset_id,
            ..Change::default()
        };
        if let Some(incoming) = file.note.as_deref().filter(|_| req.import_notes) {
            change.note = next_note(note.as_deref(), incoming, req.note_policy);
            if change.note.is_some() {
                plan.preview.notes_add += 1;
            } else {
                plan.preview.notes_skip += 1;
            }
        }
        if let Some(incoming) = file.rating.filter(|_| req.import_ratings) {
            if rating == 0 {
                change.rating = Some(incoming);
                plan.preview.ratings_add += 1;
            } else {
                plan.preview.ratings_skip += 1;
            }
        }
        if req.import_tags && !file.tags.is_empty() {
            let current = bound
                .query_map([&change.asset_id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<HashSet<_>>>()?;
            for tag in file.tags.iter().filter(|tag| !current.contains(*tag)) {
                change.tags.push(tag);
                plan.preview.tag_bindings += 1;
                if !new_tags.contains(tag.as_str())
                    && !known.query_row([tag], |r| r.get::<_, bool>(0))?
                {
                    new_tags.insert(tag.as_str());
                }
            }
        }
        if change.note.is_some() || change.rating.is_some() || !change.tags.is_empty() {
            plan.changes.push(change);
        }
    }
    plan.preview.tags_create = new_tags.len() as u32;
    Ok(plan)
}

impl Plan<'_> {
    pub(super) fn apply(
        self,
        conn: &Connection,
        device: &str,
    ) -> rusqlite::Result<BillfishImportResult> {
        let now = unix_ms();
        let mut save_note = conn.prepare_cached(
            "INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES(?1,?2,?3,?4)
             ON CONFLICT(asset_id) DO UPDATE SET body=excluded.body,
                 updated_at=max(notes.updated_at+1,excluded.updated_at),device_id=excluded.device_id,
                 extra_json=CASE WHEN json_valid(notes.extra_json)
                     THEN json_remove(notes.extra_json,?5) ELSE notes.extra_json END",
        )?;
        let mut set_rating = conn.prepare_cached(
            "UPDATE assets SET rating=?2,updated_at=max(updated_at+1,?3),device_id=?4 WHERE asset_id=?1",
        )?;
        let mut add_tag =
            conn.prepare_cached("INSERT INTO asset_tags(asset_id,tag) VALUES(?1,?2)")?;
        for change in self.changes {
            let id = change.asset_id;
            if let Some(note) = change.note {
                save_note.execute(params![id, note, now, device, NOTE_LWW_CLOCK_PATH])?;
            }
            if let Some(rating) = change.rating {
                set_rating.execute(params![id, rating, now, device])?;
            }
            if !change.tags.is_empty() {
                touch_label_set(conn, &id, now, device)?;
                for tag in change.tags {
                    add_tag.execute(params![id, tag])?;
                }
            }
        }
        Ok(BillfishImportResult {
            notes_updated: self.preview.notes_add,
            ratings_updated: self.preview.ratings_add,
            tags_created: self.preview.tags_create,
            tag_bindings_added: self.preview.tag_bindings,
            ..BillfishImportResult::default()
        })
    }
}

fn next_note(current: Option<&str>, incoming: &str, policy: BillfishNotePolicy) -> Option<String> {
    if incoming.len() > NOTE_LIMIT {
        return None;
    }
    let Some(current) = current.filter(|s| !s.is_empty()) else {
        return Some(incoming.to_owned());
    };
    if matches!(policy, BillfishNotePolicy::SkipExisting)
        || current.len() + 2 + incoming.len() > NOTE_LIMIT
        || already_present(current, incoming)
    {
        return None;
    }
    Some(format!("{current}\n\n{incoming}"))
}

fn already_present(current: &str, incoming: &str) -> bool {
    let starts = std::iter::once(0).chain(
        current
            .match_indices('\n')
            .filter_map(|(i, _)| (i > 0 && current.as_bytes()[i - 1] == b'\n').then_some(i + 1)),
    );
    starts.into_iter().any(|start| {
        current[start..]
            .strip_prefix(incoming)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with("\n\n"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_is_idempotent_and_preserves_existing_text() {
        let policy = BillfishNotePolicy::AppendExisting;
        let incoming = "素材备用\r\n\n保留空行";
        assert_eq!(next_note(None, " \n ", policy).as_deref(), Some(" \n "));
        assert!(next_note(Some(" "), "新备注", BillfishNotePolicy::SkipExisting).is_none());
        let existing = " 手写备注\r\n尾行  ";
        let next = next_note(Some(existing), incoming, policy).unwrap();
        assert_eq!(next, format!("{existing}\n\n{incoming}"));
        assert!(next_note(Some(&next), incoming, policy).is_none());
        let later = format!("{next}\n\n别的段落");
        assert!(next_note(Some(&later), incoming, policy).is_none());
        assert!(next_note(Some("手写提及素材备用"), incoming, policy).is_some());
    }
}
