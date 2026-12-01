// 职责：维护可保存的 Content-Type 映射并校验预览头及尺寸。
// 输入：服务器返回的 MIME 类型与有界响应体。
// 输出：固定后缀、本地素材类型及受限预览的判断。
use std::io::Cursor;

use crate::models::MediaType;

pub(super) struct Format {
    pub(super) extension: &'static str,
    pub(super) media_type: MediaType,
    pub(super) preview_mime: Option<&'static str>,
}

pub(super) fn format_for(mime: &str) -> Option<Format> {
    use MediaType::{Audio, Image, Video};
    let (extension, media_type, preview_mime) = match mime {
        "image/jpeg" => (".jpg", Image, Some("image/jpeg")),
        "image/png" => (".png", Image, Some("image/png")),
        "image/webp" => (".webp", Image, Some("image/webp")),
        "image/gif" => (".gif", Image, Some("image/gif")),
        "image/bmp" | "image/x-ms-bmp" => (".bmp", Image, Some("image/bmp")),
        "image/tiff" => (".tiff", Image, None),
        "image/avif" => (".avif", Image, None),
        "image/heic" => (".heic", Image, None),
        "image/heif" => (".heif", Image, None),
        "image/vnd.adobe.photoshop" => (".psd", Image, None),
        "image/x-exr" => (".exr", Image, None),
        "video/mp4" => (".mp4", Video, None),
        "video/quicktime" => (".mov", Video, None),
        "video/x-matroska" => (".mkv", Video, None),
        "video/webm" => (".webm", Video, None),
        "video/x-msvideo" => (".avi", Video, None),
        "video/x-m4v" => (".m4v", Video, None),
        "video/mp2t" => (".ts", Video, None),
        "video/mpeg" => (".mpeg", Video, None),
        "video/x-ms-wmv" => (".wmv", Video, None),
        "video/x-flv" => (".flv", Video, None),
        "video/3gpp" => (".3gp", Video, None),
        "application/mxf" => (".mxf", Video, None),
        "audio/mpeg" | "audio/mp3" => (".mp3", Audio, None),
        "audio/mp4" | "audio/x-m4a" => (".m4a", Audio, None),
        "audio/wav" | "audio/wave" | "audio/x-wav" | "audio/vnd.wave" => (".wav", Audio, None),
        "audio/flac" | "audio/x-flac" => (".flac", Audio, None),
        "audio/aac" | "audio/aacp" => (".aac", Audio, None),
        "audio/ogg" => (".ogg", Audio, None),
        "audio/opus" => (".opus", Audio, None),
        "audio/aiff" | "audio/x-aiff" => (".aiff", Audio, None),
        "audio/x-ms-wma" => (".wma", Audio, None),
        _ => return None,
    };
    Some(Format {
        extension,
        media_type,
        preview_mime,
    })
}

pub(super) fn valid_preview(data: &[u8], extension: &str) -> bool {
    let expected = match extension {
        ".jpg" => image::ImageFormat::Jpeg,
        ".png" => image::ImageFormat::Png,
        ".webp" => image::ImageFormat::WebP,
        ".gif" => image::ImageFormat::Gif,
        ".bmp" => image::ImageFormat::Bmp,
        _ => return false,
    };
    if image::guess_format(data).ok() != Some(expected) {
        return false;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(data), expected);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    reader
        .into_dimensions()
        .is_ok_and(|(w, h)| w > 0 && h > 0 && w <= 2048 && h <= 2048)
}
