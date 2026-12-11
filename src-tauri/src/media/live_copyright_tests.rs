// 职责：验证实时文件变更和快扫回补保留音视频版权标识。
// 输入：临时库、已标注的音频与视频及原路径的新版本。
// 输出：变更后的在线 UUID、实际更新的字节数和原有版权标识。
use super::{fs, Change, Library, Path};
use crate::models::{CopyrightStatus, SetAssetCopyrightStatusesRequest};

#[test]
fn same_path_replacements_keep_the_badge_for_live_events_and_root_reconcile() {
    let lib = Library::new();
    let db = &lib.state.db;
    let badge = CopyrightStatus::LicensedWithCert;
    for (rel, notified) in [("direct.wav", true), ("catchup.mp4", false)] {
        let path = lib.root.join(rel);
        fs::write(&path, b"original bytes").unwrap();
        let Change::Metadata(created) = lib.notify(rel, None) else {
            panic!("expected a new asset for {rel}");
        };
        let id = created.asset_id;
        let before = lib.row(&id).stamp;
        db.set_asset_copyright_statuses(
            SetAssetCopyrightStatusesRequest {
                asset_ids: vec![id.clone()],
                copyright_status: Some(badge),
            },
            &lib.state.device_id,
        )
        .unwrap();

        let replacement = b"new file version with a different size";
        fs::write(&path, replacement).unwrap();
        if notified {
            assert!(matches!(lib.notify(rel, None), Change::Root(root) if root == lib.id));
        } else {
            lib.reconcile();
        }
        assert_eq!(lib.online_id(rel).as_deref(), Some(id.as_str()));
        let size = lib.row(&id).stamp.size;
        assert_ne!(size, before.size);
        assert_eq!(size, replacement.len() as i64);
        assert_eq!(
            db.get_asset_detail(&id).unwrap().card.copyright_status,
            Some(badge)
        );
    }
}

pub(super) fn png(path: &Path, width: u32, height: u32, seed: u8) {
    image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([x.wrapping_mul(y) as u8, x as u8 ^ seed, y as u8])
    })
    .save_with_format(path, image::ImageFormat::Png)
    .unwrap();
}
