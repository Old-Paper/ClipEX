// 职责：定义 MCP 搜索的在线根约束与候选行投影。
// 输入：根、目录、标签、FTS 与版权事实开关。
// 输出：可供权限范围内排序与合规筛选的候选行。
pub(super) const QUERY: &str = "
    WITH hits AS MATERIALIZED (SELECT rowid FROM asset_ai_fts WHERE asset_ai_fts MATCH :fts)
    SELECT a.asset_id, l.file_name, l.rel_path, x.asset_category, x.moods_json,
           x.keywords_json, x.summary, x.media_traits, n.body, hits.rowid IS NOT NULL,
           CASE WHEN :has_terms THEN (SELECT json_group_array(t.tag) FROM asset_tags t
                WHERE t.asset_id=a.asset_id) END,
           r.license_status, r.source_platform, r.license_label,
           CASE WHEN :rights_filtered THEN
               COALESCE(length(CAST(trim(r.certificate_text,:cert_ws) AS BLOB))>0,0) END
    FROM locations l JOIN assets a USING(asset_id)
    JOIN json_each(:roots) roots ON l.root_id=roots.value
    LEFT JOIN media_meta m USING(asset_id)
    LEFT JOIN asset_rights r USING(asset_id)
    LEFT JOIN asset_ai x ON x.asset_id=a.asset_id AND x.status='ready'
    LEFT JOIN notes n ON n.asset_id=a.asset_id
    LEFT JOIN hits ON hits.rowid=x.rowid
    WHERE l.missing=:missing
      AND (:kind IS NULL OR COALESCE(m.media_type,'other')=:kind)
      AND (:folder_lo IS NULL OR (l.path_key>=:folder_lo AND l.path_key<:folder_hi
        AND instr(substr(l.path_key,length(:folder_lo)+1),'/')=0))
      AND (:tag IS NULL OR EXISTS(SELECT 1 FROM asset_tags t WHERE t.asset_id=a.asset_id
        AND (t.tag=:tag OR (t.tag>=:tag_lo AND t.tag<:tag_hi))))
      AND (NOT :untagged OR NOT EXISTS(SELECT 1 FROM asset_tags t WHERE t.asset_id=a.asset_id))
      AND (NOT :missing_certificate OR r.certificate_saved_at IS NULL)
      -- Literal substring matching: % and _ have no wildcard semantics.
      AND (:note_contains IS NULL OR clipex_contains_ci(COALESCE(n.body,''), :note_contains))
      AND (:filename_contains IS NULL OR clipex_contains_ci(l.file_name, :filename_contains))
      AND (:has_note IS NULL OR clipex_nonblank(COALESCE(n.body,''))=:has_note)
      AND (:has_ai IS NULL OR (x.asset_id IS NOT NULL)=:has_ai)
      AND (:has_certificate IS NULL OR
        COALESCE(length(CAST(trim(r.certificate_text,:cert_ws) AS BLOB))>0,0)=:has_certificate)
      AND (:category IS NULL OR x.asset_category=:category)
      AND (:mood IS NULL OR EXISTS(SELECT 1 FROM json_each(x.moods_json) j WHERE j.value=:mood))
    ORDER BY a.asset_id";
