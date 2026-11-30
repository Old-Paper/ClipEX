// 职责：生成 MCP 备注正文与摘要，遮盖显式本地绝对路径。
// 输入：与 UI 相同的 notes.body 原文。
// 输出：保留普通文本和换行的正文，以及最多 160 字符的摘要。
use std::borrow::Cow;

const SUMMARY_CHARS: usize = 160;

pub(super) fn summary(body: &str) -> Option<String> {
    let text: String = redact_paths(body)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|ch| !ch.is_control())
        .take(SUMMARY_CHARS)
        .collect();
    (!text.is_empty()).then_some(text)
}

pub(super) fn redact_paths(body: &str) -> Cow<'_, str> {
    if !body.contains(['/', '\\']) && !super::projection::contains_credential(body) {
        return Cow::Borrowed(body);
    }
    let mut output = String::new();
    for line in body.split_inclusive('\n') {
        let bytes = line.as_bytes();
        let has_drive = bytes.windows(3).enumerate().any(|(i, part)| {
            part[0].is_ascii_alphabetic()
                && part[1] == b':'
                && (part[2] == b'\\'
                    || (part[2] == b'/' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())))
        });
        let has_absolute = line
            .split(|ch: char| {
                ch.is_whitespace() || matches!(ch, '"' | '\'' | '(' | '[' | '=' | '：')
            })
            .any(|word| word.starts_with('/') || word.starts_with('\\'));
        let credential = super::projection::contains_credential(line);
        if has_drive || has_absolute || credential {
            if credential {
                output.push_str("[凭据已隐藏]");
            } else {
                output.push_str("[本地路径已隐藏]");
            }
            if line.ends_with("\r\n") {
                output.push_str("\r\n");
            } else if line.ends_with('\n') {
                output.push('\n');
            }
        } else {
            output.push_str(line);
        }
    }
    Cow::Owned(output)
}
