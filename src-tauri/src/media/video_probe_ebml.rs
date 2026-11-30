// 职责：辨别共享 FFprobe demuxer 报告的 Matroska 与 WebM。
// 输入：已验证的本地媒体路径，只读前 4096 字节。
// 输出：受限 EBML 文档类型，或无法识别。
use std::{fs::File, io::Read, path::Path};

pub(super) fn ebml_type(path: &Path) -> Option<&'static str> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(4096)
        .read_to_end(&mut bytes)
        .ok()?;
    let bytes = bytes.strip_prefix(&[0x1a, 0x45, 0xdf, 0xa3])?;
    let (size, width) = vint(bytes, false, 8)?;
    let mut body = bytes.get(width..width.checked_add(size)?)?;
    while !body.is_empty() {
        let (id, width) = vint(body, true, 4)?;
        body = body.get(width..)?;
        let (size, width) = vint(body, false, 8)?;
        let end = width.checked_add(size)?;
        let content = body.get(width..end)?;
        if id == 0x4282 {
            return match content {
                b"matroska" => Some("mkv"),
                b"webm" => Some("webm"),
                _ => None,
            };
        }
        body = body.get(end..)?;
    }
    None
}

fn vint(bytes: &[u8], id: bool, max_width: usize) -> Option<(usize, usize)> {
    let first = *bytes.first()?;
    let width = first.leading_zeros() as usize + 1;
    if width > max_width {
        return None;
    }
    let marker = 0x80 >> (width - 1);
    let mut value = usize::from(if id { first } else { first & !marker });
    for byte in bytes.get(1..width)? {
        value = value.checked_mul(256)?.checked_add(usize::from(*byte))?;
    }
    Some((value, width))
}
