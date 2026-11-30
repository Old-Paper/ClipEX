// 职责：生成、保护并常量时间校验本机 MCP 的随机 Bearer 令牌。
// 输入：Windows 当前用户 DPAPI、应用私有目录与 HTTP Authorization 值。
// 输出：原子 DPAPI 密文、内存令牌及脱敏尾号；不实现 Debug/Serialize。
use std::path::Path;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::{rngs::OsRng, TryRngCore};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use super::store;
use crate::models::IpcError;

const FILE: &str = "mcp_token.dpapi";
const MAX_BLOB: usize = 16 * 1024;

pub(super) struct Token(Zeroizing<String>);

impl Token {
    pub(super) fn load(data: &Path) -> Result<Option<Self>, IpcError> {
        let Some(blob) = store::read(data, FILE, MAX_BLOB)? else {
            return Ok(None);
        };
        let bytes = dpapi(&blob, false)?;
        if bytes.len() != 32 {
            return Err(error());
        }
        Ok(Some(Self(Zeroizing::new(
            URL_SAFE_NO_PAD.encode(bytes.as_slice()),
        ))))
    }

    pub(super) fn rotate(data: &Path) -> Result<Self, IpcError> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        OsRng.try_fill_bytes(bytes.as_mut()).map_err(|_| error())?;
        store::write(data, FILE, &dpapi(bytes.as_ref(), true)?)?;
        Ok(Self(Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes.as_ref()))))
    }

    pub(super) fn matches(&self, authorization: &str) -> bool {
        let Some((scheme, value)) = authorization.split_once(' ') else {
            return false;
        };
        scheme.eq_ignore_ascii_case("Bearer")
            && bool::from(self.0.as_bytes().ct_eq(value.as_bytes()))
    }

    pub(super) fn suffix(&self) -> String {
        self.0[self.0.len() - 4..].to_owned()
    }

    pub(super) fn clear(&self) -> &str {
        &self.0
    }
}

fn error() -> IpcError {
    IpcError::new(
        "mcp_token_store",
        "无法访问 Windows 当前用户的 MCP 令牌存储。",
    )
}

#[cfg(windows)]
fn dpapi(bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, IpcError> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    use zeroize::Zeroize;

    let mut input = Zeroizing::new(bytes.to_vec());
    let mut entropy = *b"Paper EX ClipEX MCP Bearer v1";
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_mut_ptr(),
    };
    let blob = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: all buffers live through the DPAPI call; no LOCAL_MACHINE flag.
    let success = unsafe {
        if protect {
            CryptProtectData(
                &blob,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if out.pbData.is_null() {
        return Err(error());
    }
    // SAFETY: the buffer was allocated by DPAPI and must be wiped and LocalFree'd.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result =
            (success != 0 && bytes.len() <= MAX_BLOB).then(|| Zeroizing::new(bytes.to_vec()));
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        result.ok_or_else(error)
    }
}

#[cfg(not(windows))]
fn dpapi(_: &[u8], _: bool) -> Result<Zeroizing<Vec<u8>>, IpcError> {
    Err(error())
}
