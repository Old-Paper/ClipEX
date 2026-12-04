// 职责：核对普通双向同步不会顺带传播未审查的媒体变动。
// 输入：两端媒体清单、Rclone 上次成功写入的大小与校验和及允许的差异。
// 输出：安全通过，或保留候选副本并要求先审查交换目录。
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
};

pub(super) use crate::sync::rclone::conflict_remote::Inventory;
use crate::{
    cancel::CancelToken,
    media::paths::is_reparse_point,
    sync::{
        rclone::conflict_remote::{canonical_md5, Entry},
        rclone_paths as paths, ProviderError,
    },
};

pub(super) fn prior(workdir: &Path, cancel: &CancelToken) -> Result<[Inventory; 2], ProviderError> {
    let _dir = crate::folders::paths::PinnedDir::existing(workdir)
        .map_err(|_| ProviderError::InvalidPath)?;
    let mut paths = [None, None];
    for entry in fs::read_dir(workdir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or(ProviderError::BisyncReview)?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if is_reparse_point(&metadata) || name.ends_with(".lck") || name.ends_with(".lst-err") {
            return Err(ProviderError::BisyncReview);
        }
        for (index, suffix) in [".path1.lst", ".path2.lst"].into_iter().enumerate() {
            if let Some(prefix) = name.strip_suffix(suffix) {
                if !metadata.is_file()
                    || metadata.len() > 64 * 1024 * 1024
                    || paths[index].is_some()
                {
                    return Err(ProviderError::BisyncReview);
                }
                paths[index] = Some((entry.path(), prefix.to_owned()));
            }
        }
    }
    let [Some((first, first_tag)), Some((second, second_tag))] = paths else {
        return Err(ProviderError::BisyncReview);
    };
    if first_tag != second_tag {
        return Err(ProviderError::BisyncReview);
    }
    Ok([read(&first, cancel)?, read(&second, cancel)?])
}

fn read(path: &Path, cancel: &CancelToken) -> Result<Inventory, ProviderError> {
    let dir = path.parent().ok_or(ProviderError::InvalidPath)?;
    let name = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or(ProviderError::InvalidPath)?;
    let file = super::disk::native_listing(dir, name)?
        .open(false)?
        .ok_or(ProviderError::BisyncReview)?;
    let mut lines = BufReader::new(file).lines();
    if !lines
        .next()
        .transpose()?
        .is_some_and(|line| line.starts_with("# bisync listing v1 from "))
    {
        return Err(ProviderError::BisyncReview);
    }
    let mut listing = Inventory::new();
    for line in lines {
        paths::check_cancel(cancel)?;
        let line = line?;
        let (fields, name) = line.split_once('"').ok_or(ProviderError::BisyncReview)?;
        let attrs = fields.split_whitespace().collect::<Vec<_>>();
        let [kind, size, hash, _, _] = attrs.as_slice() else {
            return Err(ProviderError::BisyncReview);
        };
        if *kind != "-" {
            continue;
        }
        let name: String =
            serde_json::from_str(&format!("\"{name}")).map_err(|_| ProviderError::BisyncReview)?;
        let size = size.parse().map_err(|_| ProviderError::BisyncReview)?;
        let md5 = hash
            .strip_prefix("md5:")
            .filter(|value| canonical_md5(value))
            .ok_or(ProviderError::BisyncReview)?;
        if listing
            .insert(
                name,
                Entry {
                    size,
                    md5: Some(md5.to_owned()),
                },
            )
            .is_some()
        {
            return Err(ProviderError::BisyncReview);
        }
    }
    Ok(listing)
}

pub(super) fn matches(current: &Inventory, prior: &Inventory, permitted: &[&str]) -> bool {
    current
        .iter()
        .filter(|(name, _)| !permitted.contains(&name.as_str()))
        .eq(prior
            .iter()
            .filter(|(name, _)| !permitted.contains(&name.as_str())))
}
