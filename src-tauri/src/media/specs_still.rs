// 职责：只读解析普通图、PSD 和 EXR 的有界头部。
// 输入：已经过 SQLite 路径校验的原件及文件戳。
// 输出：规格 DTO；不解码像素、不产生代理。
#[path = "specs_exr.rs"]
mod exr;
#[path = "specs_image.rs"]
mod image;
#[path = "specs_psd.rs"]
mod psd;

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use crate::media::{still_worker::open_plain, video_probe::SourceStamp};
use crate::models::AssetMediaSpecs;

const MAX_HEADER: usize = 256 * 1024;

pub(super) fn supported(ext: &str) -> bool {
    matches!(
        ext,
        "psd" | "exr" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "ico"
    )
}

pub(in crate::media) fn dimensions(mut file: &File, ext: &str) -> io::Result<Option<(u32, u32)>> {
    file.seek(SeekFrom::Start(0))?;
    let mut head = Vec::new();
    file.take(MAX_HEADER as u64).read_to_end(&mut head)?;
    Ok(image::inspect(&head, ext).map(|(_, data)| (data.width, data.height)))
}

pub(super) fn inspect(path: &Path, stamp: SourceStamp, ext: &str) -> Option<AssetMediaSpecs> {
    // Unsupported formats must not start a decoder or read any bytes.
    match ext {
        "psd" => psd::inspect(&mut open_plain(path, false).ok()?, stamp),
        "exr" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "ico" => {
            let mut head = Vec::new();
            open_plain(path, false)
                .ok()?
                .take(MAX_HEADER as u64)
                .read_to_end(&mut head)
                .ok()?;
            if ext == "exr" {
                return exr::inspect(&head, stamp);
            }
            let (format, data) = image::inspect(&head, ext)?;
            Some(AssetMediaSpecs::Image {
                file_size: stamp.file_size,
                modified_at_ms: stamp.mtime_ms,
                format: format.to_owned(),
                width: data.width,
                height: data.height,
                bit_depth: data.bit_depth,
                color_space: data.color_space.map(str::to_owned),
                has_alpha: data.has_alpha,
            })
        }
        _ => None,
    }
}
