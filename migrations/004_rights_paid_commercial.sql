-- 职责：仅扩展版权状态约束，原样保留既有记录与源查询索引。
-- 输入：已有 asset_rights 及其资产外键，运行器事务内独占写入。
-- 输出：兼容历史值及新状态的 STRICT 表；重复执行不改变数据。

CREATE TABLE IF NOT EXISTS asset_rights_v4 (
  asset_id TEXT PRIMARY KEY REFERENCES assets(asset_id) ON DELETE CASCADE,
  license_status TEXT NOT NULL DEFAULT 'unknown'
    CHECK(license_status IN ('unverified','royalty_free','attribution_required','reference_only','unknown','non_commercial','paid_commercial')),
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

INSERT INTO asset_rights_v4 (
  asset_id, license_status, source_platform, author_name, source_url, source_asset_id,
  license_label, downloaded_at, certificate_text, certificate_saved_at, updated_at, device_id
)
SELECT asset_id, license_status, source_platform, author_name, source_url, source_asset_id,
  license_label, downloaded_at, certificate_text, certificate_saved_at, updated_at, device_id
FROM asset_rights;
DROP TABLE asset_rights;
ALTER TABLE asset_rights_v4 RENAME TO asset_rights;
CREATE INDEX IF NOT EXISTS asset_rights_source_lookup ON asset_rights(source_platform, source_asset_id);
