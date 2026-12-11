-- 职责：新增独立的音视频版权标识列，不改变授权与证书记录。
-- 输入：已迁移到版本 006 的本地资产表。
-- 输出：默认 NULL、仅接受七档固定预设的版权标识列。

ALTER TABLE assets ADD COLUMN copyright_status TEXT CHECK(copyright_status IN (
  'copyright_free', 'licensed_with_cert', 'licensed_missing_cert',
  'attribution_required', 'non_commercial', 'copyrighted', 'unknown_pending'
));

-- 旧客户端可能曾将便携标识作为未知扩展保存；只回填合规值。
WITH markers AS (
  SELECT asset_id, json_extract(extra_json, '$."x-clipex-copyright-status"') AS marker
  FROM assets WHERE json_type(extra_json, '$."x-clipex-copyright-status"') = 'object'
), valid AS (
  SELECT asset_id, json_extract(marker, '$.status') AS status,
         json_extract(marker, '$.device_id') AS device
  FROM markers
  WHERE json_type(marker, '$.updated_at') = 'integer'
    AND json_extract(marker, '$.updated_at') BETWEEN 0 AND unixepoch('now') * 1000 + 300999
    AND json_type(marker, '$.status') = 'text'
    AND json_type(marker, '$.device_id') = 'text'
)
UPDATE assets SET copyright_status = valid.status FROM valid
WHERE assets.asset_id = valid.asset_id
  AND valid.status IN ('copyright_free', 'licensed_with_cert', 'licensed_missing_cert',
    'attribution_required', 'non_commercial', 'copyrighted', 'unknown_pending')
  AND length(device) = 36 AND length(replace(device, '-', '')) = 32
  AND substr(device, 9, 1) = '-' AND substr(device, 14, 2) = '-4'
  AND substr(device, 19, 2) IN ('-8','-9','-a','-b') AND substr(device, 24, 1) = '-'
  AND replace(device, '-', '') NOT GLOB '*[^0-9a-f]*';
