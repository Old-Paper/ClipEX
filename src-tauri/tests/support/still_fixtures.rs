// 职责：离线构造真实 PSD/EXR 与超限/截断样本。
// 输入：测试独占的临时素材库目录。
// 输出：可供 Rust 回归及 WebView2 冒烟使用的六份二进制文件。
use std::{fs, path::Path};

pub const DIMENSIONS: (u32, u32) = (2200, 96);
pub const PSD: &str = "still.psd";
pub const EXR: &str = "still.exr";
pub const TRUNCATED_PSD: &str = "truncated.psd";
pub const TRUNCATED_EXR: &str = "truncated.exr";
pub const OVERSIZED_PSD: &str = "oversized.psd";
pub const OVERSIZED_EXR: &str = "oversized.exr";

fn psd_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend([0, 8, 0, 3]);
    // Color mode data, image resources, layer/mask data, raw compression.
    bytes.extend([0; 14]);
    bytes
}

pub fn write_fixtures(root: &Path) {
    let (width, height) = DIMENSIONS;
    let mut psd = psd_header(width, height);
    fs::write(root.join(TRUNCATED_PSD), &psd).unwrap();
    fs::write(root.join(OVERSIZED_PSD), psd_header(30_000, 30_000)).unwrap();
    let rgb = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    for channel in 0..3 {
        for _ in 0..height {
            psd.extend((0..width).map(|x| rgb[(4 * x / width) as usize][channel]));
        }
    }
    fs::write(root.join(PSD), psd).unwrap();
    exr::prelude::write_rgb_file(root.join(EXR), width as usize, height as usize, |x, _| {
        let v = [0.18f32, 4.0, f32::NAN, -1.0][4 * x / width as usize];
        (v, v, v)
    }).unwrap();
    let exr = fs::read(root.join(EXR)).unwrap();
    fs::write(root.join(TRUNCATED_EXR), &exr[..40]).unwrap();
    let mut oversized = exr[..exr.len().min(1024)].to_vec();
    for name in [b"dataWindow\0".as_slice(), b"displayWindow\0".as_slice()] {
        let start = oversized.windows(name.len()).position(|part| part == name).unwrap() + name.len();
        assert_eq!(&oversized[start..start + 10], b"box2i\0\x10\0\0\0");
        let max = 29_999i32.to_le_bytes();
        oversized[start + 18..start + 22].copy_from_slice(&max);
        oversized[start + 22..start + 26].copy_from_slice(&max);
    }
    fs::write(root.join(OVERSIZED_EXR), oversized).unwrap();
}
