// 职责：优先使用合规 WebP 缩略图，缺失时只解码和重编码有界的本地栅格图像。
// 输入：以索引确认的缩略图引用及已验证的原件路径。
// 输出：缩略 WebP 或最长边 512px 的 JPEG，不包含原始元数据。
use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read};
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageFormat, ImageReader, Limits};

use crate::media::{paths::is_reparse_point, probe, proxy_cache::ProxyCache};

use super::{failed, unsupported, Part, Source, MAX_BYTES};
use crate::ai::transport::Failure;

const THUMB_EDGE: u32 = 360;
const ORIGINAL_EDGE: u32 = 512;
const MAX_ORIGINAL_BYTES: usize = 16 * 1024 * 1024;
const MAX_INPUT_EDGE: u32 = 8192;
const MAX_PIXELS: u64 = 16_777_216;

pub(super) fn prepare(source: &Source<'_>) -> Result<Part, Failure> {
    if let Some(cache) = source
        .thumb_rel_path
        .and_then(|key| open_thumb(source.app_data, key))
    {
        if let Ok(part) = from_thumb(cache) {
            return Ok(part);
        }
    }
    let file = open_plain(source.path).ok_or_else(failed)?;
    let bytes = read_bounded(file, MAX_ORIGINAL_BYTES)?;
    let format = image::guess_format(&bytes).map_err(|_| unsupported())?;
    if !matches!(
        format,
        ImageFormat::Jpeg
            | ImageFormat::Png
            | ImageFormat::WebP
            | ImageFormat::Bmp
            | ImageFormat::Gif
    ) {
        return Err(unsupported());
    }
    let mut image = decode(&bytes, format, MAX_INPUT_EDGE, MAX_PIXELS)?;
    if image.width() > ORIGINAL_EDGE || image.height() > ORIGINAL_EDGE {
        image = image.thumbnail(ORIGINAL_EDGE, ORIGINAL_EDGE);
    }
    jpeg(image)
}

fn open_thumb(app_data: &Path, key: &str) -> Option<File> {
    let (bucket, name) = key.split_once('/')?;
    let id = name.strip_suffix(".webp")?;
    if id.len() == 64 {
        // The existing cache verifies the canonical digest, bucket, header and bounds.
        return ProxyCache::for_scan(app_data).ok()?.open_still_thumb(key);
    }
    if probe::thumbnail_rel_path(id) != key || key.is_empty() {
        return None;
    }
    let root = app_data.join("thumbs");
    let shard = root.join(bucket);
    if [app_data, root.as_path(), shard.as_path()]
        .iter()
        .any(|path| !fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !is_reparse_point(&m)))
    {
        return None;
    }
    open_plain(&shard.join(name))
}

fn from_thumb(file: File) -> Result<Part, Failure> {
    let source = read_bounded(file, MAX_BYTES)?;
    let image = decode(
        &source,
        ImageFormat::WebP,
        THUMB_EDGE,
        u64::from(THUMB_EDGE).pow(2),
    )?;
    let pixels = image.to_rgba8();
    let mut bytes = Vec::new();
    WebPEncoder::new_lossless(&mut bytes)
        .encode(
            pixels.as_raw(),
            pixels.width(),
            pixels.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|_| failed())?;
    if bytes.len() <= MAX_BYTES {
        Ok(Part {
            mime: "image/webp",
            bytes,
        })
    } else {
        jpeg(image)
    }
}

fn jpeg(image: DynamicImage) -> Result<Part, Failure> {
    let rgb = image.to_rgb8();
    for quality in [82, 60, 42] {
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, quality)
            .encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .map_err(|_| failed())?;
        if bytes.len() <= MAX_BYTES {
            return Ok(Part {
                mime: "image/jpeg",
                bytes,
            });
        }
    }
    Err(failed())
}

fn decode(
    bytes: &[u8],
    format: ImageFormat,
    edge: u32,
    pixels: u64,
) -> Result<DynamicImage, Failure> {
    let source = || ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(edge);
    limits.max_image_height = Some(edge);
    limits.max_alloc = Some(96 * 1024 * 1024);
    let mut header = source();
    header.limits(limits.clone());
    let (width, height) = header.into_dimensions().map_err(|_| failed())?;
    if width == 0
        || height == 0
        || width > edge
        || height > edge
        || u64::from(width) * u64::from(height) > pixels
    {
        return Err(failed());
    }
    let mut reader = source();
    reader.limits(limits);
    reader.decode().map_err(|_| failed())
}

fn read_bounded(file: File, cap: usize) -> Result<Vec<u8>, Failure> {
    if file.metadata().map_err(|_| failed())?.len() > cap as u64 {
        return Err(failed());
    }
    let mut bytes = Vec::new();
    file.take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed())?;
    if bytes.is_empty() || bytes.len() > cap {
        return Err(failed());
    }
    Ok(bytes)
}

fn open_plain(path: &Path) -> Option<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    (metadata.is_file() && !is_reparse_point(&metadata)).then_some(file)
}
