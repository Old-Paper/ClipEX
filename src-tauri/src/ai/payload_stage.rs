// 职责：只在私有会话目录短暂保存符合大小限制的待发送媒体。
// 输入：已经编码的受限图像、拼图或音频，及可选测试阶段根。
// 输出：可本地探测的短暂切片，随私有会话句柄释放而删除。
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::media::paths::is_reparse_point;

use super::{failed, Failure, Part, MAX_BYTES};

pub(super) struct Staged {
    pub(super) path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

pub(super) fn stage(root: Option<&Path>, part: &Part) -> Result<Staged, Failure> {
    if part.bytes.is_empty() || part.bytes.len() > MAX_BYTES {
        return Err(failed());
    }
    let dir = stage_dir(root)?;
    let name = match part.mime {
        "image/jpeg" => "sample.jpg",
        "image/webp" => "sample.webp",
        "audio/mpeg" => "sample.mp3",
        _ => return Err(failed()),
    };
    let path = dir.path().join(name);
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .map_err(|_| failed())?;
    file.write_all(&part.bytes).map_err(|_| failed())?;
    drop(file);
    Ok(Staged { path, _dir: dir })
}

fn stage_dir(override_root: Option<&Path>) -> Result<tempfile::TempDir, Failure> {
    let root = override_root
        .map(Path::to_path_buf)
        .unwrap_or_else(|| std::env::temp_dir().join("clipex_ai_stage"));
    let parent = root.parent().ok_or_else(failed)?;
    if !root.is_absolute() || !plain_dir(parent) {
        return Err(failed());
    }
    fs::create_dir(&root)
        .or_else(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Ok(())
            } else {
                Err(e)
            }
        })
        .map_err(|_| failed())?;
    if !plain_dir(&root) {
        return Err(failed());
    }
    tempfile::Builder::new()
        .prefix("session-")
        .tempdir_in(root)
        .map_err(|_| failed())
}

fn plain_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !is_reparse_point(&m))
}
