-- 职责：追加本地 AI 洞察和独立 FTS5 索引，不修改手写备注或标签。
-- 输入：已启用 JSON、FTS5、外键的 SQLite 写连接与 v2 素材表。
-- 输出：可幂等重放的 v3 表与三个索引同步触发器。

CREATE TABLE IF NOT EXISTS asset_ai (
  asset_id TEXT PRIMARY KEY NOT NULL REFERENCES assets(asset_id) ON DELETE CASCADE,
  status TEXT NOT NULL CHECK(status IN ('ready','failed','unsupported')),
  asset_category TEXT NOT NULL CHECK(length(asset_category) <= 64 AND
    asset_category IN ('','BGM配乐','音效SFX','人声旁白','空镜视频','转场特效',
      '平面图片','纹理背景','设计工程','参考素材','其他')),
  summary TEXT NOT NULL CHECK(length(summary) <= 500),
  moods_json TEXT NOT NULL CHECK(json_type(moods_json) = 'array' AND json_array_length(moods_json) <= 5),
  keywords_json TEXT NOT NULL CHECK(json_type(keywords_json) = 'array' AND json_array_length(keywords_json) <= 12),
  media_traits TEXT NOT NULL CHECK(length(media_traits) <= 256),
  provider_kind TEXT NOT NULL CHECK(provider_kind IN ('gemini','openai','local')),
  model_id TEXT NOT NULL CHECK(length(model_id) BETWEEN 1 AND 128),
  source_fingerprint TEXT NOT NULL,
  error_code TEXT,
  analyzed_at INTEGER NOT NULL CHECK(analyzed_at >= 0),
  updated_at INTEGER NOT NULL CHECK(updated_at >= analyzed_at),
  CHECK((status = 'ready' AND error_code IS NULL AND asset_category <> '' AND
    summary <> '' AND json_array_length(moods_json) >= 1) OR
    (status <> 'ready' AND error_code IS NOT NULL))
) STRICT;

-- Index each mood/keyword as a separate token, including two-character Chinese terms.
CREATE VIRTUAL TABLE IF NOT EXISTS asset_ai_fts USING fts5(
  asset_id UNINDEXED, asset_category, summary, moods_text, keywords_text, media_traits,
  tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS asset_ai_insert AFTER INSERT ON asset_ai WHEN new.status='ready' BEGIN
  INSERT INTO asset_ai_fts(rowid,asset_id,asset_category,summary,moods_text,keywords_text,media_traits)
    SELECT new.rowid,new.asset_id,new.asset_category,new.summary,
      (SELECT group_concat(value,' ') FROM json_each(new.moods_json)),
      (SELECT group_concat(value,' ') FROM json_each(new.keywords_json)),new.media_traits;
END;

CREATE TRIGGER IF NOT EXISTS asset_ai_update AFTER UPDATE ON asset_ai BEGIN
  DELETE FROM asset_ai_fts WHERE rowid=old.rowid;
  INSERT INTO asset_ai_fts(rowid,asset_id,asset_category,summary,moods_text,keywords_text,media_traits)
    SELECT new.rowid,new.asset_id,new.asset_category,new.summary,
      (SELECT group_concat(value,' ') FROM json_each(new.moods_json)),
      (SELECT group_concat(value,' ') FROM json_each(new.keywords_json)),new.media_traits
    WHERE new.status='ready';
END;

CREATE TRIGGER IF NOT EXISTS asset_ai_delete AFTER DELETE ON asset_ai BEGIN
  DELETE FROM asset_ai_fts WHERE rowid=old.rowid;
END;
