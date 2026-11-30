// 职责：有界读取 PSD 合并预览，必要时降级合成简单可见层。
// 输入：只读 PSD 句柄与实际长度，支持 8/16 位 RGB、灰度及 CMYK。
// 输出：按默认 RGB/灰度显示假设转换的 8 位 RGBA，或结构化失败。
#[path = "still_psd_layers.rs"]
mod layers;

use std::{fs::File, io::{BufReader, Read, Seek, SeekFrom}};
use image::RgbaImage;
use super::{checked_pixels, StillError};

const BAD: StillError = StillError::Decode;
const SCRATCH: u64 = 48 * 1024 * 1024;

struct Header {
    width: u32,
    height: u32,
    channels: usize,
    extra_alpha: bool,
    bytes: usize,
    mode: u16,
    pixels: usize,
}

pub(super) fn decode(file: File, len: u64) -> Result<RgbaImage, StillError> {
    let mut input = BufReader::new(file);
    let mut data = [0; 26];
    input.read_exact(&mut data).map_err(|_| BAD)?;
    if &data[..4] != b"8BPS" || data[4..12] != [0, 1, 0, 0, 0, 0, 0, 0] {
        return Err(BAD);
    }
    let width = u32::from_be_bytes(data[18..22].try_into().unwrap());
    let height = u32::from_be_bytes(data[14..18].try_into().unwrap());
    checked_pixels(width, height, 4, 0)?;
    let channels = u16::from_be_bytes([data[12], data[13]]) as usize;
    let bytes = match u16::from_be_bytes([data[22], data[23]]) {
        8 => 1,
        16 => 2,
        _ => return Err(BAD),
    };
    let mode = u16::from_be_bytes([data[24], data[25]]);
    let base = match mode { 1 => 1, 3 => 3, 4 => 4, _ => return Err(BAD) };
    if !(base..=56).contains(&channels) { return Err(BAD); }
    let pixels = checked_pixels(width, height, (24 + bytes * channels) as u64, SCRATCH)?;
    for _ in 0..2 { section(&mut input, len)?; }
    let layers = section(&mut input, len)?;
    let composite = input.stream_position().map_err(|_| BAD)?;
    let count = layers::layer_count(&mut input, layers)?;
    input.seek(SeekFrom::Start(composite)).map_err(|_| BAD)?;
    let header = Header { width, height, channels, extra_alpha: channels == base + 1 && count <= 0, bytes, mode, pixels };
    match planes(&mut input, len, &header) {
        Ok(planes) => convert(&header, &planes),
        Err(StillError::Decode) if count != 0 && mode == 3 && bytes == 1 => {
            layers::flatten(input, len, composite, count, &header)
        }
        Err(error) => Err(error),
    }
}

fn section(input: &mut (impl Read + Seek), len: u64) -> Result<(u64, u64), StillError> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes).map_err(|_| BAD)?;
    let size = u32::from_be_bytes(bytes) as u64;
    let pos = input.stream_position().map_err(|_| BAD)?;
    let end = pos.checked_add(size).filter(|&e| e <= len).ok_or(BAD)?;
    input.seek(SeekFrom::Start(end)).map_err(|_| BAD)?;
    Ok((pos, size))
}

fn method(input: &mut impl Read) -> Result<u16, StillError> {
    let mut mode = [0; 2];
    input.read_exact(&mut mode).map_err(|_| BAD)?;
    Ok(u16::from_be_bytes(mode))
}

fn planes(input: &mut BufReader<File>, len: u64, h: &Header) -> Result<Vec<u8>, StillError> {
    let row = h.width as usize * h.bytes;
    let rows = h.channels * h.height as usize;
    let method = method(input)?;
    let remaining = len.checked_sub(input.stream_position().map_err(|_| BAD)?).ok_or(BAD)?;
    let total = row * rows;
    match method {
        0 if remaining >= total as u64 => {
            let mut out = vec![0; total];
            input.read_exact(&mut out).map_err(|_| BAD)?;
            Ok(out)
        }
        1 if rows as u64 * 2 <= remaining => {
            let mut lengths = Vec::with_capacity(rows);
            for _ in 0..rows { lengths.push(self::method(input)?); }
            let compressed: u64 = lengths.iter().map(|&n| u64::from(n)).sum();
            if compressed > remaining - rows as u64 * 2 { return Err(BAD); }
            let mut out = vec![0; total];
            let mut packed = Vec::new();
            for (encoded, row) in lengths.into_iter().zip(out.chunks_exact_mut(row)) {
                packed.resize(encoded as usize, 0);
                input.read_exact(&mut packed).map_err(|_| BAD)?;
                unpack(&packed, row)?;
            }
            Ok(out)
        }
        2 | 3 => {
            let mut out = vec![0; total];
            let mut stream = flate2::read::ZlibDecoder::new(input.take(remaining));
            stream.read_exact(&mut out).map_err(|_| BAD)?;
            if stream.read(&mut [0]).map_err(|_| BAD)? != 0 { return Err(BAD); }
            if method == 3 {
                for line in out.chunks_exact_mut(row) {
                    if h.bytes == 1 {
                        for x in 1..line.len() { line[x] = line[x].wrapping_add(line[x - 1]); }
                    } else {
                        let mut last = 0u16;
                        for pair in line.chunks_exact_mut(2) {
                            last = last.wrapping_add(u16::from_be_bytes([pair[0], pair[1]]));
                            pair.copy_from_slice(&last.to_be_bytes());
                        }
                    }
                }
            }
            Ok(out)
        }
        _ => Err(BAD),
    }
}

fn unpack(src: &[u8], out: &mut [u8]) -> Result<(), StillError> {
    let mut src = src;
    let mut out = out;
    while let Some((&count, next)) = src.split_first() {
        src = next;
        match count as i8 {
            -128 => (),
            count if count >= 0 => {
                let n = count as usize + 1;
                out.get_mut(..n).ok_or(BAD)?.copy_from_slice(src.get(..n).ok_or(BAD)?);
                src = &src[n..];
                out = &mut out[n..];
            }
            count => {
                let n = (1 - i16::from(count)) as usize;
                let (&value, rest) = src.split_first().ok_or(BAD)?;
                out.get_mut(..n).ok_or(BAD)?.fill(value);
                src = rest;
                out = &mut out[n..];
            }
        }
    }
    if !out.is_empty() { return Err(BAD); }
    Ok(())
}

fn convert(h: &Header, bytes: &[u8]) -> Result<RgbaImage, StillError> {
    let mut rgba = Vec::with_capacity(h.pixels * 4);
    for i in 0..h.pixels {
        let read = |c: usize| -> u32 {
            let offset = (c * h.pixels + i) * h.bytes;
            if h.bytes == 1 { u32::from(bytes[offset]) * 257 }
            else { u32::from(u16::from_be_bytes([bytes[offset], bytes[offset + 1]])) }
        };
        let to_u8 = |v: u32| ((v + 128) / 257) as u8;
        let (rgb, components) = match h.mode {
            1 => ([to_u8(read(0)); 3], 1),
            3 => ([to_u8(read(0)), to_u8(read(1)), to_u8(read(2))], 3),
            4 => {
                // Photoshop stores inverted ink samples. This is an unprofiled CMYK approximation.
                let k = read(3);
                let channel = |c| to_u8((read(c) * k + 32_767) / 65_535);
                ([channel(0), channel(1), channel(2)], 4)
            }
            _ => return Err(BAD),
        };
        rgba.extend_from_slice(&rgb);
        rgba.push(if h.extra_alpha { to_u8(read(components)) } else { 255 });
    }
    RgbaImage::from_raw(h.width, h.height, rgba).ok_or(BAD)
}
