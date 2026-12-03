// 职责：在进程内限额解码图片，编码最长边 320px 的 WebP。
// 输入：只读图片路径或受限的 FFmpeg PNG 输出、取消令牌和探测结果。
// 输出：原始图片尺寸，以及成功时的 WebP 字节。
use std::fs::File;
use std::io::{self, BufReader, Cursor, Seek, SeekFrom};

use image::codecs::webp::WebPEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

use crate::cancel::CancelToken;
use crate::media::THUMB_MAX_EDGE_PX;
use crate::models::ThumbStatus;

use super::ProbeResult;

const MAX_EDGE: u32 = 16_384;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_ALLOC: u64 = 128 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn thumbnail(
    mut file: &File,
    ext: &str,
    result: &mut ProbeResult,
    cancel: &CancelToken,
) -> io::Result<Option<Vec<u8>>> {
    let format = match ext {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        "bmp" => ImageFormat::Bmp,
        "gif" => ImageFormat::Gif,
        _ => return Ok(None),
    };
    result.thumb_status = ThumbStatus::Failed;

    let dimensions = crate::media::specs::dimensions(file, ext)?;
    let Some((width, height)) = dimensions else {
        return Ok(None);
    };
    result.width = Some(width);
    result.height = Some(height);
    if width == 0
        || height == 0
        || width.max(height) > MAX_EDGE
        || u64::from(width) * u64::from(height) > MAX_PIXELS
        || file.metadata()?.len() > MAX_FILE_BYTES
        || cancel.is_cancelled()
    {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(decode(file, format, (width, height), cancel))
}

fn decode(
    file: &File,
    format: ImageFormat,
    dimensions: (u32, u32),
    cancel: &CancelToken,
) -> Option<Vec<u8>> {
    let mut reader = ImageReader::with_format(BufReader::new(file), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    if decoder.dimensions() != dimensions
        || decoder.total_bytes() > MAX_ALLOC
        || cancel.is_cancelled()
    {
        return None;
    }
    encode(DynamicImage::from_decoder(decoder).ok()?, cancel)
}

pub(super) fn encode_video_frame(bytes: &[u8], cancel: &CancelToken) -> Option<Vec<u8>> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(THUMB_MAX_EDGE_PX);
    limits.max_image_height = Some(THUMB_MAX_EDGE_PX);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    if cancel.is_cancelled() {
        return None;
    }
    encode(reader.decode().ok()?, cancel)
}

fn encode(image: DynamicImage, cancel: &CancelToken) -> Option<Vec<u8>> {
    if cancel.is_cancelled() || image.width() == 0 || image.height() == 0 {
        return None;
    }
    let (width, height) = fitted_dimensions(image.width(), image.height());
    let image = if (width, height) == (image.width(), image.height()) {
        image
    } else {
        image.resize_exact(width, height, FilterType::Triangle)
    };
    if cancel.is_cancelled() {
        return None;
    }
    let rgba = image.into_rgba8();
    let mut bytes = Vec::new();
    WebPEncoder::new_lossless(&mut bytes)
        .encode(
            rgba.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(bytes)
}

fn fitted_dimensions(width: u32, height: u32) -> (u32, u32) {
    let long = u64::from(width.max(height));
    if long <= u64::from(THUMB_MAX_EDGE_PX) {
        return (width, height);
    }
    let scale = |dim| ((u64::from(dim) * u64::from(THUMB_MAX_EDGE_PX) + long / 2) / long).max(1);
    (scale(width) as u32, scale(height) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_upscales_or_produces_zero_dimensions() {
        assert_eq!(fitted_dimensions(48, 23), (48, 23));
        assert_eq!(fitted_dimensions(1200, 300), (320, 80));
        assert_eq!(fitted_dimensions(1, 16384), (1, 320));
        assert_eq!(fitted_dimensions(16384, 1), (320, 1));
    }
}
