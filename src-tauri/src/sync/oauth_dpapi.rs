// 职责：封装当前 Windows 用户的 DPAPI 加解密。
// 输入：有界字节和加密或解密方向。
// 输出：DPAPI 处理后的内容与脱敏错误，释放前清理系统缓冲。
use zeroize::Zeroizing;

use super::VaultError;
#[cfg(windows)]
use super::MAX_VAULT_SIZE;

#[cfg(windows)]
pub(super) fn dpapi(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use zeroize::Zeroize;

    let error = if protect {
        VaultError::Protect
    } else {
        VaultError::Unprotect
    };
    let mut input = Zeroizing::new(input.to_vec());
    let blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).map_err(|_| VaultError::Invalid)?,
        pbData: input.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input/output blobs have the required buffer lifetime. With no local-machine flag
    // the ciphertext is bound to the current user; no optional prompt or description is used.
    let success = unsafe {
        if protect {
            CryptProtectData(
                &blob,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if out.pbData.is_null() {
        return Err(error);
    }
    // SAFETY: DPAPI allocated the output buffer with LocalAlloc; copy then wipe and free it.
    let output = unsafe {
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let copied =
            (success != 0 && bytes.len() <= MAX_VAULT_SIZE).then(|| Zeroizing::new(bytes.to_vec()));
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        copied
    };
    output.ok_or(error)
}

#[cfg(not(windows))]
pub(super) fn dpapi(_input: &[u8], _protect: bool) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    Err(VaultError::Unsupported)
}
