// 职责：IPC 与快照中 i64 字段的十进制字符串编解码，避免 TS number 舍入。
// 输入：Rust i64（范围 0..=i64::MAX）或 JSON 十进制字符串。
// 输出：serde `with` 模块 `size_string`；不负责业务范围以外的校验。
use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

/// `#[serde(with = "crate::serde_ext::size_string")]`：非负 i64 ↔ `"1024"`。
pub mod size_string {
    use super::*;

    pub fn serialize<S: Serializer>(value: &i64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        let raw = String::deserialize(d)?;
        let ok_shape = !raw.is_empty()
            && raw.bytes().all(|b| b.is_ascii_digit())
            && (raw == "0" || !raw.starts_with('0'));
        if !ok_shape {
            return Err(D::Error::custom("size must be a canonical decimal string"));
        }
        raw.parse::<i64>()
            .map_err(|_| D::Error::custom("size out of range 0..=i64::MAX"))
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct W {
        #[serde(with = "super::size_string")]
        v: i64,
    }

    #[test]
    fn round_trip_and_reject() {
        let json = serde_json::to_string(&W { v: 1024 }).unwrap();
        assert_eq!(json, r#"{"v":"1024"}"#);
        assert_eq!(serde_json::from_str::<W>(&json).unwrap(), W { v: 1024 });
        for bad in [r#"{"v":"-1"}"#, r#"{"v":"01"}"#, r#"{"v":1}"#, r#"{"v":"9223372036854775808"}"#] {
            assert!(serde_json::from_str::<W>(bad).is_err(), "{bad}");
        }
    }
}
