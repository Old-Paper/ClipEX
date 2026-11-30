// 职责：识别常见图片的尺寸、样本格式和透明度声明。
// 输入：最多 256 KiB 的图片头部与已识别扩展名。
// 输出：格式标签和头部证据，不解析压缩像素。
#[path = "specs_tiff.rs"]
mod tiff;

pub(super) struct Header {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) bit_depth: Option<u8>,
    pub(super) color_space: Option<&'static str>,
    pub(super) has_alpha: Option<bool>,
}

impl Header {
    fn new(
        width: u32,
        height: u32,
        bit_depth: Option<u8>,
        color_space: Option<&'static str>,
        has_alpha: Option<bool>,
    ) -> Option<Self> {
        (width > 0 && height > 0).then_some(Self {
            width,
            height,
            bit_depth,
            color_space,
            has_alpha,
        })
    }
}

pub(super) fn inspect(head: &[u8], ext: &str) -> Option<(&'static str, Header)> {
    let (format, result) = match ext {
        "png" => ("PNG", png(head)),
        "jpeg" | "jpg" => ("JPEG", jpeg(head)),
        "webp" => ("WebP", webp(head)),
        "bmp" => ("BMP", bmp(head)),
        "gif" => ("GIF", gif(head)),
        "ico" => ("ICO", ico(head)),
        "tif" | "tiff" => ("TIFF", tiff::inspect(head)),
        _ => return None,
    };
    Some((format, result?))
}

fn png(bytes: &[u8]) -> Option<Header> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR") {
        return None;
    }
    let data = bytes.get(16..33)?;
    let (depth, kind) = (data[8], data[9]);
    let color = match (kind, depth) {
        (0, 1 | 2 | 4 | 8 | 16) | (4, 8 | 16) => "Grayscale",
        (2 | 6, 8 | 16) => "RGB",
        (3, 1 | 2 | 4 | 8) => "Indexed",
        _ => return None,
    };
    let mut color = Some(color);
    let mut alpha = matches!(kind, 4 | 6).then_some(true);
    let mut chunks = &bytes[33..];
    for _ in 0..256 {
        let Some(tag) = chunks.get(4..8) else { break };
        if matches!(tag, b"IDAT" | b"IEND") {
            alpha.get_or_insert(false);
            break;
        }
        let size = be32(chunks, 0)? as usize;
        let Some(rest) = chunks.get(size.checked_add(12)?..) else {
            break;
        };
        if tag == b"tRNS" {
            alpha = Some(true);
        }
        if tag == b"sRGB" && size == 1 && matches!(kind, 2 | 3 | 6) {
            color = Some("sRGB");
        }
        chunks = rest;
    }
    Header::new(be32(data, 0)?, be32(data, 4)?, Some(depth), color, alpha)
}

fn jpeg(bytes: &[u8]) -> Option<Header> {
    let mut rest = bytes.strip_prefix(b"\xff\xd8")?;
    let (mut jfif, mut adobe) = (false, None);
    for _ in 0..256 {
        let marker = rest.iter().take(64).position(|b| *b != 0xff)?;
        if marker == 0 {
            return None;
        }
        let code = rest[marker];
        rest = rest.get(marker + 1..)?;
        if matches!(code, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let data = rest.get(2..8)?;
            let color = match data[5] {
                1 => Some("Grayscale"),
                3 if adobe == Some(0) => Some("RGB"),
                3 if jfif || adobe == Some(1) => Some("YCbCr"),
                4 if adobe == Some(2) => Some("YCCK"),
                4 => Some("CMYK"),
                _ => None,
            };
            if !matches!(data[0], 2..=16) {
                return None;
            }
            let declared = be16(rest, 0)? as usize;
            if declared != 8 + 3 * data[5] as usize {
                return None;
            }
            rest.get(..declared)?;
            return Header::new(
                u32::from(be16(data, 3)?),
                u32::from(be16(data, 1)?),
                Some(data[0]),
                color,
                Some(false),
            );
        }
        if matches!(code, 0x00 | 0xd8 | 0xd9 | 0xda) {
            return None;
        }
        if matches!(code, 0x01 | 0xd0..=0xd7) {
            continue;
        }
        let len = be16(rest, 0)? as usize;
        let segment = rest.get(2..len)?;
        jfif |= code == 0xe0 && segment.starts_with(b"JFIF\0");
        if code == 0xee && segment.starts_with(b"Adobe") {
            adobe = segment.get(11).copied();
        }
        rest = rest.get(len..)?;
    }
    None
}

fn webp(bytes: &[u8]) -> Option<Header> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let size = le32(bytes, 16)?;
    let data = bytes.get(20..)?;
    match bytes.get(12..16)? {
        b"VP8X" if size == 10 => {
            let width = le24(data, 4)? + 1;
            let height = le24(data, 7)? + 1;
            Header::new(
                width,
                height,
                Some(8),
                Some("RGB"),
                Some(data[0] & 0x10 != 0),
            )
        }
        b"VP8L" if size >= 5 && data.first() == Some(&0x2f) => {
            let bits = le32(data, 1)?;
            if bits >> 29 != 0 {
                return None;
            }
            Header::new(
                (bits & 0x3fff) + 1,
                ((bits >> 14) & 0x3fff) + 1,
                Some(8),
                Some("RGB"),
                Some(bits & (1 << 28) != 0),
            )
        }
        b"VP8 " if size >= 10 && data.get(3..6)? == [0x9d, 1, 0x2a] => {
            let width = u32::from(le16(data, 6)? & 0x3fff);
            let height = u32::from(le16(data, 8)? & 0x3fff);
            Header::new(width, height, Some(8), Some("YCbCr"), Some(false))
        }
        _ => None,
    }
}

fn bmp(bytes: &[u8]) -> Option<Header> {
    if !bytes.starts_with(b"BM") {
        return None;
    }
    let dib = le32(bytes, 14)?;
    let (width, height, pixel, compression, alpha) = match dib {
        12 => (
            u32::from(le16(bytes, 18)?),
            u32::from(le16(bytes, 20)?),
            le16(bytes, 24)?,
            0,
            0,
        ),
        40 | 52 | 56 | 108 | 124 => {
            let width = u32::try_from(le32(bytes, 18)? as i32).ok()?;
            let height = (le32(bytes, 22)? as i32).unsigned_abs();
            let compression = le32(bytes, 30)?;
            let alpha = if dib >= 56 || compression == 6 {
                le32(bytes, 66)?
            } else {
                0
            };
            (width, height, le16(bytes, 28)?, compression, alpha)
        }
        _ => return None,
    };
    let (depth, color, alpha) = match pixel {
        1 | 2 | 4 | 8 => (Some(pixel as u8), "Indexed", Some(false)),
        24 => (Some(8), "RGB", Some(false)),
        32 if compression == 0 => (Some(8), "RGB", Some(false)),
        16 | 32 => (None, "RGB", Some(alpha != 0)),
        _ => return None,
    };
    Header::new(width, height, depth, Some(color), alpha)
}

fn gif(bytes: &[u8]) -> Option<Header> {
    if !matches!(bytes.get(..6)?, b"GIF87a" | b"GIF89a") {
        return None;
    }
    let packed = *bytes.get(10)?;
    // Walk extensions preceding the first frame only. A later frame may introduce alpha.
    let palette = if packed & 0x80 != 0 {
        3 * (2_usize << (packed & 7))
    } else {
        0
    };
    let mut rest = bytes.get(13 + palette..).unwrap_or_default();
    let mut alpha = None;
    for _ in 0..256 {
        if rest.starts_with(b"\x21\xf9\x04") && rest.get(3).is_some_and(|b| b & 1 != 0) {
            alpha = Some(true);
            break;
        }
        if rest.first() != Some(&0x21) {
            break;
        }
        rest = rest.get(2..)?;
        let mut ended = false;
        for _ in 0..256 {
            let len = *rest.first()? as usize;
            rest = rest.get(1 + len..)?;
            if len == 0 {
                ended = true;
                break;
            }
        }
        if !ended {
            break;
        }
    }
    Header::new(
        u32::from(le16(bytes, 6)?),
        u32::from(le16(bytes, 8)?),
        Some(8),
        Some("Indexed"),
        alpha,
    )
}

fn ico(bytes: &[u8]) -> Option<Header> {
    if !bytes.starts_with(b"\0\0\x01\0") {
        return None;
    }
    let count = le16(bytes, 4)?;
    if !(1..=256).contains(&count) {
        return None;
    }
    let size = |v| if v == 0 { 256 } else { u32::from(v) };
    let entries = bytes.get(6..6 + 16 * count as usize)?;
    let best = entries
        .chunks_exact(16)
        .max_by_key(|entry| size(entry[0]) * size(entry[1]))?;
    Header::new(size(best[0]), size(best[1]), None, None, None)
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn le24(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(3)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]))
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}
