// 职责：预检全部选中挂载根，并为镜像分配稳定、互不重叠的顶层名称。
// 输入：挂载根身份、应用数据目录、已有镜像映射和取消令牌。
// 输出：可安全寻址的镜像计划，或不含本地路径的前置失败类别。
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use crate::{cancel::CancelToken, db::MediaRoot, media::paths};

use super::super::{
    provider::ProviderError,
    rclone_paths::{check_cancel, safe_name, uuid},
};

pub(in crate::sync) const META: &str = "_ClipEX_Meta";
pub(super) const HISTORY: &str = "_历史回收";

pub(in crate::sync) fn metadata_dir(library: &str) -> String {
    format!("{META}/{library}/metadata")
}

pub(super) fn fold(name: &str) -> String {
    name.to_lowercase()
}

pub(crate) fn validate_name(name: &str) -> Result<(), ProviderError> {
    safe_name(name)?;
    let folded = fold(name);
    if folded == fold(META) || folded == fold(HISTORY) {
        return Err(ProviderError::InvalidPath);
    }
    Ok(())
}

pub(in crate::sync) struct Source {
    pub(super) id: String,
    pub(super) path: PathBuf,
    preferred: String,
    escape: bool,
}

impl Source {
    pub(super) fn ensure_readable(&self) -> Result<(), ProviderError> {
        let mut entries =
            fs::read_dir(&self.path).map_err(|_| ProviderError::BackupRootUnavailable)?;
        entries
            .next()
            .transpose()
            .map_err(|_| ProviderError::BackupRootUnavailable)?;
        Ok(())
    }
}

pub(in crate::sync) fn preflight(
    mounted: &[MediaRoot],
    selected: &[String],
    app_data: &Path,
    cancel: &CancelToken,
) -> Result<Vec<Source>, ProviderError> {
    preflight_paths(
        &mounted
            .iter()
            .map(|root| {
                (
                    root.root_id.as_str(),
                    root.display_path.as_str(),
                    root.path_key.as_str(),
                )
            })
            .collect::<Vec<_>>(),
        selected,
        app_data,
        cancel,
    )
}

pub(super) fn preflight_paths(
    mounted: &[(&str, &str, &str)],
    selected: &[String],
    app_data: &Path,
    cancel: &CancelToken,
) -> Result<Vec<Source>, ProviderError> {
    let mut roots = Vec::with_capacity(selected.len());
    for id in selected.iter().collect::<BTreeSet<_>>() {
        check_cancel(cancel)?;
        uuid(id)?;
        let &(_, display_path, path_key) = mounted
            .iter()
            .find(|(root_id, _, _)| *root_id == id.as_str())
            .ok_or(ProviderError::BackupRootUnavailable)?;
        let path = paths::current_root(display_path, path_key)
            .map_err(|_| ProviderError::BackupRootUnavailable)?;
        paths::reject_private_overlap(&path, app_data).map_err(|_| ProviderError::InvalidPath)?;
        let leaf = Path::new(display_path).file_name();
        let (preferred, escape) = preferred_name(leaf.and_then(|name| name.to_str()));
        let source = Source {
            id: id.clone(),
            path,
            preferred,
            escape,
        };
        source.ensure_readable()?;
        roots.push(source);
    }
    Ok(roots)
}

fn preferred_name(leaf: Option<&str>) -> (String, bool) {
    let name = leaf.unwrap_or("挂载根");
    if leaf.is_some() && validate_name(name).is_ok() {
        return (name.to_owned(), false);
    }
    let escaped: String = name
        .chars()
        .take(65)
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let escaped = escaped.trim_matches(['.', ' ']);
    let escaped = if safe_name(escaped).is_ok() {
        escaped
    } else {
        "挂载根"
    };
    (escaped.to_owned(), true)
}

pub(super) fn assign(
    sources: &[Source],
    names: &mut BTreeMap<String, String>,
    occupied: &BTreeSet<String>,
) -> Result<(), ProviderError> {
    let mut taken: BTreeSet<_> = names.values().map(|name| fold(name)).collect();
    let mut plain = BTreeMap::new();
    for source in sources {
        *plain.entry(fold(&source.preferred)).or_insert(0_usize) += 1;
    }
    // Allocate unambiguous originals first, so a generated suffix cannot steal a plain name.
    for source in sources {
        let base = fold(&source.preferred);
        if !source.escape
            && plain[&base] == 1
            && !names.contains_key(&source.id)
            && taken.insert(base)
        {
            if occupied.contains(&fold(&source.preferred)) {
                return Err(ProviderError::MirrorConflict);
            }
            names.insert(source.id.clone(), source.preferred.clone());
        }
    }
    for source in sources
        .iter()
        .filter(|source| !names.contains_key(&source.id))
        .collect::<Vec<_>>()
    {
        let stem: String = source.preferred.chars().take(65).collect();
        let compact = source.id.replace('-', "");
        let name = [6, 12, 32]
            .into_iter()
            .map(|length| format!("{stem}_{}", &compact[..length]))
            .find(|name| !taken.contains(&fold(name)))
            .ok_or(ProviderError::MirrorConflict)?;
        validate_name(&name)?;
        let key = fold(&name);
        if occupied.contains(&key) {
            return Err(ProviderError::MirrorConflict);
        }
        taken.insert(key);
        names.insert(source.id.clone(), name);
    }
    Ok(())
}
