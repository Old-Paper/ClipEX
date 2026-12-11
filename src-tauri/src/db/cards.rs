// 职责：解码素材卡片字段并核验当前可访问的素材及缩略图路径。
// 输入：卡片投影、素材 UUID、应用数据目录与本机索引。
// 输出：共享卡片投影和经过文件系统检查的绝对路径。
use std::path::Path;

use rusqlite::{OptionalExtension, Row};

use super::{cards_options::RIGHTS_JOIN, copyright_evidence::EFFECTIVE, AppDb};
use crate::identity::validate_uuid;
use crate::media::paths::{current_root, reject_private_overlap, resolve_current_file};
use crate::media::probe::valid_thumbnail_rel_path;
use crate::models::{AssetCardView, AssetPathInfo, IpcError, MediaType, ThumbStatus};

pub(super) fn card_fields() -> String {
    format!("a.asset_id, a.rating, l.file_name, m.media_type, m.ext,
    m.width, m.height, m.duration_ms, m.thumb_status,
    CASE WHEN m.thumb_status = 'ready' THEN m.thumb_rel_path END,
    EXISTS (SELECT 1 FROM notes n WHERE n.asset_id = a.asset_id AND clipex_nonblank(n.body)), a.size_bytes AS card_size_bytes,
    {EFFECTIVE} AS card_copyright_status,
     CASE WHEN m.media_type IN ('audio','video') THEN a.copyright_status END AS copyright_status_manual,
     r.source_platform AS card_copyright_source")
}
pub(super) const ONLINE_FROM: &str = "FROM assets a
    JOIN locations l ON l.asset_id = a.asset_id AND l.missing = 0
    LEFT JOIN media_meta m ON m.asset_id = a.asset_id";

impl AppDb {
    /// Only indexed metadata; fetching a grid thumbnail never opens the source file.
    pub(crate) fn still_card(&self, asset_id: &str) -> Option<(String, Option<String>)> {
        self.read(|conn| {
            let sql = format!("SELECT m.ext, CASE WHEN m.thumb_status='ready' THEN m.thumb_rel_path END
                {ONLINE_FROM} WHERE a.asset_id=?1 AND m.ext IN ('psd','exr') AND m.media_type='image'");
            Ok(conn.prepare_cached(&sql)?.query_row([asset_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            }).optional()?)
        }).ok().flatten()
    }

    /// Only a locally validated, previewable path is sent during the hover charge.
    pub fn get_preview_path(
        &self,
        asset_id: &str,
        data_dir: &Path,
    ) -> Result<Option<String>, IpcError> {
        validate_uuid(asset_id)?;
        let location = self.read(|conn| {
            let sql = format!(
                "SELECT root.display_path, root.path_key, l.rel_path, m.media_type, m.ext, m.video_codec
                 {ONLINE_FROM} JOIN roots root ON root.root_id = l.root_id WHERE a.asset_id = ?1"
            );
            Ok(conn
                .prepare_cached(&sql)?
                .query_row([asset_id], |row| {
                    let kind: Option<String> = row.get(3)?;
                    let ext: Option<String> = row.get(4)?;
                    let codec: Option<String> = row.get(5)?;
                    if preview_path_supported(kind.as_deref(), ext.as_deref(), codec.as_deref()) {
                        Ok(Some((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        )))
                    } else {
                        Ok(None)
                    }
                })
                .optional()?
                .flatten())
        })?;
        location
            .map(|(display, key, relative)| resolve_original(&display, &key, &relative, data_dir))
            .transpose()
    }

    pub fn resolve_asset_path(
        &self,
        asset_id: &str,
        data_dir: &Path,
    ) -> Result<AssetPathInfo, IpcError> {
        validate_uuid(asset_id)?;
        let indexed = self.read(|conn| {
            let fields = card_fields();
            let sql = format!(
                "SELECT {fields}, root.display_path, root.path_key, l.rel_path, m.video_codec
                 {ONLINE_FROM} {RIGHTS_JOIN} JOIN roots root ON root.root_id = l.root_id WHERE a.asset_id = ?1"
            );
            Ok(conn
                .prepare_cached(&sql)?
                .query_row([asset_id], |row| {
                    Ok(IndexedPath {
                        card: read_card(row)?,
                        display_path: row.get("display_path")?,
                        root_key: row.get("path_key")?,
                        relative: row.get("rel_path")?,
                        video_codec: row.get("video_codec")?,
                    })
                })
                .optional()?)
        })?;
        let indexed = indexed.ok_or_else(|| {
            IpcError::new(
                "asset_not_found",
                "The asset has no indexed online location.",
            )
        })?;
        let abs_path = resolve_original(
            &indexed.display_path,
            &indexed.root_key,
            &indexed.relative,
            data_dir,
        )?;
        let thumb_abs_path = indexed.card.thumb_rel_path.as_deref().and_then(|stored| {
            if !valid_thumbnail_rel_path(asset_id, stored) {
                return None;
            }
            // Traverse `thumbs` from the private directory so the cache root itself
            // cannot redirect the lookup through a junction or symbolic link.
            let relative = Path::new("thumbs").join(stored);
            let path = resolve_current_file(data_dir, &relative).ok()?;
            path.to_str().map(str::to_owned)
        });
        Ok(AssetPathInfo {
            abs_path,
            thumb_abs_path,
            video_codec: indexed.video_codec,
            size_bytes: row_size(&indexed.card),
            card: indexed.card,
        })
    }
}

fn resolve_original(
    display: &str,
    key: &str,
    relative: &str,
    data_dir: &Path,
) -> Result<String, IpcError> {
    let root = current_root(display, key)?;
    reject_private_overlap(&root, data_dir)?;
    let original = resolve_current_file(&root, Path::new(relative))?;
    original
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| IpcError::new("invalid_path", "The original path is not valid Unicode."))
}

fn preview_path_supported(kind: Option<&str>, ext: Option<&str>, codec: Option<&str>) -> bool {
    match kind {
        Some("image" | "audio") => true,
        Some("video") => {
            // Match the WebView fallback in src/lib/media.ts; misses still resolve the full DTO at 500ms.
            let codec = codec.unwrap_or("").to_ascii_lowercase();
            !ext.unwrap_or("").eq_ignore_ascii_case("mkv")
                && codec != "h265"
                && !codec.contains("h.265")
                && !codec.contains("hevc")
        }
        _ => false,
    }
}

struct IndexedPath {
    card: AssetCardView,
    display_path: String,
    root_key: String,
    relative: String,
    video_codec: Option<String>,
}

pub(super) fn read_card(row: &Row<'_>) -> rusqlite::Result<AssetCardView> {
    let copyright_status: Option<crate::models::CopyrightStatus> =
        row.get("card_copyright_status")?;
    let copyright_status_manual = row.get("copyright_status_manual")?;
    let copyright_source =
        if copyright_status.is_some() && Option::is_none(&copyright_status_manual) {
            row.get::<_, Option<String>>("card_copyright_source")?
                .filter(|source| !source.trim().is_empty())
        } else {
            None
        };
    Ok(AssetCardView {
        asset_id: row.get(0)?,
        rating: row.get(1)?,
        file_name: row.get(2)?,
        media_type: read_enum(row, 3, |value| match value {
            "image" => Some(MediaType::Image),
            "video" => Some(MediaType::Video),
            "audio" => Some(MediaType::Audio),
            "other" => Some(MediaType::Other),
            _ => None,
        })?,
        ext: row.get(4)?,
        width: row.get(5)?,
        height: row.get(6)?,
        duration_ms: row.get(7)?,
        thumb_status: read_enum(row, 8, |value| match value {
            "pending" => Some(ThumbStatus::Pending),
            "ready" => Some(ThumbStatus::Ready),
            "failed" => Some(ThumbStatus::Failed),
            "unsupported" => Some(ThumbStatus::Unsupported),
            _ => None,
        })?,
        thumb_rel_path: row.get(9)?,
        has_note: row.get(10)?,
        copyright_status,
        copyright_status_manual,
        copyright_source,
        size_bytes: row
            .get::<_, Option<i64>>("card_size_bytes")?
            .map(|size| size.to_string()),
    })
}

pub(super) fn row_size(card: &AssetCardView) -> String {
    // Existing detail/path IPC exposes a non-null decimal string. SQL assets require size_bytes.
    card.size_bytes.clone().unwrap_or_default()
}

fn read_enum<T>(
    row: &Row<'_>,
    column: usize,
    parse: impl FnOnce(&str) -> Option<T>,
) -> rusqlite::Result<Option<T>> {
    match row.get_ref(column)? {
        rusqlite::types::ValueRef::Null => Ok(None),
        value => {
            let text = value.as_str().map_err(|_| {
                rusqlite::Error::InvalidColumnType(column, String::new(), value.data_type())
            })?;
            parse(text).map(Some).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    column,
                    rusqlite::types::Type::Text,
                    format!("Unexpected enum value: {text}").into(),
                )
            })
        }
    }
}

pub(crate) fn media_type_key(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Image => "image",
        MediaType::Video => "video",
        MediaType::Audio => "audio",
        MediaType::Other => "other",
    }
}
