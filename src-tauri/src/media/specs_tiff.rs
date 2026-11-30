// 职责：解析 TIFF 第一图页有限 IFD 字段。
// 输入：已限长的 TIFF 文件前缀。
// 输出：尺寸和可证实的颜色/透明度声明，不跟踪像素块。
use super::Header;

pub(super) fn inspect(bytes: &[u8]) -> Option<Header> {
    let endian = match bytes.get(..4)? {
        b"II\x2a\0" => Endian::Little,
        b"MM\0\x2a" => Endian::Big,
        _ => return None,
    };
    let offset = endian.long(bytes, 4)? as usize;
    let count = endian.word(bytes, offset)? as usize;
    if !(1..=256).contains(&count) {
        return None;
    }
    let start = offset.checked_add(2)?;
    let ifd = bytes.get(start..start.checked_add(count * 12)?)?;
    let mut width = None;
    let mut height = None;
    let mut bits = None;
    let mut color = None;
    let mut alpha = false;
    for entry in ifd.chunks_exact(12) {
        let tag = endian.word(entry, 0)?;
        if !matches!(tag, 256 | 257 | 258 | 262 | 338) {
            continue;
        }
        let unit = match endian.word(entry, 2)? {
            3 => 2,
            4 => 4,
            _ => continue,
        };
        let n = endian.long(entry, 4)? as usize;
        if !(1..=32).contains(&n) {
            continue;
        }
        let data = if unit * n <= 4 {
            &entry[8..]
        } else {
            let at = endian.long(entry, 8)? as usize;
            bytes.get(at..at.checked_add(n * unit)?)?
        };
        let value = |i| {
            if unit == 2 {
                endian.word(data, i * unit).map(u32::from)
            } else {
                endian.long(data, i * unit)
            }
        };
        match tag {
            256 => width = value(0),
            257 => height = value(0),
            258 => {
                let depth = value(0)?;
                if (1..=64).contains(&depth) && (1..n).all(|i| value(i) == Some(depth)) {
                    bits = Some(depth as u8);
                }
            }
            262 => {
                color = match value(0)? {
                    0 | 1 => Some("Grayscale"),
                    2 => Some("RGB"),
                    3 => Some("Indexed"),
                    4 => Some("Mask"),
                    5 => Some("Separated"),
                    6 => Some("YCbCr"),
                    8 | 9 => Some("Lab"),
                    _ => None,
                }
            }
            338 => alpha |= (0..n).any(|i| matches!(value(i), Some(1 | 2))),
            _ => unreachable!(),
        }
    }
    Header::new(width?, height?, bits, color, Some(alpha))
}

enum Endian {
    Little,
    Big,
}

impl Endian {
    fn word(&self, bytes: &[u8], at: usize) -> Option<u16> {
        let raw = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(match self {
            Self::Little => u16::from_le_bytes(raw),
            Self::Big => u16::from_be_bytes(raw),
        })
    }

    fn long(&self, bytes: &[u8], at: usize) -> Option<u32> {
        let raw = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(match self {
            Self::Little => u32::from_le_bytes(raw),
            Self::Big => u32::from_be_bytes(raw),
        })
    }
}
