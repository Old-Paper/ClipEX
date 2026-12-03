// 职责：验证 MP3 标签范围与至少两个完整的连续帧。
// 输入：暂存文件的长度、头部与可定位读取句柄。
// 输出：有界 MP3 帧参数及一致性判断。
use super::{read_at, Read, Seek};

pub(super) fn mp3(file: &mut (impl Read + Seek), b: &[u8], len: u64) -> bool {
    let offset = if b.starts_with(b"ID3") {
        let Some(tag) = b.get(3..10) else {
            return false;
        };
        if !(2..=4).contains(&tag[0]) || tag[3..].iter().any(|v| *v > 127) {
            return false;
        }
        let size = tag[3..].iter().fold(0u64, |n, v| (n << 7) + u64::from(*v));
        10 + size
            + if tag[0] == 4 && tag[2] & 0x10 != 0 {
                10
            } else {
                0
            }
    } else {
        0
    };
    if offset > 16 * 1024 * 1024 || offset + 4 > len {
        return false;
    }
    let Some(frame) = read_at(file, offset, 4).and_then(|b| mpeg_frame(&b)) else {
        return false;
    };
    read_at(file, offset + frame, 4)
        .and_then(|b| mpeg_frame(&b))
        .is_some_and(|next| offset + frame + next <= len)
}

fn mpeg_frame(b: &[u8]) -> Option<u64> {
    let ver = (b[1] >> 3) & 3;
    let rate = (b[2] >> 2) & 3;
    let bitrate = usize::from(b[2] >> 4);
    if b[0] != 0xff || b[1] & 0xe6 != 0xe2 || ver == 1 || rate == 3 || !(1..15).contains(&bitrate) {
        return None;
    }
    let br = if ver == 3 {
        [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ]
    } else {
        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
    };
    let hz = [44100, 48000, 32000][usize::from(rate)]
        / if ver == 3 {
            1
        } else if ver == 2 {
            2
        } else {
            4
        };
    Some(
        (if ver == 3 { 144000 } else { 72000 }) * br[bitrate - 1] / hz + u64::from((b[2] >> 1) & 1),
    )
}
