// 职责：在现有版权写事务中绑定证书或补齐空白 Pixabay 字段。
// 输入：精确来源键、可选入库素材 UUID、已清洗字段与设备编号。
// 输出：已更新版权；歧义或来源变更时不写入。
use super::{commit_local, find_records, read_record, validate_lookup, AppDb};
use crate::{
    identity::validate_uuid,
    models::{validate_certificate, AssetRights, IpcError},
};
use rusqlite::TransactionBehavior;

impl AppDb {
    pub fn bind_asset_rights_certificate(
        &self,
        platform: &str,
        source_asset_id: &str,
        text: String,
        device_id: &str,
    ) -> Result<AssetRights, IpcError> {
        self.bind_asset_rights_certificate_details(
            platform,
            source_asset_id,
            text,
            String::new(),
            String::new(),
            device_id,
        )
    }

    pub(crate) fn bind_asset_rights_certificate_details(
        &self,
        platform: &str,
        source_asset_id: &str,
        text: String,
        author: String,
        source_url: String,
        device_id: &str,
    ) -> Result<AssetRights, IpcError> {
        validate_lookup(platform, source_asset_id)?;
        validate_certificate(&text)?;
        validate_uuid(device_id)?;
        let (platform, source_asset_id, device_id) = (
            platform.to_owned(),
            source_asset_id.to_owned(),
            device_id.to_owned(),
        );
        self.writer().execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let found = find_records(&tx, &platform, &source_asset_id, 2)?;
            let prior = match found.as_slice() {
                [only] => only,
                [] => {
                    return Ok(Err(IpcError::new(
                        "rights_source_not_found",
                        "No asset matches the source key.",
                    )))
                }
                _ => {
                    return Ok(Err(IpcError::new(
                        "rights_source_ambiguous",
                        "More than one asset matches the source key.",
                    )))
                }
            };
            let mut draft = prior.clone();
            fill_missing(&mut draft, &author, &source_url);
            draft.device_id.clone_from(&device_id);
            commit_local(tx, draft, Some(prior), Some(&text))
        })?
    }

    pub(crate) fn fill_pixabay_rights(
        &self,
        asset_id: String,
        source_id: String,
        author: String,
        source_url: String,
        device_id: String,
    ) -> Result<bool, IpcError> {
        self.writer().execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let Some(prior) = read_record(&tx, &asset_id)? else {
                return Ok(Ok(false));
            };
            if prior.source_platform != "pixabay" || prior.source_asset_id != source_id {
                return Ok(Ok(false));
            }
            let mut draft = prior.clone();
            fill_missing(&mut draft, &author, &source_url);
            if draft == prior {
                return Ok(Ok(false));
            }
            draft.device_id.clone_from(&device_id);
            Ok(commit_local(tx, draft, Some(&prior), None)?.map(|_| true))
        })?
    }
}

fn fill_missing(draft: &mut AssetRights, author: &str, source_url: &str) {
    if draft.author_name.is_empty() {
        draft.author_name = author.to_owned();
    }
    if draft.source_url.is_empty() {
        draft.source_url = source_url.to_owned();
    }
}
