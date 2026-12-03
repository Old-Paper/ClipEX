// 职责：回归真实媒体结构和伪装体的有界验证。
// 输入：合成 WAV、MP3 和 ISO BMFF 结构，无本机文件或网络。
// 输出：文件头、类型冲突、短体及非法容器尺寸的裁决。
use std::io::Cursor;

use super::*;

fn box_bytes(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = ((data.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out
}

fn mp4(handler: &[u8]) -> Vec<u8> {
    let mut out = box_bytes(b"ftyp", b"isom\0\0\0\0");
    out.extend(box_bytes(b"mdat", &[0x5a; 5000]));
    let mut meta = vec![0; 8];
    meta.extend_from_slice(handler);
    let handler = box_bytes(b"hdlr", &meta);
    let media = box_bytes(b"mdia", &handler);
    let track = box_bytes(b"trak", &media);
    out.extend(box_bytes(b"moov", &track));
    out
}

#[test]
fn verifies_iso_track_kind_even_when_media_precedes_metadata() {
    let audio = mp4(b"soun");
    assert!(valid(Cursor::new(&audio), ".m4a"));
    assert!(!valid(Cursor::new(&audio), ".mp4"));
    let video = mp4(b"vide");
    assert!(valid(Cursor::new(&video), ".mp4"));
    assert!(!valid(Cursor::new(&video), ".m4a"));
    assert!(!valid(Cursor::new(&video[..video.len() - 5]), ".mp4"));
}

#[test]
fn rejects_html_executable_and_header_only_spoofs() {
    for data in [
        b"<html>login</html>".as_slice(),
        b"MZ\0\0\0\0\0\0",
        b"ID3\x04\0\0\0\0\0\0",
    ] {
        for ext in [".jpg", ".png", ".mp4", ".mp3", ".wav", ".m4a"] {
            assert!(!valid(Cursor::new(data), ext));
        }
    }
    assert!(!valid(Cursor::new(b"\0\0\0\x10ftypisom\0\0\0\0"), ".mp4"));
}
