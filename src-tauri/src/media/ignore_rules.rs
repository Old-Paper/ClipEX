// 职责：统一名称和路径的索引屏蔽规则，不访问文件系统。
// 输入：文件或目录的名称，或已解析路径与条目类型。
// 输出：条目是否属于应跳过的伴生文件、缓存或历史元数据目录。
use std::path::{Component, Path};

pub(crate) fn is_ignored_name(name: &str, is_dir: bool) -> bool {
    ignored_name_for_scan(name, is_dir, true)
}

pub(super) fn ignored_name_for_scan(name: &str, is_dir: bool, ignore_sidecar_files: bool) -> bool {
    if is_dir {
        return name.eq_ignore_ascii_case(".bf");
    }
    name.starts_with("~$")
        || ["thumbs.db", "desktop.ini", ".ds_store"]
            .iter()
            .any(|junk| name.eq_ignore_ascii_case(junk))
        || name.rsplit_once('.').is_some_and(|(_, suffix)| {
            ["tmp", "temp", "part", "crdownload", "download"]
                .iter()
                .any(|junk| suffix.eq_ignore_ascii_case(junk))
                || (ignore_sidecar_files
                    && ["xmp", "pek", "cfa", "pkf", "sfk", "sfap0"]
                        .iter()
                        .any(|sidecar| suffix.eq_ignore_ascii_case(sidecar)))
        })
}

pub(crate) fn is_ignored_path(path: &Path, is_dir: bool) -> bool {
    ignored_path_for_scan(path, is_dir, true)
}

pub(super) fn ignored_path_for_scan(path: &Path, is_dir: bool, ignore_sidecar_files: bool) -> bool {
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        if let Component::Normal(name) = part {
            if ignored_name_for_scan(
                &name.to_string_lossy(),
                is_dir || parts.peek().is_some(),
                ignore_sidecar_files,
            ) {
                return true;
            }
        }
    }
    false
}
