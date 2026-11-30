// 职责：读取 JSON 值且拒绝数据对象中的重复键。
// 输入：启用 round-trip 浮点解析的 serde JSON 解码器。
// 输出：类型不变、无歧义成员名的 serde_json::Value。
use std::fmt;

use serde::de::{Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{value::RawValue, Map, Number, Value};

pub(super) struct SnapshotJson<'a> {
    pub core: Value,
    pub orders: Option<&'a RawValue>,
    pub rights: Option<&'a RawValue>,
}

impl<'de> Deserialize<'de> for SnapshotJson<'de> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct SnapshotVisitor;
        impl<'de> Visitor<'de> for SnapshotVisitor {
            type Value = SnapshotJson<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("snapshot JSON object without duplicate keys")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut input: M) -> Result<Self::Value, M::Error> {
                let mut map = Map::new();
                let mut orders = None;
                let mut rights = None;
                let mut seen_rights = false;
                while let Some(key) = input.next_key::<String>()? {
                    if key == "folder_orders" {
                        if orders.is_some() {
                            return Err(M::Error::custom("duplicate folder_orders"));
                        }
                        orders = Some(input.next_value::<&RawValue>()?);
                    } else if key == "asset_rights" {
                        // Treat a duplicated extension as malformed without rejecting core records.
                        let raw = input.next_value::<&RawValue>()?;
                        rights = if seen_rights { None } else { Some(raw) };
                        seen_rights = true;
                    } else if map
                        .insert(key, input.next_value::<StrictJson>()?.0)
                        .is_some()
                    {
                        return Err(M::Error::custom("duplicate JSON object key"));
                    }
                }
                Ok(SnapshotJson {
                    core: Value::Object(map),
                    orders,
                    rights,
                })
            }
        }
        decoder.deserialize_map(SnapshotVisitor)
    }
}

pub(super) struct StrictJson(pub Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        decoder.deserialize_any(JsonVisitor).map(Self)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without duplicate object keys")
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("non-finite number"))
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut input: S) -> Result<Value, S::Error> {
        let mut values = Vec::new();
        while let Some(StrictJson(value)) = input.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<M: MapAccess<'de>>(self, mut input: M) -> Result<Value, M::Error> {
        let mut result = Map::new();
        while let Some((key, StrictJson(value))) = input.next_entry::<String, StrictJson>()? {
            if result.insert(key, value).is_some() {
                return Err(M::Error::custom("duplicate JSON object key"));
            }
        }
        Ok(Value::Object(result))
    }
}
