// 职责：解析 HLS 逗号分隔的属性列表。
// 输入：不可信指令中冒号后的属性文本。
// 输出：有限、无重名且保留原值的属性项。
use crate::models::IpcError;

use super::invalid;

pub(super) fn attr<'a>(attrs: &[(&'a str, &'a str)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find_map(|(key, value)| (*key == name).then_some(*value))
}

pub(super) fn attrs(mut input: &str) -> Result<Vec<(&str, &str)>, IpcError> {
    let mut attrs = Vec::new();
    while !input.is_empty() {
        let (name, raw) = input.split_once('=').ok_or_else(invalid)?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
            || attrs.len() >= 48
            || attr(&attrs, name).is_some()
        {
            return Err(invalid());
        }
        let (value, rest) = if let Some(quoted) = raw.strip_prefix('"') {
            quoted.split_once('"').ok_or_else(invalid)?
        } else {
            let end = raw.find(',').unwrap_or(raw.len());
            raw.split_at(end)
        };
        if value.is_empty() {
            return Err(invalid());
        }
        attrs.push((name, value));
        if rest.is_empty() {
            break;
        }
        input = rest
            .strip_prefix(',')
            .filter(|s| !s.is_empty())
            .ok_or_else(invalid)?;
    }
    Ok(attrs)
}
