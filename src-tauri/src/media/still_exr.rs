// 职责：预检单部件平面 EXR，并将线性样本转换为显示用 RGBA8。
// 输入：只读文件句柄、文件长度及受限的 EXR 元数据。
// 输出：ACES Filmic 映射后经 sRGB OETF 编码的像素。
use std::{fs::File, io::{BufReader, Read, Seek, SeekFrom}};

use exr::prelude::*;
use image::{Rgba, RgbaImage};

use super::{checked_pixels, StillError};

const BAD: StillError = StillError::Decode;
const MAX_HEADER: u64 = 256 * 1024;
const SCRATCH: u64 = 64 * 1024 * 1024;

struct Layout { width: u32, height: u32, gray: bool }

pub(super) fn decode(file: File, file_len: u64) -> std::result::Result<RgbaImage, StillError> {
    let mut input = BufReader::new(file);
    let layout = inspect(&mut input, file_len)?;
    input.seek(SeekFrom::Start(0)).map_err(|_| BAD)?;
    if layout.gray {
        let image = read().no_deep_data().largest_resolution_level()
            .specific_channels().required("Y").optional("A", 1.0f32)
            .collect_pixels(|_, _: &(ChannelDescription, Option<ChannelDescription>)| RgbaImage::new(layout.width, layout.height), |image, pos, (y, a): (f32, f32)| {
                let y = display(y);
                image.put_pixel(pos.x() as u32, pos.y() as u32, Rgba([y, y, y, alpha(a)]));
            }).first_valid_layer().all_attributes().non_parallel().pedantic().from_buffered(input)
            .map_err(|_| BAD)?;
        Ok(image.layer_data.channel_data.pixels)
    } else {
        let image = read().no_deep_data().largest_resolution_level()
            .rgba_channels(|_, _: &RgbaChannels| RgbaImage::new(layout.width, layout.height), |image, pos, (r, g, b, a): (f32, f32, f32, f32)| {
                image.put_pixel(pos.x() as u32, pos.y() as u32, Rgba([display(r), display(g), display(b), alpha(a)]));
            }).first_valid_layer().all_attributes().non_parallel().pedantic().from_buffered(input)
            .map_err(|_| BAD)?;
        Ok(image.layer_data.channel_data.pixels)
    }
}

fn clean(x: f32) -> f32 { if x.is_finite() && x > 0.0 { x } else { 0.0 } }

fn display(value: f32) -> u8 {
    let x = clean(value).min(65_504.0);
    // Narkowicz ACES Filmic fit, then standard IEC 61966-2-1 transfer.
    let mapped = (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0);
    let srgb = if mapped <= 0.003_130_8 { 12.92 * mapped } else { 1.055 * mapped.powf(1.0 / 2.4) - 0.055 };
    (255.0 * srgb).round() as u8
}

fn alpha(value: f32) -> u8 { (255.0 * clean(value).min(1.0)).round() as u8 }

fn inspect(input: &mut BufReader<File>, len: u64) -> std::result::Result<Layout, StillError> {
    let mut head = [0; 8];
    input.read_exact(&mut head).map_err(|_| BAD)?;
    let version = u32::from_le_bytes(head[4..].try_into().unwrap());
    // Single part; allow tiles and long names, not multipart/deep/non-image data.
    if head[..4] != [0x76, 0x2f, 0x31, 0x01] || version & !0x600 != 2 {
        return Err(BAD);
    }
    let mut window = None;
    let mut compression = None;
    let mut channels = None;
    let mut tiles = None;
    let mut names = std::collections::HashSet::new();
    loop {
        let name = cstr(input)?;
        if name.is_empty() { break; }
        if !names.insert(name.clone()) || names.len() > 128 { return Err(BAD); }
        let kind = cstr(input)?;
        let mut size = [0; 4];
        input.read_exact(&mut size).map_err(|_| BAD)?;
        let size = u32::from_le_bytes(size) as u64;
        let end = input.stream_position().map_err(|_| BAD)?.checked_add(size).ok_or(BAD)?;
        if end > len || end > MAX_HEADER { return Err(BAD); }
        if matches!(name.as_slice(), b"dataWindow" | b"displayWindow" | b"channels" | b"compression" | b"tiles") {
            let mut data = vec![0; size as usize];
            input.read_exact(&mut data).map_err(|_| BAD)?;
            match (name.as_slice(), kind.as_slice()) {
                (b"dataWindow", b"box2i") => window = Some(dimensions(&data)?),
                (b"displayWindow", b"box2i") => { dimensions(&data)?; }
                (b"channels", b"chlist") => channels = Some(channel_info(&data)?),
                (b"compression", b"compression") if data.len() == 1 && data[0] <= 5 => compression = Some(data[0]),
                (b"tiles", b"tiledesc") if data.len() == 9 && data[8] & 0x0f == 0 => {
                    let x = u32::from_le_bytes(data[..4].try_into().unwrap());
                    let y = u32::from_le_bytes(data[4..8].try_into().unwrap());
                    tiles = Some((x, y));
                }
                _ => return Err(BAD),
            }
        } else {
            // Unknown metadata is not needed for our display. exr validates it on decode.
            input.seek(SeekFrom::Start(end)).map_err(|_| BAD)?;
        }
    }
    let (width, height) = window.ok_or(BAD)?;
    let (bytes, gray) = channels.ok_or(BAD)?;
    compression.ok_or(BAD)?;
    if let Some((w, h)) = tiles { checked_pixels(w, h, bytes * 6, SCRATCH)?; }
    if (version & 0x200 != 0) != tiles.is_some() { return Err(BAD); }
    // Include decompression/transform scratch and resizing's floating-point intermediate.
    checked_pixels(width, height, 20 + bytes * 3, SCRATCH)?;
    Ok(Layout { width, height, gray })
}

fn cstr(input: &mut impl Read) -> std::result::Result<Vec<u8>, StillError> {
    let mut result = Vec::new();
    for _ in 0..256 {
        let mut byte = [0];
        input.read_exact(&mut byte).map_err(|_| BAD)?;
        if byte[0] == 0 { return Ok(result); }
        result.push(byte[0]);
    }
    Err(BAD)
}

fn dimensions(raw: &[u8]) -> std::result::Result<(u32, u32), StillError> {
    if raw.len() != 16 { return Err(BAD); }
    let read = |offset| i64::from(i32::from_le_bytes(raw[offset..offset + 4].try_into().unwrap()));
    let extent = |upper, lower| {
        let span = read(upper) - read(lower) + 1;
        if span <= 0 { return Err(BAD); }
        u32::try_from(span).map_err(|_| StillError::TooLarge)
    };
    let dimensions = (extent(8, 0)?, extent(12, 4)?);
    checked_pixels(dimensions.0, dimensions.1, 4, 0)?;
    Ok(dimensions)
}

fn channel_info(mut raw: &[u8]) -> std::result::Result<(u64, bool), StillError> {
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0;
    while raw != [0] {
        let end = raw.iter().position(|&b| b == 0).filter(|n| (1..=255).contains(n)).ok_or(BAD)?;
        let name = &raw[..end];
        if !seen.insert(name) || seen.len() > 16 { return Err(BAD); }
        let descriptor = raw.get(end + 1..end + 17).ok_or(BAD)?;
        bytes += match u32::from_le_bytes(descriptor[..4].try_into().unwrap()) {
            1 => 2,
            2 => 4,
            _ => return Err(BAD),
        };
        if descriptor[8..] != [1, 0, 0, 0, 1, 0, 0, 0] { return Err(BAD); }
        raw = &raw[end + 17..];
    }
    let rgb = [&b"R"[..], &b"G"[..], &b"B"[..]].into_iter().all(|name| seen.contains(name));
    let gray = seen.contains(&b"Y"[..]);
    if !rgb && !gray { return Err(BAD); }
    Ok((bytes, !rgb))
}
