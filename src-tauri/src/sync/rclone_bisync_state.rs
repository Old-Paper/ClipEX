// 职责：只读识别专用 bisync 私有工作状态，安全发布新的清单对。
// 输入：由交换对、目录和远端绑定导出的私有工作目录。
// 输出：健康分类、状态指纹、受控工作目录替换。
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, Read, Write},
    path::Path,
};

use sha2::{Digest, Sha256};

use crate::{
    media::paths::is_reparse_point,
    models::{BisyncReason, BisyncState},
    sync::{provider::ProviderError, rclone_paths::reject_hardlinks},
};

#[derive(Debug, PartialEq, Eq)]
pub(in crate::sync) struct Health {
    pub(in crate::sync) state: BisyncState,
    pub(in crate::sync) reason: BisyncReason,
    pub(in crate::sync) fingerprint: String,
}

impl Health {
    fn new(reason: BisyncReason, fingerprint: String) -> Self {
        let state = match reason {
            BisyncReason::Ready => BisyncState::Ready,
            BisyncReason::NotInitialized => BisyncState::NeedsInit,
            _ => BisyncState::NeedsRecovery,
        };
        Self {
            state,
            reason,
            fingerprint,
        }
    }

    pub(super) fn unsafe_workspace() -> Self {
        Self::new(BisyncReason::UnsafeWorkspace, String::new())
    }

    pub(super) fn require_ready(&self) -> Result<(), ProviderError> {
        match self.state {
            BisyncState::Ready => Ok(()),
            BisyncState::NeedsInit => Err(ProviderError::BisyncNeedsInit),
            BisyncState::NeedsRecovery => Err(ProviderError::BisyncNeedsRecovery),
        }
    }
}

// Rclone uses the same native pair stem for both listings and its lock.
const LIST_ENDINGS: [&str; 9] = [
    ".path1.lst",
    ".path2.lst",
    ".path1.lst-err",
    ".path2.lst-err",
    ".path1.lst-new",
    ".path2.lst-new",
    ".path1.lst-old",
    ".path2.lst-old",
    ".lck",
];
const LIST_HEADER: &[u8] = b"# bisync listing v1 from ";
const SEAL: &str = "clipex-workspace-v1";

pub(super) fn inspect(path: &Path, binding: &str) -> Result<Health, ProviderError> {
    scan(path, binding, false).map(|(health, _)| health)
}

pub(super) fn seal(path: &Path, binding: &str) -> Result<(), ProviderError> {
    let (health, seal) = scan(path, binding, true)?;
    health.require_ready()?;
    let mut file = tempfile::NamedTempFile::new_in(path)?;
    file.write_all(seal.as_bytes())?;
    file.persist(path.join(SEAL)).map_err(|error| error.error)?;
    Ok(())
}

fn scan(path: &Path, binding: &str, reseal: bool) -> Result<(Health, String), ProviderError> {
    let unsafe_state = || Ok((Health::unsafe_workspace(), String::new()));
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((
                Health::new(BisyncReason::NotInitialized, "absent".into()),
                String::new(),
            ));
        }
        Err(error) => return Err(error.into()),
        Ok(meta) if !meta.is_dir() || is_reparse_point(&meta) => return unsafe_state(),
        Ok(_) => (),
    }
    let mut entries = BTreeMap::new();
    let mut stem = None;
    let mut lists = [None, None];
    let mut interrupted = false;
    let mut existing_seal = None;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return unsafe_state();
        };
        let file_path = entry.path();
        let metadata = fs::symlink_metadata(&file_path)?;
        if !metadata.is_file()
            || is_reparse_point(&metadata)
            || reject_hardlinks(&file_path).is_err()
        {
            return unsafe_state();
        }
        let mut stream = io::BufReader::new(fs::File::open(&file_path)?);
        let digest = if name == SEAL {
            let mut data = Vec::new();
            stream.take(65).read_to_end(&mut data)?;
            let digest = format!("{:x}", Sha256::digest(&data));
            existing_seal = Some(data);
            digest
        } else {
            let Some((index, base)) = LIST_ENDINGS
                .iter()
                .enumerate()
                .find_map(|(i, ending)| name.strip_suffix(ending).map(|base| (i, base)))
            else {
                return unsafe_state();
            };
            if !base.contains("..") || stem.as_deref().is_some_and(|stem| stem != base) {
                return unsafe_state();
            }
            stem = Some(base.to_owned());
            let has_header = stream.fill_buf()?.starts_with(LIST_HEADER);
            let mut digest = Sha256::new();
            io::copy(&mut stream, &mut digest)?;
            let digest = format!("{:x}", digest.finalize());
            if index < 2 {
                lists[index] = has_header.then(|| digest.clone());
            } else if !LIST_ENDINGS[index].ends_with(".lst-old") {
                // Rclone retains both prior listings after a successful normal pass.
                interrupted = true;
            }
            digest
        };
        entries.insert(
            name.to_owned(),
            (metadata.len(), metadata.modified()?, digest),
        );
    }
    let seal = format!(
        "{:x}",
        Sha256::digest(format!("{binding}\0{stem:?}\0{lists:?}"))
    );
    let reason = if interrupted {
        BisyncReason::Interrupted
    } else if entries.is_empty() {
        BisyncReason::NotInitialized
    } else if lists.iter().all(Option::is_some)
        && (reseal || existing_seal.as_deref() == Some(seal.as_bytes()))
    {
        BisyncReason::Ready
    } else {
        BisyncReason::ListingsIncomplete
    };
    let fingerprint = format!("{:x}", Sha256::digest(format!("{entries:?}")));
    Ok((Health::new(reason, fingerprint), seal))
}

pub(super) fn publish(staged: &Path, dest: &Path, backup: &Path) -> Result<(), ProviderError> {
    let archived = match fs::symlink_metadata(dest) {
        Ok(_) => {
            let archive = backup.join("previous");
            fs::rename(dest, &archive)?;
            Some(archive)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    if let Err(error) = fs::rename(staged, dest) {
        if let Some(archived) = archived {
            fs::rename(archived, dest)?;
        }
        return Err(error.into());
    }
    Ok(())
}
