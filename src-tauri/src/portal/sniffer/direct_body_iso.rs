// 职责：仅遍历有界的 ISO BMFF 元数据，核对媒体轨类别。
// 输入：暂存文件的头部、长度和可定位句柄。
// 输出：与目标路径后缀一致的图片或音视频容器判断。
use super::{be32, read_at, Read, Seek};

pub(super) fn iso(file: &mut (impl Read + Seek), b: &[u8], len: u64, ext: &str) -> bool {
    let Some(ftyp) = b.get(..4).and_then(be32) else {
        return false;
    };
    if b.get(4..8) != Some(b"ftyp") || ftyp < 16 || ftyp > b.len() as u64 || ftyp % 4 != 0 {
        return false;
    }
    let brands = [b.get(8..12).unwrap()]
        .into_iter()
        .chain(b[16..ftyp as usize].chunks_exact(4));
    match ext {
        ".avif" => return brands.clone().any(|p| matches!(p, b"avif" | b"avis")),
        ".heic" => {
            return brands
                .clone()
                .any(|p| matches!(p, b"heic" | b"heix" | b"hevc" | b"hevx"))
        }
        ".heif" => return brands.clone().any(|p| matches!(p, b"mif1" | b"msf1")),
        _ => {}
    }
    if brands
        .clone()
        .any(|p| matches!(p, b"avif" | b"avis" | b"heic" | b"mif1" | b"msf1"))
    {
        return false;
    }
    // Check the stream types using only bounded box-header reads, even when moov follows mdat.
    let mut pending = vec![(ftyp, len, 0u8)];
    let (mut media, mut video, mut audio) = (false, false, false);
    for _ in 0..256 {
        let Some((at, end, depth)) = pending.pop() else {
            return media
                && if ext == ".m4a" {
                    audio && !video
                } else {
                    video
                };
        };
        if at == end {
            continue;
        }
        let Some(header) = read_at(file, at, 16.min(end.saturating_sub(at) as usize)) else {
            return false;
        };
        let Some(kind) = header.get(4..8) else {
            return false;
        };
        let (size, start) = match be32(&header[..4]).unwrap() {
            0 => (end - at, 8),
            1 if header.len() == 16 => (u64::from_be_bytes(header[8..16].try_into().unwrap()), 16),
            1 => return false,
            n => (n, 8),
        };
        if size < start || size > end - at {
            return false;
        }
        pending.push((at + size, end, depth));
        match (depth, kind) {
            (0, b"mdat") if size > start => media = true,
            (0, b"moov") | (1, b"trak") | (2, b"mdia") => {
                pending.push((at + start, at + size, depth + 1))
            }
            (3, b"hdlr") if size >= start + 12 => {
                let Some(handler) = read_at(file, at + start + 8, 4) else {
                    return false;
                };
                video |= handler == b"vide";
                audio |= handler == b"soun";
            }
            _ => {}
        }
    }
    false
}
