// 职责：按不重叠的索引范围聚合直属子目录计数与缓存封面。
// 输入：已验证的挂载根、物理子目录、私有缓存目录。
// 输出：每个子目录的在线递归素材数及首个可用缓存封面。
use std::path::Path;

use rusqlite::params;

use super::{AppDb, MediaRoot};
use crate::{
    media::{paths::resolve_current_file, probe::thumbnail_rel_path},
    models::{IpcError, SubfolderCover, SubfolderCoverKind},
};

impl AppDb {
    pub(crate) fn populate_subfolder_covers(
        &self,
        root: &MediaRoot,
        covers: &mut [SubfolderCover],
        data_dir: &Path,
    ) -> Result<(), IpcError> {
        if covers.is_empty() {
            return Ok(());
        }
        let bounds: Vec<_> = covers.iter().map(|cover| {
            let rel = if cfg!(windows) { cover.rel_dir.to_lowercase() } else { cover.rel_dir.clone() };
            let key = format!("{}/{rel}", root.path_key.trim_end_matches('/'));
            (format!("{key}/"), format!("{key}0"))
        }).collect();
        let bounds = serde_json::json!(bounds).to_string();
        self.read(|conn| {
            // CROSS JOIN keeps the tiny set of disjoint child ranges outermost.
            // Ranking is by class then import time, with stable UUID tie-breaking.
            let mut stmt = conn.prepare_cached(
                "SELECT child.key, a.asset_id,
                    CASE WHEN m.thumb_status='ready' AND m.thumb_rel_path IS NOT NULL THEN
                        CASE m.media_type WHEN 'image' THEN 0 WHEN 'video' THEN 0
                            WHEN 'audio' THEN 1 ELSE 2 END ELSE 2 END AS priority,
                    m.thumb_rel_path
                 FROM json_each(?1) child
                 CROSS JOIN locations l INDEXED BY locations_tree
                 JOIN assets a ON a.asset_id=l.asset_id
                 LEFT JOIN media_meta m ON m.asset_id=l.asset_id
                 WHERE l.root_id=?2 AND l.missing=0
                   AND l.path_key>=json_extract(child.value,'$[0]')
                   AND l.path_key<json_extract(child.value,'$[1]')
                 ORDER BY child.key, priority, a.imported_at DESC, a.asset_id",
            )?;
            let mut rows = stmt.query(params![bounds, root.root_id])?;
            while let Some(row) = rows.next()? {
                let index: usize = row.get(0)?;
                let cover = &mut covers[index];
                cover.total_count += 1;
                let priority: u8 = row.get(2)?;
                if priority == 2 || cover.cover_asset_id.is_some() {
                    continue;
                }
                let id: String = row.get(1)?;
                let stored: String = row.get(3)?;
                let expected = thumbnail_rel_path(&id);
                if expected.is_empty() || stored != expected {
                    continue;
                }
                // Same cache/path check as card resolution; never read or decode the original.
                if resolve_current_file(data_dir, &Path::new("thumbs").join(&expected)).is_err() {
                    continue;
                }
                cover.cover_asset_id = Some(id);
                cover.cover_kind = Some(if priority == 0 {
                    SubfolderCoverKind::Thumbnail
                } else {
                    SubfolderCoverKind::Waveform
                });
                cover.thumb_rel_path = Some(expected);
            }
            Ok(())
        })?;
        Ok(())
    }
}
