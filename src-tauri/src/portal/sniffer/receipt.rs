// 职责：在控制器私域签署唯一下行回执，不向网页提供签名能力。
// 输入：Rust 产生的协议载荷、随控制器生成的 P-256 密钥和发送序号。
// 输出：浏览器可验证的固定宽度签名及其原始 UTF-8 消息。
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{rand::SystemRandom, signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING}};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use crate::{models::PortalDiagnostic, portal::diagnostics::issue};

pub(in crate::portal) struct Keys {
    pub uplink: String,
    key: EcdsaKeyPair,
    seq: AtomicU64,
}

impl Keys {
    pub fn new() -> Result<Self, PortalDiagnostic> {
        let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let rng = SystemRandom::new();
        let failure = || issue("sniffer_receipt", "key_generation", "无法安全初始化素材网回执。");
        let bytes = EcdsaKeyPair::generate_pkcs8(alg, &rng).map_err(|_| failure())?;
        let key = EcdsaKeyPair::from_pkcs8(alg, bytes.as_ref(), &rng).map_err(|_| failure())?;
        Ok(Self { uplink: uuid::Uuid::new_v4().to_string(), key, seq: AtomicU64::new(0) })
    }

    pub fn public(&self) -> String { STANDARD.encode(self.key.public_key().as_ref()) }

    pub fn seal(&self, payload: &Value) -> Option<String> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        if seq >= 1u64 << 53 { return None; }
        let body = json!({"channel":"clipex-host-receipt-v1","seq":seq,"payload":payload}).to_string();
        let signature = self.key.sign(&SystemRandom::new(), body.as_bytes()).ok()?;
        Some(format!("{}{}", STANDARD.encode(signature.as_ref()), body))
    }
}
