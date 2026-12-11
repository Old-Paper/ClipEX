// 职责：统一名称、路径及已验证的草稿目录过滤规则。
// 输入：文件或目录的名称、条目类型、剪辑伴生偏好和挂载边界。
// 输出：是否应跳过项目文件、临时文件、缓存目录或特定草稿子树。
use std::path::{Component, Path};

#[path = "nle_ignore.rs"]
mod nle;

pub(crate) fn ignored_at(path: &Path, is_dir: bool, ignore_sidecars: bool, root: &Path) -> bool {
    ignored_path_for_scan(path, is_dir, ignore_sidecars) || nle::in_marked_draft(path, is_dir, root)
}

/// For a walker whose parent already passed the same filter. Do not query marker
/// metadata per child of a legitimate, non-draft Timelines or waveform directory.
pub(crate) fn ignored_entry(path: &Path, is_dir: bool, ignore_sidecars: bool, root: &Path) -> bool {
    let Some(leaf) = path.file_name() else {
        return false;
    };
    let name = leaf.to_string_lossy();
    ignored_name_for_scan(&name, is_dir, ignore_sidecars)
        || (is_dir && nle::derived_dir(&name) && ignored_at(path, is_dir, ignore_sidecars, root))
}

pub(crate) fn is_ignored_name(name: &str, is_dir: bool) -> bool {
    ignored_name_for_scan(name, is_dir, true)
}

pub(crate) fn is_sidecar_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, suffix)| {
        ["xmp", "pek", "cfa", "pkf", "sfk", "sfap0"]
            .iter()
            .any(|sidecar| suffix.eq_ignore_ascii_case(sidecar))
    })
}

pub(super) fn ignored_name_for_scan(name: &str, is_dir: bool, ignore_sidecar_files: bool) -> bool {
    if is_dir {
        return name.eq_ignore_ascii_case(".bf") || nle::project_dir(name);
    }
    name.starts_with("~$")
        || nle::project_file(name)
        || ["thumbs.db", "desktop.ini", ".ds_store"]
            .iter()
            .any(|junk| name.eq_ignore_ascii_case(junk))
        || name.rsplit_once('.').is_some_and(|(_, suffix)| {
            ["tmp", "temp", "part", "crdownload", "download"]
                .iter()
                .any(|junk| suffix.eq_ignore_ascii_case(junk))
        })
        || (ignore_sidecar_files && is_sidecar_name(name))
}

pub(crate) fn is_ignored_path(path: &Path, is_dir: bool) -> bool {
    ignored_path_for_scan(path, is_dir, true)
}

pub(super) fn ignored_path_for_scan(path: &Path, is_dir: bool, ignore_sidecar_files: bool) -> bool {
    let mut named_draft = false;
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        if let Component::Normal(name) = part {
            let name = name.to_string_lossy();
            let directory = is_dir || parts.peek().is_some();
            if ignored_name_for_scan(&name, directory, ignore_sidecar_files)
                || (directory && named_draft && nle::derived_dir(&name))
            {
                return true;
            }
            named_draft |= directory && nle::draft_collection(&name);
        }
    }
    false
}
