// 职责：实现 Rclone 原生 RCLONE_ENCRYPT_V0 配置封包。
// 输入：随机单次口令、内存 INI 或受认证的配置密文。
// 输出：兼容 Rclone 的 XSalsa20Poly1305 密文或可清零的明文。
use std::io::{self, ErrorKind};

use base64::{engine::general_purpose::STANDARD, Engine};
use crypto_secretbox::{
    aead::{Aead, KeyInit},
    XSalsa20Poly1305,
};
use rand::{rngs::OsRng, TryRngCore};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const MARK: &str = "RCLONE_ENCRYPT_V0:";

fn random<const N: usize>() -> io::Result<Zeroizing<[u8; N]>> {
    let mut bytes = Zeroizing::new([0; N]);
    OsRng
        .try_fill_bytes(bytes.as_mut())
        .map_err(io::Error::other)?;
    Ok(bytes)
}

pub(super) fn new_password() -> io::Result<Zeroizing<String>> {
    Ok(Zeroizing::new(STANDARD.encode(&*random::<32>()?)))
}

fn cipher(password: &str) -> XSalsa20Poly1305 {
    // Rclone fs/config/crypt.go; our generated password is already normalized ASCII.
    let mut hash = Sha256::new();
    hash.update(b"[");
    hash.update(password.as_bytes());
    hash.update(b"][rclone-config]");
    let key = Zeroizing::new(<[u8; 32]>::from(hash.finalize()));
    XSalsa20Poly1305::new((&*key).into())
}

fn invalid() -> io::Error {
    io::Error::new(
        ErrorKind::InvalidData,
        "invalid encrypted rclone configuration",
    )
}

pub(super) fn seal(ini: &[u8], password: &str) -> io::Result<Vec<u8>> {
    let nonce = random::<24>()?;
    let ciphertext = cipher(password)
        .encrypt((&*nonce).into(), ini)
        .map_err(|_| invalid())?;
    let mut bytes = nonce.to_vec();
    bytes.extend_from_slice(&ciphertext);
    Ok(format!("{MARK}\n{}", STANDARD.encode(bytes)).into_bytes())
}

pub(super) fn open(encoded: &[u8], password: &str) -> io::Result<Zeroizing<Vec<u8>>> {
    let text = std::str::from_utf8(encoded).map_err(|_| invalid())?;
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with(['#', ';']));
    if lines.next() != Some(MARK) {
        return Err(invalid());
    }
    let bytes = STANDARD
        .decode(lines.collect::<String>())
        .map_err(|_| invalid())?;
    if bytes.len() < 40 {
        return Err(invalid());
    }
    let nonce: &[u8; 24] = bytes[..24].try_into().map_err(|_| invalid())?;
    let decrypted = cipher(password)
        .decrypt(nonce.into(), &bytes[24..])
        .map_err(|_| invalid())?;
    Ok(Zeroizing::new(decrypted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rclone_envelope_authenticates_and_rejects_plaintext() {
        let password = new_password().unwrap();
        let ini = b"[test]\nclient_secret = mock-secret\n";
        let encrypted = seal(ini, &password).unwrap();
        assert!(!String::from_utf8_lossy(&encrypted).contains("mock-secret"));
        assert_eq!(open(&encrypted, &password).unwrap().as_slice(), ini);
        assert!(open(&encrypted, "wrong password").is_err());
        assert!(open(ini, &password).is_err());
    }
}
