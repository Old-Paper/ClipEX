-- 职责：记录首次取得本机素材位置的时间和文件系统创建时间。
-- 输入：已存在的素材与位置；旧索引没有可信的历史导入/文件创建时间。
-- 输出：可空时间列；首次写入本地位置时记录 UTC 毫秒且不被重扫刷新。
ALTER TABLE assets ADD COLUMN imported_at INTEGER CHECK(imported_at >= 0);
ALTER TABLE locations ADD COLUMN file_created INTEGER;

CREATE TRIGGER locations_first_import AFTER INSERT ON locations BEGIN
  UPDATE assets SET imported_at = CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE asset_id = new.asset_id AND imported_at IS NULL;
END;
