-- 职责：为既有素材添加独立的版权来源与纯文本凭证记录。
-- 输入：已运行 001 的素材表与启用外键的 SQLite 写连接。
-- 输出：可级联删除的版权表及平台与来源编号的非唯一查询索引。

CREATE TABLE IF NOT EXISTS asset_rights (
  asset_id TEXT PRIMARY KEY REFERENCES assets(asset_id) ON DELETE CASCADE,
  license_status TEXT NOT NULL DEFAULT 'unverified'
    CHECK(license_status IN ('unverified','royalty_free','attribution_required','reference_only')),
  source_platform TEXT NOT NULL DEFAULT '' CHECK(length(source_platform) <= 128 AND instr(source_platform, char(0)) = 0),
  author_name TEXT NOT NULL DEFAULT '' CHECK(length(author_name) <= 256 AND instr(author_name, char(0)) = 0),
  source_url TEXT NOT NULL DEFAULT '' CHECK(length(source_url) <= 2048 AND instr(source_url, char(0)) = 0),
  source_asset_id TEXT NOT NULL DEFAULT '' CHECK(length(source_asset_id) <= 128 AND instr(source_asset_id, char(0)) = 0),
  license_label TEXT NOT NULL DEFAULT '' CHECK(length(license_label) <= 256 AND instr(license_label, char(0)) = 0),
  downloaded_at INTEGER CHECK(downloaded_at BETWEEN 0 AND 9007199254740991),
  certificate_text TEXT NOT NULL DEFAULT '' CHECK(length(CAST(certificate_text AS BLOB)) <= 262144),
  certificate_saved_at INTEGER CHECK(certificate_saved_at BETWEEN 1 AND 9007199254740991),
  updated_at INTEGER NOT NULL CHECK(updated_at BETWEEN 1 AND 9007199254740991),
  device_id TEXT NOT NULL,
  CHECK((length(CAST(certificate_text AS BLOB)) = 0 AND certificate_saved_at IS NULL)
    OR (length(CAST(certificate_text AS BLOB)) > 0 AND certificate_saved_at IS NOT NULL
        AND certificate_saved_at <= updated_at))
) STRICT;

CREATE INDEX IF NOT EXISTS asset_rights_source_lookup ON asset_rights(source_platform, source_asset_id);
