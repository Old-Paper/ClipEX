// 职责：拖出前的请求与路径校验：数量/格式/去重、在线路径复用解析、剥离 `\\?\` 前缀并二次复验。
// 输入：前端 UUID 列表、AppDb::resolve_asset_path（含根漂移、私有重叠、重解析点与文件存在检查）。
// 输出：可直接写入 CF_HDROP 的普通盘符/UNC 路径；任一项失败即返回结构化 IpcError，不发起拖拽。
use std::collections::HashSet;
use std::path::Path;

use crate::db::AppDb;
use crate::identity::validate_uuid;
use crate::models::IpcError;

/// Upper bound for one drag gesture (future multi-select into Premiere Pro).
pub const MAX_DRAG_ITEMS: usize = 200;

/// Reject empty, oversized or malformed requests; keep the first occurrence of duplicates.
pub fn normalize_ids(ids: &[String]) -> Result<Vec<String>, IpcError> {
    if ids.is_empty() {
        return Err(IpcError::new("drag_empty", "No asset was selected for dragging."));
    }
    if ids.len() > MAX_DRAG_ITEMS {
        return Err(IpcError::new(
            "drag_too_many",
            format!("At most {MAX_DRAG_ITEMS} assets can be dragged at once."),
        ));
    }
    let mut seen = HashSet::with_capacity(ids.len());
    let mut unique = Vec::with_capacity(ids.len());
    for id in ids {
        validate_uuid(id)?;
        if seen.insert(id.as_str()) {
            unique.push(id.clone());
        }
    }
    Ok(unique)
}

/// Resolve every asset through the same verified online-path logic as previews, then convert it
/// to the spelling other applications understand. Nothing is returned unless all items pass.
pub fn prepare_drag(db: &AppDb, data_dir: &Path, ids: &[String]) -> Result<Vec<String>, IpcError> {
    let ids = normalize_ids(ids)?;
    let mut paths = Vec::with_capacity(ids.len());
    for id in &ids {
        let info = db
            .resolve_asset_path(id, data_dir)
            .map_err(|err| per_asset(id, err))?;
        let plain = shell_path_text(&info.abs_path).map_err(|err| per_asset(id, err))?;
        recheck(Path::new(&info.abs_path), &plain).map_err(|err| per_asset(id, err))?;
        paths.push(plain);
    }
    Ok(paths)
}

/// Strip the `\\?\` verbatim prefix produced by canonicalisation:
/// `\\?\C:\x` -> `C:\x`, `\\?\UNC\server\share\x` -> `\\server\share\x`.
/// Volume-GUID, GLOBALROOT and `\\.\` device spellings are refused because drop targets
/// such as Premiere Pro cannot open them.
pub fn shell_path_text(path: &str) -> Result<String, IpcError> {
    if path.contains('\0') || (cfg!(windows) && path.contains('/')) {
        return Err(unsupported());
    }
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return unc_tail(rest).map(|tail| format!(r"\\{tail}"));
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        return if is_drive_absolute(rest) { Ok(rest.to_owned()) } else { Err(unsupported()) };
    }
    if path.starts_with(r"\\.\") {
        return Err(unsupported());
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        return unc_tail(rest).map(|tail| format!(r"\\{tail}"));
    }
    if is_drive_absolute(path) || (cfg!(not(windows)) && path.starts_with('/')) {
        return Ok(path.to_owned());
    }
    Err(unsupported())
}

/// `server\share\...` with non-empty server and share segments.
fn unc_tail(rest: &str) -> Result<&str, IpcError> {
    let mut parts = rest.splitn(3, '\\');
    let server = parts.next().unwrap_or_default();
    let share = parts.next().unwrap_or_default();
    if server.is_empty() || share.is_empty() || server == "?" || server == "." {
        return Err(unsupported());
    }
    Ok(rest)
}

fn is_drive_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

/// Without the verbatim prefix Win32 normalisation applies again (trailing dots/spaces, DOS
/// device names). Re-resolve the plain spelling and require it to reach the exact same file.
fn recheck(verified: &Path, plain: &str) -> Result<(), IpcError> {
    let again = std::fs::canonicalize(plain).map_err(|err| {
        IpcError::new("path_mismatch", format!("The plain path could not be re-resolved: {err}"))
    })?;
    if again != verified {
        return Err(IpcError::new(
            "path_mismatch",
            "The plain path resolves to a different file than the verified one.",
        ));
    }
    if plain.encode_utf16().any(|unit| unit == 0) {
        return Err(unsupported());
    }
    Ok(())
}

fn unsupported() -> IpcError {
    IpcError::new(
        "unsupported_path",
        "The file path cannot be handed to other applications.",
    )
}

/// Preserve the drag error contract for missing paths and other file I/O failures,
/// and name the offending asset so the UI can explain which item blocked the drag.
fn per_asset(id: &str, err: IpcError) -> IpcError {
    let code = match err.code.as_str() {
        "io_error" | "path_not_found" => "asset_unavailable".to_owned(),
        _ => err.code,
    };
    IpcError {
        code,
        message: format!("Asset {id}: {}", err.message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaa-1111-4111-8111-11111111111f";
    const B: &str = "bbbbbbbb-2222-4222-8222-22222222222e";

    #[test]
    fn verbatim_drive_and_unc_prefixes_are_stripped_exactly() {
        for (raw, expected) in [
            (r"\\?\C:\Media\a.mp4", r"C:\Media\a.mp4"),
            (r"\\?\d:\素材\镜头 01.mov", r"d:\素材\镜头 01.mov"),
            (r"\\?\UNC\server\share\clips\a.mp4", r"\\server\share\clips\a.mp4"),
            (r"\\?\UNC\nas.local\媒体\b.wav", r"\\nas.local\媒体\b.wav"),
            (r"C:\Media\a.mp4", r"C:\Media\a.mp4"),
            (r"\\server\share\a.mp4", r"\\server\share\a.mp4"),
        ] {
            assert_eq!(shell_path_text(raw).unwrap(), expected, "{raw}");
        }
    }

    #[test]
    fn device_volume_and_malformed_spellings_are_refused() {
        for raw in [
            r"\\?\Volume{0b1c2d3e-0000-0000-0000-000000000000}\a.mp4",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\a.mp4",
            r"\\.\COM1",
            r"\\?\UNC\server",
            r"\\?\UNC\\share\a.mp4",
            r"\\?\C:",
            r"C:relative.mp4",
            r"\rooted\a.mp4",
            "C:\\a\0b.mp4",
            "C:/Media/a.mp4",
            "",
        ] {
            let err = shell_path_text(raw).unwrap_err();
            assert_eq!(err.code, "unsupported_path", "{raw:?}");
        }
    }

    #[test]
    fn ids_are_bounded_validated_and_deduplicated_in_order() {
        assert_eq!(normalize_ids(&[]).unwrap_err().code, "drag_empty");
        let many = vec![A.to_owned(); MAX_DRAG_ITEMS + 1];
        assert_eq!(normalize_ids(&many).unwrap_err().code, "drag_too_many");
        let full = vec![A.to_owned(); MAX_DRAG_ITEMS];
        assert_eq!(normalize_ids(&full).unwrap(), vec![A.to_owned()]);
        let ids = [B, A, B, A, B].map(str::to_owned);
        assert_eq!(normalize_ids(&ids).unwrap(), vec![B.to_owned(), A.to_owned()]);
        for bad in ["not-a-uuid", "", "../../x", &A.to_uppercase()] {
            let err = normalize_ids(&[A.to_owned(), bad.to_owned()]).unwrap_err();
            assert_eq!(err.code, "invalid_id", "{bad:?}");
        }
    }
}
