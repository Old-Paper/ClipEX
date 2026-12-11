// 职责：原子设置或清除在线音视频资产的版权标识。
// 输入：去重的素材 UUID、可空固定状态与本机身份。
// 输出：更新本地查询列与便携标识时钟；不修改原有授权记录。
use rusqlite::{params, TransactionBehavior};

use super::{edit_history, notes::unix_ms, sync_meta::COPYRIGHT_STATUS_PATH, AppDb};
use crate::models::{IpcError, SetAssetCopyrightStatusesRequest};

impl AppDb {
    pub fn set_asset_copyright_statuses(
        &self,
        request: SetAssetCopyrightStatusesRequest,
        device: &str,
    ) -> Result<(), IpcError> {
        edit_history::validate(request.asset_ids.iter(), device)?;
        let device = device.to_owned();
        let status = request.copyright_status;
        self.writer()
            .execute(move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let now = unix_ms();
                {
                    let mut update = tx.prepare_cached(
                        "UPDATE assets SET copyright_status=?2,
                           extra_json=json_set(extra_json, ?3, json_set(
                             CASE WHEN json_type(extra_json, ?3)='object'
                               AND length(CAST(json_extract(extra_json, ?3) AS BLOB)) <= 3900
                               THEN json_extract(extra_json, ?3) ELSE '{}' END,
                             '$.status', ?2, '$.updated_at',
                             CASE WHEN json_type(extra_json, ?3||'.updated_at')='integer'
                               AND json_extract(extra_json, ?3||'.updated_at') BETWEEN ?4 AND ?4+299999
                               THEN json_extract(extra_json, ?3||'.updated_at')+1 ELSE ?4 END,
                             '$.device_id', ?5))
                         WHERE asset_id=?1 AND EXISTS (
                           SELECT 1 FROM locations l JOIN media_meta m USING(asset_id)
                           WHERE l.asset_id=?1 AND l.missing=0 AND m.media_type IN ('audio','video'))",
                    )?;
                    for id in &request.asset_ids {
                        if update.execute(params![id, status, COPYRIGHT_STATUS_PATH, now, device])? != 1 {
                            return Ok(false);
                        }
                    }
                }
                tx.commit()?;
                Ok(true)
            })?
            .then_some(())
            .ok_or_else(|| IpcError::new("invalid_copyright_asset", "仅可标注在线音频或视频素材。"))
    }
}
