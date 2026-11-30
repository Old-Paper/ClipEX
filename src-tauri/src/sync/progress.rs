// 职责：解析并限制原始统计流，只把聚合数值传给同步状态。
// 输入：Rclone v1.76 的逐行 JSON 日志（也可能包含私有字符串）。
// 输出：四个白名单整数；忽略未知、异常及太长的行。
use std::io::{self, BufRead};

use serde::Deserialize;

const MAX_LINE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Counters {
    pub bytes: u64,
    pub total_bytes: u64,
    pub transfers: u64,
    pub total_transfers: u64,
}

impl Counters {
    pub fn plus(self, other: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_add(other.bytes),
            total_bytes: self.total_bytes.saturating_add(other.total_bytes.max(other.bytes)),
            transfers: self.transfers.saturating_add(other.transfers),
            total_transfers: self
                .total_transfers
                .saturating_add(other.total_transfers.max(other.transfers)),
        }
    }

    pub fn percent(self) -> Option<u8> {
        for (done, total) in [(self.bytes, self.total_bytes), (self.transfers, self.total_transfers)] {
            if total > 0 {
                return Some((u128::from(done.min(total)) * 100 / u128::from(total)) as u8);
            }
        }
        None
    }
}

#[derive(Deserialize)]
struct LogEntry {
    stats: Counters,
}

pub(super) fn drain(mut pipe: impl BufRead, mut accept: impl FnMut(Counters)) -> io::Result<()> {
    let mut line = Vec::new();
    let mut oversized = false;
    loop {
        let buffer = pipe.fill_buf()?;
        if buffer.is_empty() {
            return Ok(());
        }
        let newline = buffer.iter().position(|&byte| byte == b'\n');
        let length = newline.map_or(buffer.len(), |index| index + 1);
        oversized |= line.len() + length > MAX_LINE;
        if !oversized {
            line.extend_from_slice(&buffer[..length]);
        }
        pipe.consume(length);
        if newline.is_some() {
            if !oversized {
                if let Ok(entry) = serde_json::from_slice::<LogEntry>(&line) {
                    accept(entry.stats);
                }
            }
            line.clear();
            oversized = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whitelisted_numbers_survive_noisy_or_oversized_json_lines() {
        let mut data = vec![b'a'; MAX_LINE * 2];
        data.extend_from_slice(br#"
{"msg":"secret only"}
{"stats":{"bytes":-1,"totalBytes":2,"transfers":0,"totalTransfers":1}}
{"stats":{"bytes":0,"totalBytes":2,"totalTransfers":1}}
{"msg":"secret filename","stats":{"bytes":1,"totalBytes":2,"transfers":3,"totalTransfers":4,"transferring":[{"name":"private"}]}}
"#);
        let mut seen = Vec::new();
        drain(io::BufReader::with_capacity(17, data.as_slice()), |stats| seen.push(stats)).unwrap();
        assert_eq!(seen, [Counters { bytes: 1, total_bytes: 2, transfers: 3, total_transfers: 4 }]);
        assert_eq!(seen[0].percent(), Some(50));
        assert_eq!(Counters::default().percent(), None);
    }
}
