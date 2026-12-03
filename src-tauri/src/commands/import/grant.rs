// 职责：核对主窗口的短期原生投放授权，校验全批路径后仅核销一次。
// 输入：原生路径和时刻，或 IPC 中仅用于匹配的路径列表。
// 输出：来自原生事件的原始路径；比较和失败分支不读取文件系统。
use crate::media::paths::path_key;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

pub(super) const MAX_DROP_PATHS: usize = 1024;
const GRANT_TTL: Duration = Duration::from_secs(45);
const MAX_GRANTS: usize = 8;

struct Batch {
    issued: Instant,
    paths: Vec<String>,
    keys: Vec<String>,
}

#[derive(Default)]
pub(crate) struct DropGrant(Mutex<VecDeque<Batch>>);

fn keys(paths: &[String]) -> Option<Vec<String>> {
    if !(1..=MAX_DROP_PATHS).contains(&paths.len()) {
        return None;
    }
    let mut keys = paths
        .iter()
        .map(|p| {
            #[cfg(windows)]
            let p = p.replace('/', "\\");
            path_key(std::path::Path::new(&p)).ok()
        })
        .collect::<Option<Vec<_>>>()?;
    // Compare the entire multiset (including duplicate counts), never a subset.
    keys.sort_unstable();
    Some(keys)
}

impl DropGrant {
    pub(super) fn record(&self, native: &[PathBuf], now: Instant) {
        let grant = (|| {
            if !(1..=MAX_DROP_PATHS).contains(&native.len()) {
                return None;
            }
            let paths = native
                .iter()
                .map(|p| p.to_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            Some(Batch {
                issued: now,
                keys: keys(&paths)?,
                paths,
            })
        })();
        if let Some(batch) = grant {
            let mut queue = self.0.lock().unwrap();
            queue.retain(|b| now.duration_since(b.issued) <= GRANT_TTL);
            if queue.len() == MAX_GRANTS {
                queue.pop_front();
            }
            queue.push_back(batch);
        }
    }

    pub(super) fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    pub(super) fn claim(&self, paths: &[String], now: Instant) -> Option<Vec<String>> {
        let requested = keys(paths)?;
        let mut queue = self.0.lock().unwrap();
        queue.retain(|b| now.duration_since(b.issued) <= GRANT_TTL);
        let index = queue.iter().position(|batch| batch.keys == requested)?;
        queue.remove(index).map(|b| b.paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_batch_expiry_replay_and_clear() {
        let paths = vec![
            std::env::temp_dir().join("folder"),
            std::env::temp_dir().join("file.png"),
        ];
        let raw: Vec<_> = paths
            .iter()
            .map(|p| p.to_str().unwrap().to_owned())
            .collect();
        let grant = DropGrant::default();
        let now = Instant::now();
        assert_eq!(grant.claim(&raw, now), None);
        grant.record(&paths, now);
        assert_eq!(grant.claim(&raw[..1], now), None);
        assert_eq!(grant.claim(&[raw[0].clone(), raw[0].clone()], now), None);
        assert_eq!(
            grant.claim(&[raw[1].clone(), raw[0].clone()], now),
            Some(raw.clone())
        );
        assert_eq!(grant.claim(&raw, now), None);
        grant.record(&paths, now);
        assert_eq!(
            grant.claim(&raw, now + GRANT_TTL + Duration::from_millis(1)),
            None
        );
        grant.record(&paths, now);
        grant.clear();
        assert_eq!(grant.claim(&raw, now), None);
    }

    #[test]
    fn bounded_fifo_retains_only_recent_native_batches() {
        let grant = DropGrant::default();
        let now = Instant::now();
        let paths: Vec<_> = (0..=MAX_GRANTS)
            .map(|n| std::env::temp_dir().join(format!("{n}.png")))
            .collect();
        for path in &paths {
            grant.record(std::slice::from_ref(path), now);
        }
        grant.record(&[], now);
        for (index, path) in paths.iter().enumerate() {
            let raw = vec![path.to_str().unwrap().to_owned()];
            assert_eq!(grant.claim(&raw, now), (index != 0).then_some(raw));
        }
    }

    #[cfg(windows)]
    #[test]
    fn normalizes_drive_and_unc_but_returns_native_spellings() {
        let paths = [
            PathBuf::from(r"\\?\C:\Mixed\Sample.png"),
            PathBuf::from(r"\\?\UNC\Server\Share\Folder"),
        ];
        let grant = DropGrant::default();
        let now = Instant::now();
        grant.record(&paths, now);
        let js = ["//server/SHARE/folder".into(), "c:/mixed/SAMPLE.PNG".into()];
        assert_eq!(
            grant.claim(&js, now),
            Some(
                paths
                    .iter()
                    .map(|p| p.to_str().unwrap().to_owned())
                    .collect()
            )
        );
    }
}
