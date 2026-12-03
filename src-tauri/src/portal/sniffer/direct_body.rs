// 职责：在发布前限量读取文件头与容器，拒绝伪装媒体和类别冲突。
// 输入：私有暂存文件及经过 MIME 映射的扩展名。
// 输出：符合期望媒体头／容器的判断，不解码网络内容。
use std::io::{Read, Seek, SeekFrom};

#[path = "direct_body_iso.rs"]
mod iso;
#[path = "direct_body_mp3.rs"]
mod mp3;
#[cfg(test)]
#[path = "direct_body_tests.rs"]
mod tests;

const HEADER: u64 = 4096;

pub(super) fn valid(mut file: impl Read + Seek, ext: &str) -> bool {
    let Ok(len) = file.seek(SeekFrom::End(0)) else {
        return false;
    };
    let Some(head) = read_at(&mut file, 0, len.min(HEADER) as usize) else {
        return false;
    };
    let b = &head[..];
    match ext {
        ".jpg" => b.len() >= 12 && b.starts_with(b"\xff\xd8\xff"),
        ".png" => {
            b.len() >= 33
                && b.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                && b[16..20] != [0; 4]
                && b[20..24] != [0; 4]
        }
        ".gif" => {
            b.len() >= 14
                && (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a"))
                && b[6..8] != [0; 2]
                && b[8..10] != [0; 2]
        }
        ".webp" => {
            riff(b, len, b"WEBP") && matches!(b.get(12..16), Some(b"VP8 " | b"VP8L" | b"VP8X"))
        }
        ".bmp" => {
            b.len() >= 26
                && b.starts_with(b"BM")
                && le32(&b[10..14]).is_some_and(|n| (26..len).contains(&n))
        }
        ".tiff" => b.len() >= 12 && (b.starts_with(b"II*\0") || b.starts_with(b"MM\0*")),
        ".psd" => b.len() >= 26 && b.starts_with(b"8BPS\0\x01\0\0\0\0\0\0"),
        ".exr" => b.len() >= 16 && b.starts_with(b"\x76\x2f\x31\x01"),
        ".mp3" => mp3::mp3(&mut file, b, len),
        ".wav" => {
            riff(b, len, b"WAVE")
                && matches!(b.get(12..16), Some(b"fmt " | b"JUNK" | b"bext" | b"LIST"))
        }
        ".aiff" => {
            b.len() >= 24
                && b.starts_with(b"FORM")
                && matches!(b.get(8..12), Some(b"AIFF" | b"AIFC"))
        }
        ".flac" => {
            b.len() >= 42 && b.starts_with(b"fLaC") && b[4] & 0x7f == 0 && b[5..8] == [0, 0, 34]
        }
        ".aac" => b.len() >= 8 && b[0] == 0xff && b[1] & 0xf6 == 0xf0,
        ".ogg" | ".opus" => b.len() >= 36 && b.starts_with(b"OggS\0\x02") && ogg_audio(b, ext),
        ".mkv" | ".webm" => {
            b.len() >= 20
                && b.starts_with(b"\x1a\x45\xdf\xa3")
                && b[..b.len().min(128)]
                    .windows(if ext == ".webm" { 7 } else { 11 })
                    .any(|p| matches!(p, b"\x42\x82\x84webm" | b"\x42\x82\x88matroska"))
        }
        ".avi" => riff(b, len, b"AVI ") && b.get(12..16) == Some(b"LIST"),
        ".wmv" | ".wma" => {
            b.len() >= 30
                && b.starts_with(
                    b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\x00\xaa\x00\x62\xce\x6c",
                )
        }
        ".ts" => {
            b.len() >= 564
                && [0, 188, 376]
                    .iter()
                    .all(|&i| b[i] == 0x47 && b[i + 3] & 0x30 != 0)
        }
        ".mpeg" => {
            b.len() >= 16 && (b.starts_with(b"\0\0\x01\xba") || b.starts_with(b"\0\0\x01\xb3"))
        }
        ".flv" => b.len() >= 16 && b.starts_with(b"FLV\x01") && b[4] & 1 != 0,
        ".mxf" => {
            b.len() >= 32 && b.starts_with(b"\x06\x0e\x2b\x34\x02\x05\x01\x01\x0d\x01\x02\x01")
        }
        ".mp4" | ".m4a" | ".m4v" | ".mov" | ".3gp" | ".avif" | ".heic" | ".heif" => {
            iso::iso(&mut file, b, len, ext)
        }
        _ => false,
    }
}

fn read_at(input: &mut (impl Read + Seek), pos: u64, n: usize) -> Option<Vec<u8>> {
    input.seek(SeekFrom::Start(pos)).ok()?;
    let mut out = vec![0; n];
    input.read_exact(&mut out).ok()?;
    Some(out)
}

fn le32(b: &[u8]) -> Option<u64> {
    Some(u32::from_le_bytes(b.try_into().ok()?).into())
}
fn be32(b: &[u8]) -> Option<u64> {
    Some(u32::from_be_bytes(b.try_into().ok()?).into())
}

fn riff(b: &[u8], len: u64, brand: &[u8; 4]) -> bool {
    b.len() >= 20
        && b.starts_with(b"RIFF")
        && b.get(8..12) == Some(brand)
        && le32(&b[4..8]).is_some_and(|n| (12..=len - 8).contains(&n))
}

fn ogg_audio(b: &[u8], ext: &str) -> bool {
    let packet = b.get(27 + usize::from(b[26])..).unwrap_or_default();
    packet.starts_with(b"OpusHead")
        || ext == ".ogg"
            && (packet.starts_with(b"\x01vorbis")
                || packet.starts_with(b"\x7fFLAC")
                || packet.starts_with(b"Speex   "))
}
