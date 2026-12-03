// 职责：识别精确命名的剪辑工程、缓存及草稿派生目录。
// 输入：目录项名称及已验证的扫描根与相对路径关系。
// 输出：应跳过的项目和子树；不会读取 marker 或素材内容。
use std::path::{Component, Path};

const DRAFT_MARKERS: &[&str] = &[
    "draft_content.json",
    "draft_meta_info.json",
    "draft_virtual_store.json",
    "draft_agency_config.json",
    "draft_settings",
];

fn matches(name: &str, list: &[&str]) -> bool {
    list.iter().any(|entry| name.eq_ignore_ascii_case(entry))
}

fn jy(name: &str) -> bool {
    name.get(..3).is_some_and(|s| s.eq_ignore_ascii_case(".jy"))
}

pub(super) fn project_file(name: &str) -> bool {
    jy(name)
        || matches(name, DRAFT_MARKERS)
        || name.rsplit_once('.').is_some_and(|(_, ext)| {
            matches(
                ext,
                &[
                    "prproj", "aep", "aepx", "ims", "prlock", "drp", "dra", "drt", "drx", "dvcc",
                    "lock", "lck", "db-wal", "db-shm",
                ],
            )
        })
}

pub(super) fn project_dir(name: &str) -> bool {
    jy(name)
        || name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("dra"))
        || matches(
            name,
            &[
                "Adobe Premiere Pro Auto-Save",
                "Adobe Premiere Pro Video Previews",
                "Adobe Premiere Pro Audio Previews",
                "Adobe After Effects Auto-Save",
                "Adobe After Effects Disk Cache",
                "Media Cache",
                "Media Cache Files",
                "Peak Files",
                "CacheClip",
                ".gallery",
                "Resolve Project Backups",
                "Resolve Disk Database",
            ],
        )
}

pub(super) fn draft_collection(name: &str) -> bool {
    matches(name, &["JianyingPro Drafts", "CapCut Drafts"])
}

pub(super) fn derived_dir(name: &str) -> bool {
    matches(
        name,
        &[
            "Timelines",
            "adjust_mask",
            "matting",
            "smart_crop",
            "subdraft",
            "common_attachment",
            "waveform",
        ],
    )
}

pub(super) fn in_marked_draft(path: &Path, is_dir: bool, root: &Path) -> bool {
    if !path.starts_with(root) {
        return false;
    }
    let mut ancestors = path.ancestors();
    if !is_dir {
        ancestors.next();
    }
    ancestors.take_while(|dir| *dir != root).any(|dir| {
        // A marker inside a user's Timelines directory is insufficient to exclude
        // that whole directory. Only its parents inside the mount can prove context.
        dir.file_name()
            .is_some_and(|name| derived_dir(&name.to_string_lossy()))
            && dir
                .parent()
                .is_some_and(|parent| has_marker_ancestor(parent, root))
    })
}

fn has_marker_ancestor(dir: &Path, root: &Path) -> bool {
    let Ok(relative) = dir.strip_prefix(root) else {
        return false;
    };
    let mut ancestor = root.to_path_buf();
    let mut components = relative.components();
    loop {
        // Never consult a marker beyond a link/junction or a missing ancestor.
        if !ancestor
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !crate::media::paths::is_reparse_point(&m))
        {
            return false;
        }
        if DRAFT_MARKERS.iter().any(|name| {
            ancestor
                .join(name)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && !crate::media::paths::is_reparse_point(&m))
        }) {
            return true;
        }
        let Some(Component::Normal(part)) = components.next() else {
            return false;
        };
        ancestor.push(part);
    }
}
