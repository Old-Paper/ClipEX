// 职责：把已校验的普通路径编码为 CF_HDROP 载荷（DROPFILES 头 + UTF-16LE 路径表，双 NUL 结尾）。
// 输入：剥离 `\\?\` 前缀后的盘符或 UNC 路径列表（validate::prepare_drag 的输出）。
// 输出：可原样拷入 HGLOBAL 的字节序列；纯函数，跨平台可测，不触碰 Win32。

use crate::models::IpcError;

/// `sizeof(DROPFILES)`: pFiles u32, POINT (2 × i32), fNC BOOL, fWide BOOL — packed, 20 bytes.
pub const DROPFILES_HEADER_LEN: usize = 20;

/// Layout: `DROPFILES { pFiles = 20, pt = (0,0), fNC = 0, fWide = 1 }`, then each path as
/// UTF-16LE followed by one NUL, then one extra NUL terminating the list.
pub fn encode_drop_files(paths: &[String]) -> Result<Vec<u8>, IpcError> {
    if paths.is_empty() {
        return Err(IpcError::new("drag_empty", "No file path to place on the drag payload."));
    }
    let units: usize = paths.iter().map(|p| p.encode_utf16().count() + 1).sum::<usize>() + 1;
    let mut out = Vec::with_capacity(DROPFILES_HEADER_LEN + units * 2);
    out.extend_from_slice(&(DROPFILES_HEADER_LEN as u32).to_le_bytes()); // pFiles
    out.extend_from_slice(&0i32.to_le_bytes()); // pt.x
    out.extend_from_slice(&0i32.to_le_bytes()); // pt.y
    out.extend_from_slice(&0i32.to_le_bytes()); // fNC: pt is in client coordinates (unused)
    out.extend_from_slice(&1i32.to_le_bytes()); // fWide: Unicode file names
    for path in paths {
        if path.is_empty() {
            return Err(IpcError::new("unsupported_path", "Empty path in drag payload."));
        }
        for unit in path.encode_utf16() {
            if unit == 0 {
                return Err(IpcError::new("unsupported_path", "Embedded NUL in drag payload."));
            }
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 0]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    fn utf16_tail(bytes: &[u8]) -> Vec<u16> {
        bytes[DROPFILES_HEADER_LEN..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect()
    }

    #[test]
    fn header_offsets_and_wide_flag() {
        let bytes = encode_drop_files(&[r"C:\a.mp4".to_owned()]).unwrap();
        assert_eq!(u32_at(&bytes, 0), DROPFILES_HEADER_LEN as u32, "pFiles");
        assert_eq!(u32_at(&bytes, 4), 0, "pt.x");
        assert_eq!(u32_at(&bytes, 8), 0, "pt.y");
        assert_eq!(u32_at(&bytes, 12), 0, "fNC");
        assert_eq!(u32_at(&bytes, 16), 1, "fWide");
    }

    #[test]
    fn single_path_ends_with_nul_and_list_nul() {
        let path = r"C:\Media\a.mp4";
        let bytes = encode_drop_files(&[path.to_owned()]).unwrap();
        let mut expected: Vec<u16> = path.encode_utf16().collect();
        expected.extend([0, 0]);
        assert_eq!(utf16_tail(&bytes), expected);
        assert_eq!(bytes.len(), DROPFILES_HEADER_LEN + expected.len() * 2);
        assert_eq!(&bytes[bytes.len() - 4..], &[0, 0, 0, 0]);
    }

    #[test]
    fn multiple_unicode_and_unc_paths_are_nul_separated() {
        let paths = [r"D:\素材\镜头 01.mov", r"\\nas\share\音频.wav", r"C:\😀.png"].map(str::to_owned);
        let bytes = encode_drop_files(&paths).unwrap();
        let tail = utf16_tail(&bytes);
        let mut expected = Vec::new();
        for path in &paths {
            expected.extend(path.encode_utf16());
            expected.push(0);
        }
        expected.push(0);
        assert_eq!(tail, expected);
        let split: Vec<String> = tail[..tail.len() - 2]
            .split(|unit| *unit == 0)
            .map(|chunk| String::from_utf16(chunk).unwrap())
            .collect();
        assert_eq!(split, paths.to_vec());
        assert_eq!(bytes.len() % 2, 0);
    }

    #[test]
    fn empty_list_empty_path_and_embedded_nul_are_rejected() {
        assert_eq!(encode_drop_files(&[]).unwrap_err().code, "drag_empty");
        for bad in ["", "C:\\a\0b.mp4"] {
            let err = encode_drop_files(&[r"C:\ok.mp4".to_owned(), bad.to_owned()]).unwrap_err();
            assert_eq!(err.code, "unsupported_path", "{bad:?}");
        }
    }
}
