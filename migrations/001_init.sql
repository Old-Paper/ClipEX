-- 职责：建立 ClipEX v1 本地索引与备注检索结构。
-- 输入：独占启动窗口中的空库，SQLite 3.38+，启用 JSON、FTS5/trigram。
-- 输出：v1 表、索引与触发器。连接配置、事务与版本由迁移运行器管理。

CREATE TABLE roots (
  root_id TEXT PRIMARY KEY,
  path_key TEXT NOT NULL UNIQUE,
  display_path TEXT NOT NULL
) STRICT;
CREATE TABLE assets (
  asset_id TEXT PRIMARY KEY,
  size_bytes INTEGER NOT NULL CHECK(size_bytes >= 0),
  fingerprint TEXT NOT NULL,
  rating INTEGER NOT NULL DEFAULT 0 CHECK(rating BETWEEN 0 AND 5),
  updated_at INTEGER NOT NULL CHECK(updated_at >= 0),
  device_id TEXT NOT NULL,
  extra_json TEXT NOT NULL DEFAULT '{}' CHECK(json_type(extra_json) = 'object')
) STRICT;
CREATE INDEX assets_fp ON assets(size_bytes, fingerprint);
CREATE INDEX assets_rating ON assets(rating, asset_id);
CREATE TABLE locations (
  asset_id TEXT PRIMARY KEY REFERENCES assets ON DELETE CASCADE,
  root_id TEXT NOT NULL REFERENCES roots ON DELETE RESTRICT,
  rel_path TEXT NOT NULL,
  file_name TEXT NOT NULL,
  file_mtime INTEGER NOT NULL CHECK(file_mtime >= 0),
  path_key TEXT NOT NULL,
  missing INTEGER NOT NULL DEFAULT 0 CHECK(missing IN (0,1))
) STRICT;
CREATE UNIQUE INDEX live_path ON locations(root_id, path_key) WHERE missing = 0;
CREATE INDEX locations_tree ON locations(root_id, missing, path_key);
CREATE INDEX locations_name ON locations(file_name COLLATE NOCASE, asset_id);

CREATE TABLE media_meta (
  asset_id TEXT PRIMARY KEY REFERENCES assets ON DELETE CASCADE,
  media_type TEXT NOT NULL CHECK(media_type IN ('image','video','audio','other')),
  ext TEXT NOT NULL,
  width INTEGER CHECK(width > 0),
  height INTEGER CHECK(height > 0),
  duration_ms INTEGER CHECK(duration_ms >= 0),
  video_codec TEXT,
  thumb_status TEXT NOT NULL DEFAULT 'pending' CHECK(thumb_status IN ('pending','ready','failed','unsupported')),
  thumb_rel_path TEXT,
  indexed_at INTEGER NOT NULL CHECK(indexed_at >= 0)
) STRICT;
CREATE INDEX media_type_filter ON media_meta(media_type, asset_id);

CREATE TABLE notes (
  note_row INTEGER PRIMARY KEY,
  asset_id TEXT NOT NULL UNIQUE REFERENCES assets ON DELETE CASCADE,
  body TEXT NOT NULL DEFAULT '',
  updated_at INTEGER NOT NULL CHECK(updated_at >= 0),
  device_id TEXT NOT NULL,
  extra_json TEXT NOT NULL DEFAULT '{}' CHECK(json_type(extra_json) = 'object')
) STRICT;
CREATE VIRTUAL TABLE note_fts USING fts5(
  body, content='notes', content_rowid='note_row', tokenize='trigram'
);
CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
  INSERT INTO note_fts(rowid, body) VALUES (new.note_row, new.body);
END;
CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
  INSERT INTO note_fts(note_fts, rowid, body) VALUES ('delete', old.note_row, old.body);
END;
CREATE TRIGGER notes_au AFTER UPDATE OF body, note_row ON notes BEGIN
  INSERT INTO note_fts(note_fts, rowid, body) VALUES ('delete', old.note_row, old.body);
  INSERT INTO note_fts(rowid, body) VALUES (new.note_row, new.body);
END;

CREATE TABLE label_sets (
  asset_id TEXT PRIMARY KEY REFERENCES assets ON DELETE CASCADE,
  updated_at INTEGER NOT NULL CHECK(updated_at >= 0),
  device_id TEXT NOT NULL,
  extra_json TEXT NOT NULL DEFAULT '{}' CHECK(json_type(extra_json) = 'object')
) STRICT;
CREATE TABLE asset_tags (
  asset_id TEXT NOT NULL REFERENCES label_sets ON DELETE CASCADE,
  tag TEXT NOT NULL CHECK(length(trim(tag)) > 0),
  PRIMARY KEY(asset_id, tag)
) STRICT;
CREATE INDEX tags_filter ON asset_tags(tag, asset_id);
CREATE TABLE asset_colors (
  asset_id TEXT NOT NULL REFERENCES label_sets ON DELETE CASCADE,
  slot INTEGER NOT NULL CHECK(slot BETWEEN 0 AND 4),
  l REAL NOT NULL CHECK(l BETWEEN 0 AND 100),
  a REAL NOT NULL CHECK(a BETWEEN -128 AND 127),
  b REAL NOT NULL CHECK(b BETWEEN -128 AND 127),
  PRIMARY KEY(asset_id, slot)
) STRICT;
CREATE INDEX colors_l ON asset_colors(l, asset_id);
