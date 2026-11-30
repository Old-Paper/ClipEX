// 职责：把三个已缩小的采样帧从左至右编成一张有界 JPEG。
// 输入：视频在 15%、50%、85% 的 FFmpeg JPEG 产物，单帧最长边 320px。
// 输出：最长边不超过 960×320 且不携带原片元数据的单个 JPEG。
use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, GenericImage, ImageFormat, ImageReader, Limits, RgbImage};

use super::super::{failed, Failure, Part, MAX_BYTES};

pub(super) fn combine(frames: Vec<Part>) -> Result<Part, Failure> {
    if frames.len() != 3 {
        return Err(failed());
    }
    let frames = frames
        .into_iter()
        .map(decode)
        .collect::<Result<Vec<_>, _>>()?;
    let tile_width = frames
        .iter()
        .map(RgbImage::width)
        .max()
        .ok_or_else(failed)?;
    let height = frames
        .iter()
        .map(RgbImage::height)
        .max()
        .ok_or_else(failed)?;
    let mut collage = RgbImage::new(tile_width * 3, height);
    for (index, frame) in frames.iter().enumerate() {
        let x = index as u32 * tile_width + (tile_width - frame.width()) / 2;
        let y = (height - frame.height()) / 2;
        collage.copy_from(frame, x, y).map_err(|_| failed())?;
    }
    for quality in [82, 64, 48, 32] {
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, quality)
            .encode(
                collage.as_raw(),
                collage.width(),
                collage.height(),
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

fn decode(frame: Part) -> Result<RgbImage, Failure> {
    let mut reader = ImageReader::with_format(Cursor::new(frame.bytes), ImageFormat::Jpeg);
    let mut limits = Limits::default();
    limits.max_image_width = Some(320);
    limits.max_image_height = Some(320);
    limits.max_alloc = Some(4 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map(|frame| frame.into_rgb8())
        .map_err(|_| failed())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn horizontally_composes_in_sample_order() {
        let frames = [[255, 0, 0], [0, 255, 0], [0, 0, 255]].map(|color| {
            let image = RgbImage::from_pixel(32, 24, Rgb(color));
            let mut bytes = Vec::new();
            JpegEncoder::new(&mut bytes)
                .encode(image.as_raw(), 32, 24, ExtendedColorType::Rgb8)
                .unwrap();
            Part {
                mime: "image/jpeg",
                bytes,
            }
        });
        let collage = combine(frames.into()).unwrap();
        let decoded = image::load_from_memory(&collage.bytes).unwrap().into_rgb8();
        assert_eq!(decoded.dimensions(), (96, 24));
        for (index, x) in [16, 48, 80].into_iter().enumerate() {
            assert!(decoded.get_pixel(x, 12)[index] > 220);
        }
    }
}
