// 职责：发现双向交换产生的成对媒体冲突，绑定身份与已登记交换配置。
// 输入：普通 bisync 前后文件观察、交换对以及本机冲突日志。
// 输出：无绝对路径的冲突列表和明确选定的处置请求。
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{rclone_paths as paths, ProviderError};
use crate::{cancel::CancelToken, models::SyncMediaConflict};

#[path = "conflict_baseline.rs"]
mod baseline;
#[path = "conflict_disk.rs"]
pub(super) mod disk;
#[path = "conflict_scope.rs"]
mod exchange;
#[path = "conflict_journal.rs"]
mod journal;
#[cfg(all(test, windows))]
#[path = "conflict_rclone_tests.rs"]
mod rclone_tests;
#[path = "conflict_resolution.rs"]
mod resolution;
use exchange::Exchange;
#[cfg(test)]
use std::{fs, path::PathBuf};
#[cfg(test)]
#[path = "conflict_tests.rs"]
mod tests;

pub(super) const LOCAL_SUFFIX: &str = "clipex-conflict-local";
pub(super) const REMOTE_SUFFIX: &str = "clipex-conflict-remote";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct Conflict {
    event: String,
    base: String,
    local: String,
    remote: String,
    local_hash: String,
    remote_hash: String,
}

impl Conflict {
    fn id(&self, scope: &str) -> String {
        let mut digest = Sha256::new();
        for part in [
            scope,
            &self.event,
            &self.base,
            &self.local,
            &self.remote,
            &self.local_hash,
            &self.remote_hash,
        ] {
            digest.update(part.as_bytes());
            digest.update([0]);
        }
        format!("{:x}", digest.finalize())
    }

    fn view(&self, scope: &str) -> SyncMediaConflict {
        SyncMediaConflict {
            id: self.id(scope),
            relative_path: self.base.clone(),
            local_name: leaf(&self.local).to_owned(),
            remote_name: leaf(&self.remote).to_owned(),
        }
    }

    fn valid(&self) -> bool {
        paths::uuid(&self.event).is_ok()
            && matches!(candidate(&self.local), Some((true, ref base)) if base == &self.base)
            && matches!(candidate(&self.remote), Some((false, ref base)) if base == &self.base)
            && hex_id(&self.local_hash)
            && hex_id(&self.remote_hash)
            && self.local_hash != self.remote_hash
    }
}

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub(super) fn relative(value: &str) -> bool {
    value.len() <= 4096 && value.split('/').all(|part| paths::safe_name(part).is_ok())
}

fn hex_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn candidate(path: &str) -> Option<(bool, String)> {
    let (stem, ext) = leaf(path).rsplit_once('.')?;
    let (base, tag) = stem.rsplit_once('.')?;
    let (local, number) = match tag.strip_prefix(LOCAL_SUFFIX) {
        Some(number) => (true, number),
        None => (false, tag.strip_prefix(REMOTE_SUFFIX)?),
    };
    // Production always uses Rclone's num mode: positive canonical decimal suffix.
    if number.starts_with('0')
        || !number.bytes().all(|b| b.is_ascii_digit())
        || number.parse::<u32>().ok()? == 0
        || base.is_empty()
    {
        return None;
    }
    let base = crate::folders::paths::join(parent(path), &format!("{base}.{ext}"));
    (relative(path) && relative(&base) && paths::is_media(Path::new(&base)))
        .then_some((local, base))
}

fn scope(library: &str, pair: &str, source: &Path, remote: &str) -> Result<String, ProviderError> {
    paths::uuid(library)?;
    paths::uuid(pair)?;
    let key = crate::media::paths::path_key(source).map_err(|_| ProviderError::InvalidPath)?;
    Ok(format!(
        "{:x}",
        Sha256::digest(format!("{library}\0{pair}\0{key}\0{remote}"))
    ))
}

pub(super) struct Before(HashSet<String>);

pub(super) fn before(source: &Path, cancel: &CancelToken) -> Result<Before, ProviderError> {
    let mut names = HashSet::new();
    paths::inspect_tree(source, cancel, |file| {
        if let Some(rel) = path_relative(source, file).filter(|rel| paths::is_media(Path::new(rel)))
        {
            names.insert(rel);
        }
        Ok(())
    })?;
    Ok(Before(names))
}

fn path_relative(source: &Path, file: &Path) -> Option<String> {
    let rel = file
        .strip_prefix(source)
        .ok()?
        .to_str()?
        .replace(std::path::MAIN_SEPARATOR, "/");
    relative(&rel).then_some(rel)
}

pub(super) fn after(
    before: Before,
    source: &Path,
    library: &str,
    pair: &str,
    remote_namespace: &str,
    private: &Path,
    cancel: &CancelToken,
) -> Result<(), ProviderError> {
    let now = self::before(source, cancel)?.0;
    let mut groups: BTreeMap<String, (Vec<&str>, Vec<&str>)> = BTreeMap::new();
    for name in &now {
        if let Some((local, base)) = candidate(name) {
            let group = groups.entry(base).or_default();
            if local { &mut group.0 } else { &mut group.1 }.push(name);
        }
    }
    let mut captured = Vec::new();
    let identity = scope(library, pair, source, remote_namespace)?;
    for (base, (local, remote)) in groups {
        let ([local], [remote]) = (local.as_slice(), remote.as_slice()) else {
            continue;
        };
        if !before.0.contains(&base)
            || now.contains(&base)
            || before.0.contains(*local)
            || before.0.contains(*remote)
        {
            continue;
        }
        let local_file = disk::target(source, local, false)?;
        let remote_file = disk::target(source, remote, false)?;
        let item = Conflict {
            event: uuid::Uuid::new_v4().to_string(),
            base,
            local: (*local).into(),
            remote: (*remote).into(),
            local_hash: local_file.hash(cancel)?.ok_or(ProviderError::Integrity)?,
            remote_hash: remote_file.hash(cancel)?.ok_or(ProviderError::Integrity)?,
        };
        if item.valid() {
            captured.push(item);
        }
    }
    if !captured.is_empty() {
        let store = journal::Store::open(private, &identity)?;
        for item in captured {
            store.capture(&item)?;
        }
    }
    Ok(())
}
