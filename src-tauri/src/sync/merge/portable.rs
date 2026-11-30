// 职责：校验便携扩展并在合并时保留不可携带的本机扩展。
// 输入：对象形式的 extra_json 与扩展命名空间。
// 输出：通过隐私和大小检查的对象，或本机数据与便携对象的合并。
use serde_json::{Map, Value};

use super::{json::StrictJson, MergeError};

const MAX_EXTRA_BYTES: usize = 64 * 1024;
pub(super) const MAX_SAFE_INT: i64 = (1 << 53) - 1;

type Object = Map<String, Value>;

pub(super) fn parse(text: &str) -> Result<Object, MergeError> {
    let StrictJson(Value::Object(map)) = serde_json::from_str(text)? else {
        return Err(MergeError::Invalid("extra_json must be an object"));
    };
    Ok(map)
}

pub(super) fn from_local(text: &str) -> Result<Object, MergeError> {
    let mut map = parse(text)?;
    map.retain(|key, _| namespace(key));
    validate(&map)?;
    Ok(map)
}

pub(super) fn retain_local(current: &str, new: &str) -> Result<String, MergeError> {
    let mut merged = parse(current)?;
    merged.retain(|key, _| !namespace(key));
    merged.extend(parse(new)?);
    Ok(serde_json::to_string(&merged)?)
}

fn namespace(key: &str) -> bool {
    key.strip_prefix("x-").is_some_and(|key| !key.is_empty())
}

pub(super) fn validate(map: &Object) -> Result<(), MergeError> {
    if serde_json::to_vec(map)?.len() > MAX_EXTRA_BYTES {
        return Err(MergeError::Invalid("extra_json exceeds 64 KiB"));
    }
    if !map.keys().all(|key| namespace(key)) || !object_is_safe(map, 0) {
        return Err(MergeError::Invalid("unsafe/non-portable extra_json"));
    }
    Ok(())
}

fn object_is_safe(map: &Object, depth: usize) -> bool {
    map.iter().all(|(key, value)| {
        let key = key.to_ascii_lowercase();
        !key.chars().any(char::is_control)
            && !looks_absolute(&key)
            && !key.split(['-', '_', '.', '/', '\\']).any(|word| {
                matches!(
                    word,
                    "path" | "token" | "password" | "credentials" | "secret" | "cache"
                )
            })
            && value_is_safe(value, depth + 1)
    })
}

fn value_is_safe(value: &Value, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match value {
        Value::Object(map) => object_is_safe(map, depth),
        Value::Array(values) => values.iter().all(|value| value_is_safe(value, depth + 1)),
        Value::String(value) => !looks_absolute(value.trim()),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                (-MAX_SAFE_INT..=MAX_SAFE_INT).contains(&i)
            } else if let Some(i) = n.as_u64() {
                i <= MAX_SAFE_INT as u64
            } else {
                n.as_f64().is_some_and(f64::is_finite)
            }
        }
        Value::Null | Value::Bool(_) => true,
    }
}

fn looks_absolute(value: &str) -> bool {
    let bytes = value.as_bytes();
    value.starts_with(['/', '\\'])
        || value.to_ascii_lowercase().starts_with("file:")
        || matches!(bytes, [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}
