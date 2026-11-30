// 职责：在隔离子进程中分派受限 PSD/EXR 解码，并缩放编码 WebP。
// 输入：只读源文件与既有私有暂存文件、固定最长边档位。
// 输出：不超过目标边长的带透明度 sRGB WebP，或固定错误码。
#[path = "still_exr.rs"]
mod exr;
#[path = "still_psd.rs"]
mod psd;

use std::path::Path;

use super::still_worker::open_plain;

use image::{codecs::webp::WebPEncoder, imageops::FilterType, ColorType, DynamicImage};

use super::still_contract::StillError;

const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EDGE: u32 = 16_384;

fn checked_pixels(width: u32, height: u32, per_pixel: u64, fixed: u64) -> Result<usize, StillError> {
    if width == 0 || height == 0 {
        return Err(StillError::Decode);
    }
    let pixels = u64::from(width) * u64::from(height);
    if width.max(height) > MAX_EDGE
        || pixels.checked_mul(per_pixel).and_then(|n| n.checked_add(fixed))
            .is_none_or(|n| n > MAX_BYTES)
    {
        return Err(StillError::TooLarge);
    }
    Ok(pixels as usize)
}

pub(super) fn encode(source: &Path, output: &Path, edge: u32) -> Result<(), StillError> {
    let input = open_plain(source, false)?;
    let len = input.metadata().map_err(|_| StillError::Unavailable)?.len();
    if len > MAX_BYTES {
        return Err(StillError::TooLarge);
    }
    let pixels = match source.extension().and_then(|ext| ext.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("psd") => psd::decode(input, len)?,
        Some(ext) if ext.eq_ignore_ascii_case("exr") => exr::decode(input, len)?,
        _ => return Err(StillError::Decode),
    };
    // DynamicImage's resize uses the alpha channel for its RGBA resampling path.
    let pixels = DynamicImage::ImageRgba8(pixels).resize(edge, edge, FilterType::Triangle).into_rgba8();
    let stage = open_plain(output, true)?;
    let meta = stage.metadata().map_err(|_| StillError::Unavailable)?;
    if meta.len() != 0 {
        return Err(StillError::Unavailable);
    }
    WebPEncoder::new_lossless(stage)
        .encode(pixels.as_raw(), pixels.width(), pixels.height(), ColorType::Rgba8.into())
        .map_err(|_| StillError::Decode)
}
