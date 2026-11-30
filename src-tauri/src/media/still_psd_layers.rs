// 职责：验证受限 PSD 图层记录，再用 psd crate 合成简单可见图层。
// 输入：已通过画布检查的 PSD、图层段偏移与缺失合并图的状态。
// 输出：降级合成的 RGBA，或明确拒绝复杂/不安全图层。
use std::{fs::File, io::{BufReader, Read, Seek, SeekFrom}};

use image::RgbaImage;
use super::{BAD, Header, StillError, checked_pixels};

pub(super) fn layer_count(input: &mut BufReader<File>, (start, size): (u64, u64)) -> Result<i16, StillError> {
    if size < 4 { return if size == 0 { Ok(0) } else { Err(BAD) }; }
    input.seek(SeekFrom::Start(start)).map_err(|_| BAD)?;
    let length = number::<4>(input).map(u32::from_be_bytes)? as u64;
    if length == 0 { return Ok(0); }
    if length < 2 || length > size - 4 { return Err(BAD); }
    number::<2>(input).map(i16::from_be_bytes)
}

fn number<const N: usize>(input: &mut impl Read) -> Result<[u8; N], StillError> {
    let mut buf = [0; N];
    input.read_exact(&mut buf).map_err(|_| BAD)?;
    Ok(buf)
}

pub(super) fn flatten(mut input: BufReader<File>, len: u64, composite: u64, count: i16, h: &Header) -> Result<RgbaImage, StillError> {
    let count = u64::from(count.unsigned_abs());
    if count > 16 || len > 32 * 1024 * 1024 || h.channels > 4 {
        return Err(StillError::TooLarge);
    }
    checked_pixels(h.width, h.height, 32 + 12 * count, 4 * len + 32 * 1024 * 1024)?;
    input.seek(SeekFrom::Start(26)).map_err(|_| BAD)?;
    for _ in 0..2 { super::section(&mut input, len)?; }
    let (start, size) = super::section(&mut input, len)?;
    input.seek(SeekFrom::Start(start)).map_err(|_| BAD)?;
    let length = u64::from(u32::from_be_bytes(number(&mut input)?));
    if length < 2 || length > size.saturating_sub(4) { return Err(BAD); }
    let records_end = start + 4 + length;
    number::<2>(&mut input)?;
    let mut payloads = Vec::new();
    let mut visible = false;
    for _ in 0..count {
        let top = i32::from_be_bytes(number(&mut input)?);
        let left = i32::from_be_bytes(number(&mut input)?);
        let bottom = i32::from_be_bytes(number(&mut input)?);
        let right = i32::from_be_bytes(number(&mut input)?);
        if top < 0 || left < 0 || bottom <= top || right <= left || bottom as u32 > h.height || right as u32 > h.width {
            return Err(BAD);
        }
        let channels = u16::from_be_bytes(number(&mut input)?);
        if !(3..=4).contains(&channels) { return Err(BAD); }
        let pixels = (bottom - top) as u64 * (right - left) as u64;
        let mut seen = std::collections::HashSet::new();
        for _ in 0..channels {
            let channel = i16::from_be_bytes(number(&mut input)?);
            let length = u64::from(u32::from_be_bytes(number(&mut input)?));
            if !(-1..=2).contains(&channel) || !seen.insert(channel) || length != pixels + 2 { return Err(BAD); }
            payloads.push(length);
        }
        if number::<8>(&mut input)? != *b"8BIMnorm" { return Err(BAD); }
        let [opacity, clipping, flags, _] = number(&mut input)?;
        if clipping != 0 { return Err(BAD); }
        visible |= opacity != 0 && flags & 2 == 0;
        let (extra, len) = super::section(&mut input, records_end)?;
        input.seek(SeekFrom::Start(extra)).map_err(|_| BAD)?;
        // Only a Pascal name; no masks, structural group tags, or effects.
        if len < 12 || number::<8>(&mut input)? != [0; 8] { return Err(BAD); }
        let name_len = u64::from(number::<1>(&mut input)?[0]);
        if len != 8 + (1 + name_len).next_multiple_of(4) { return Err(BAD); }
        input.seek(SeekFrom::Start(extra + len)).map_err(|_| BAD)?;
    }
    if !visible { return Err(BAD); }
    for len in payloads {
        let start = input.stream_position().map_err(|_| BAD)?;
        let end = start.checked_add(len).filter(|&end| end <= records_end).ok_or(BAD)?;
        if number::<2>(&mut input)? != [0, 0] { return Err(BAD); }
        input.seek(SeekFrom::Start(end)).map_err(|_| BAD)?;
    }
    // Give the library a valid placeholder composite; only its layer result is used.
    input.seek(SeekFrom::Start(0)).map_err(|_| BAD)?;
    let mut data = vec![0; composite as usize + 2 + h.pixels * h.channels];
    input.read_exact(&mut data[..composite as usize]).map_err(|_| BAD)?;
    let psd = psd::Psd::from_bytes(&data).map_err(|_| BAD)?;
    let rgba = psd.flatten_layers_rgba(&|_| true).map_err(|_| BAD)?;
    RgbaImage::from_raw(h.width, h.height, rgba).ok_or(BAD)
}
