// 职责：从单部 EXR 的有限头部读取属性和通道描述。
// 输入：有界原件头部及文件戳。
// 输出：数据窗口、样本深度、压缩、颜色类型与透明通道，不解压。
use std::collections::HashSet;

use crate::{media::video_probe::SourceStamp, models::AssetMediaSpecs};

pub(super) fn inspect(mut bytes: &[u8], stamp: SourceStamp) -> Option<AssetMediaSpecs> {
    let header = take(&mut bytes, 8)?;
    let version = u32::from_le_bytes(header[4..].try_into().ok()?);
    // Keep the still-preview single-part safety boundary; tiled and long field names are OK.
    if header[..4] != [0x76, 0x2f, 0x31, 0x01] || version & !0x600 != 2 {
        return None;
    }
    let mut names = HashSet::new();
    let mut dimensions = None;
    let mut channels = None;
    let mut compression = None;
    let mut ended = false;
    for _ in 0..=128 {
        let name = cstr(&mut bytes)?;
        if name.is_empty() {
            ended = true;
            break;
        }
        if !names.insert(name) {
            return None;
        }
        let kind = cstr(&mut bytes)?;
        let bytes_len = u32::from_le_bytes(take(&mut bytes, 4)?.try_into().ok()?) as usize;
        let data = take(&mut bytes, bytes_len)?;
        match (name, kind) {
            (b"dataWindow", b"box2i") => dimensions = window(data),
            (b"channels", b"chlist") => channels = channel_info(data),
            (b"compression", b"compression") if data.len() == 1 => compression = Some(data[0]),
            _ => {}
        }
    }
    if !ended {
        return None;
    }
    let (width, height) = dimensions?;
    let (channels, bit_depth) = channels?;
    let names = channels
        .iter()
        .map(|name| name.rsplit('.').next().unwrap_or(name))
        .collect::<HashSet<_>>();
    let color_space = if names.contains("R") && names.contains("G") && names.contains("B") {
        Some("Linear RGB".to_owned())
    } else if names.contains("Y") && names.contains("RY") && names.contains("BY") {
        Some("Linear Y/Ry/By".to_owned())
    } else if names.contains("Y") && channels.len() <= 2 {
        Some("Linear grayscale".to_owned())
    } else {
        None
    };
    let has_alpha = Some(
        names
            .iter()
            .any(|name| name.eq_ignore_ascii_case("a") || name.eq_ignore_ascii_case("alpha")),
    );
    Some(AssetMediaSpecs::Exr {
        file_size: stamp.file_size,
        modified_at_ms: stamp.mtime_ms,
        width,
        height,
        bit_depth,
        channels,
        color_space,
        has_alpha,
        compression: [
            "None", "RLE", "ZIPS", "ZIP", "PIZ", "PXR24", "B44", "B44A", "DWAA", "DWAB",
            "HTJ2K256", "HTJ2K32",
        ]
        .get(compression? as usize)
        .map(|name| (*name).to_owned()),
    })
}

fn window(raw: &[u8]) -> Option<(u32, u32)> {
    if raw.len() != 16 {
        return None;
    }
    let coord = |at| i64::from(i32::from_le_bytes(raw[at..at + 4].try_into().unwrap()));
    let width = u32::try_from(coord(8) - coord(0) + 1).ok()?;
    let height = u32::try_from(coord(12) - coord(4) + 1).ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

fn channel_info(mut raw: &[u8]) -> Option<(Vec<String>, Option<u8>)> {
    let mut channels = Vec::new();
    let mut depth = None;
    let mut mixed = false;
    let mut seen = HashSet::new();
    while raw != [0] {
        let name = cstr(&mut raw)?;
        if name.is_empty() || channels.len() >= 32 || !seen.insert(name) {
            return None;
        }
        let label = std::str::from_utf8(name)
            .ok()?
            .chars()
            .all(|c| !c.is_control());
        if !label {
            return None;
        }
        let descriptor = take(&mut raw, 16)?;
        let next = match u32::from_le_bytes(descriptor[..4].try_into().ok()?) {
            0 | 2 => 32,
            1 => 16,
            _ => return None,
        };
        if depth.is_some_and(|prior| prior != next) {
            mixed = true;
        }
        depth = Some(next);
        channels.push(String::from_utf8(name.to_vec()).ok()?);
    }
    (!channels.is_empty()).then_some((channels, depth.filter(|_| !mixed)))
}

fn cstr<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = bytes.iter().take(256).position(|byte| *byte == 0)?;
    let name = take(bytes, len)?;
    take(bytes, 1)?;
    Some(name)
}

fn take<'a>(data: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (head, rest) = data.split_at_checked(len)?;
    *data = rest;
    Some(head)
}
