// 职责：仅在应用私有目录管理当前 Windows 用户的 AI API 密钥。
// 输入：私有应用数据目录与有界敏感字符串；不接触普通设置或数据库。
// 输出：原子保存的 DPAPI 密文、可清零的进程内密钥或固定错误。
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::transport::Failure;
use crate::media::paths::is_reparse_point;

const MAX_KEY: usize = 1024;
const MAX_BLOB: usize = 16 * 1024;
const FILENAME: &str = "ai_provider_key.dpapi";

pub(crate) fn validate_key(key: &str) -> Result<(), Failure> {
    if key.is_empty() || key.len() > MAX_KEY || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Failure::new("ai_key_invalid", "AI 密钥为空或格式无效。"));
    }
    Ok(())
}

pub(crate) fn save(app_data: &Path, key: Zeroizing<String>) -> Result<(), Failure> {
    validate_key(&key)?;
    let (path, _) = location(app_data)?;
    let blob = dpapi(key.as_bytes(), true)?;
    let parent = path.parent().ok_or_else(error)?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ai_key_")
        .tempfile_in(parent)
        .map_err(|_| error())?;
    tmp.write_all(&blob).map_err(|_| error())?;
    tmp.as_file().sync_all().map_err(|_| error())?;
    tmp.persist(path).map_err(|_| error())?;
    Ok(())
}

pub(crate) fn load(app_data: &Path) -> Result<Option<Zeroizing<String>>, Failure> {
    let (path, meta) = location(app_data)?;
    let Some(meta) = meta else { return Ok(None) };
    if meta.len() > MAX_BLOB as u64 {
        return Err(error());
    }
    let file = open_plain(&path)?;
    let mut encrypted = Zeroizing::new(Vec::new());
    file.take(MAX_BLOB as u64 + 1)
        .read_to_end(&mut encrypted)
        .map_err(|_| error())?;
    if encrypted.is_empty() || encrypted.len() > MAX_BLOB {
        return Err(error());
    }
    let clear = dpapi(&encrypted, false)?;
    let key = std::str::from_utf8(&clear).map_err(|_| error())?;
    validate_key(key).map_err(|_| error())?;
    Ok(Some(Zeroizing::new(key.to_owned())))
}

#[cfg(all(test, windows))]
fn present(app_data: &Path) -> Result<bool, Failure> {
    Ok(location(app_data)?.1.is_some())
}

pub(crate) fn clear(app_data: &Path) -> Result<(), Failure> {
    let (path, meta) = location(app_data)?;
    if meta.is_some() {
        match fs::remove_file(path) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => return Err(error()),
        }
    }
    Ok(())
}

fn location(app_data: &Path) -> Result<(PathBuf, Option<Metadata>), Failure> {
    if !app_data.is_absolute() {
        return Err(error());
    }
    let meta = fs::symlink_metadata(app_data).map_err(|_| error())?;
    if !meta.is_dir() || is_reparse_point(&meta) {
        return Err(error());
    }
    let path = app_data.join(FILENAME);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && !is_reparse_point(&meta) => Ok((path, Some(meta))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((path, None)),
        _ => Err(error()),
    }
}

fn open_plain(path: &Path) -> Result<File, Failure> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let open = options.open(path).map_err(|_| error())?;
    let meta = open.metadata().map_err(|_| error())?;
    if !meta.is_file() || is_reparse_point(&meta) {
        return Err(error());
    }
    Ok(open)
}

fn error() -> Failure {
    Failure::new(
        "ai_key_store",
        "无法访问本机的 AI 密钥存储；请重新保存密钥。",
    )
}

#[cfg(windows)]
fn dpapi(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, Failure> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use zeroize::Zeroize;

    let mut input = Zeroizing::new(input.to_vec());
    let blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).map_err(|_| error())?,
        pbData: input.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: both blobs remain alive for the call. No machine flag means current-user DPAPI.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &blob,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if output.pbData.is_null() {
        return Err(error());
    }
    // SAFETY: DPAPI output is a LocalAlloc buffer of cbData bytes. Wipe it before LocalFree.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copied = (ok != 0 && bytes.len() <= MAX_BLOB).then(|| Zeroizing::new(bytes.to_vec()));
        bytes.zeroize();
        LocalFree(output.pbData.cast());
        copied.ok_or_else(error)
    }
}

#[cfg(not(windows))]
fn dpapi(_input: &[u8], _protect: bool) -> Result<Zeroizing<Vec<u8>>, Failure> {
    Err(Failure::new(
        "ai_key_store",
        "当前平台不支持 Windows DPAPI 密钥存储。",
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn current_user_round_trip_is_separate_and_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let phrase = "test-synthetic-key-for-round-trip";
        assert!(!present(dir.path()).unwrap());
        save(dir.path(), Zeroizing::new(phrase.into())).unwrap();
        let bytes = fs::read(dir.path().join(FILENAME)).unwrap();
        assert!(!bytes.windows(phrase.len()).any(|w| w == phrase.as_bytes()));
        assert_eq!(load(dir.path()).unwrap().unwrap().as_str(), phrase);
        clear(dir.path()).unwrap();
        assert!(!present(dir.path()).unwrap());
    }
}
