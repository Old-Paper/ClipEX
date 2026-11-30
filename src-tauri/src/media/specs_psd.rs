// 职责：只读解析 PSD/PSB 原件头部及图层计数。
// 输入：普通文件句柄、已复验的文件戳。
// 输出：尺寸、色彩模式、样本深度和可确认的合成透明度，不读像素。
use std::io::{Read, Seek, SeekFrom};

use crate::{media::video_probe::SourceStamp, models::AssetMediaSpecs};

pub(super) fn inspect(
    input: &mut (impl Read + Seek),
    stamp: SourceStamp,
) -> Option<AssetMediaSpecs> {
    let mut header = [0; 26];
    input.read_exact(&mut header).ok()?;
    let word = |at: usize| u16::from_be_bytes(header[at..at + 2].try_into().unwrap());
    let long = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().unwrap());
    let version = word(4);
    if &header[..4] != b"8BPS" || !matches!(version, 1 | 2) || header[6..12] != [0; 6] {
        return None;
    }
    let (channels, height, width, depth, mode) = (word(12), long(14), long(18), word(22), word(24));
    let max = if version == 1 { 30_000 } else { 300_000 };
    if !(1..=max).contains(&width)
        || !(1..=max).contains(&height)
        || !(1..=56).contains(&channels)
        || !matches!(depth, 1 | 8 | 16 | 32)
    {
        return None;
    }
    let (color_mode, base_channels) = match mode {
        0 => (Some("Bitmap"), Some(1)),
        1 => (Some("Grayscale"), Some(1)),
        2 => (Some("Indexed"), Some(1)),
        3 => (Some("RGB"), Some(3)),
        4 => (Some("CMYK"), Some(4)),
        7 => (Some("Multichannel"), None),
        8 => (Some("Duotone"), Some(1)),
        9 => (Some("Lab"), Some(3)),
        _ => (None, None),
    };
    if base_channels.is_some_and(|base| channels < base) {
        return None;
    }
    let count = layer_count(input, stamp.file_size, version == 2);
    // A negative count marks the first alpha channel as merged transparency. Extra
    // channels alone may be spot channels or masks, not transparency.
    let has_alpha = if count.is_some_and(|count| count < 0) {
        Some(true)
    } else if base_channels == Some(channels) {
        Some(false)
    } else {
        None
    };
    Some(AssetMediaSpecs::Psd {
        file_size: stamp.file_size,
        modified_at_ms: stamp.mtime_ms,
        width,
        height,
        bit_depth: Some(depth as u8),
        color_mode: color_mode.map(str::to_owned),
        layers: count.map(|count| u32::from(count.unsigned_abs())),
        has_alpha,
    })
}

fn layer_count(input: &mut (impl Read + Seek), file_len: u64, large: bool) -> Option<i16> {
    // Skip color-mode and resource sections using lengths, not data. At most four length reads.
    for _ in 0..2 {
        skip_section(input, file_len, false)?;
    }
    let outer = read_length(input, large)?;
    if outer == 0 {
        return Some(0);
    }
    let start = input.stream_position().ok()?;
    let end = start.checked_add(outer).filter(|end| *end <= file_len)?;
    if end - start < if large { 8 } else { 4 } {
        return None;
    }
    let inner = read_length(input, large)?;
    if inner == 0 {
        // Alternate Layr/Lr16/Lr32 blocks can still describe layers; don't report zero.
        return None;
    }
    let at = input.stream_position().ok()?;
    if inner < 2 || at.checked_add(inner)? > end {
        return None;
    }
    let mut count = [0; 2];
    input.read_exact(&mut count).ok()?;
    Some(i16::from_be_bytes(count))
}

fn skip_section(input: &mut (impl Read + Seek), len: u64, large: bool) -> Option<()> {
    let bytes = read_length(input, large)?;
    let target = input
        .stream_position()
        .ok()?
        .checked_add(bytes)
        .filter(|end| *end <= len)?;
    input.seek(SeekFrom::Start(target)).ok()?;
    Some(())
}

fn read_length(input: &mut impl Read, large: bool) -> Option<u64> {
    let mut raw = [0; 8];
    input
        .read_exact(if large { &mut raw } else { &mut raw[4..] })
        .ok()?;
    Some(u64::from_be_bytes(raw))
}
