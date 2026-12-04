// 职责：在主窗口内提供引导状态、工具自检与单层空目录创建。
// 输入：已验证的冒烟模式、共享媒体引擎、Rclone 搜索路径或用户选定的目录与名称。
// 输出：轻量状态、经校验的显示路径或中文错误；不放行资产域、不扫描。
use std::{
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
};

use serde::Serialize;
use tauri::{AppHandle, State, WebviewWindow};
use ts_rs::TS;

use crate::{
    cancel::CancelToken,
    folders::{
        self,
        paths::{self, PinnedDir},
    },
    media::{
        ignore_rules::is_ignored_path,
        paths::{reject_private_overlap, validate_root},
    },
    media_engine::MediaEngine,
    models::IpcError,
    sync::rclone::RcloneStorageProvider,
};

#[derive(Clone, Copy, Serialize, TS)]
pub(crate) struct OnboardingStatus {
    pub(crate) onboarding_suppressed: bool,
}

#[derive(Serialize, TS)]
pub(crate) struct OnboardingEnvironment {
    ffmpeg_available: bool,
    rclone_available: bool,
}

#[tauri::command]
pub(crate) fn onboarding_status(
    window: WebviewWindow,
    status: State<'_, OnboardingStatus>,
) -> Result<OnboardingStatus, IpcError> {
    main_only(&window)?;
    Ok(*status.inner())
}

#[tauri::command]
pub(crate) async fn probe_onboarding_environment(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<OnboardingEnvironment, IpcError> {
    main_only(&window)?;
    super::library::run_blocking(app, |state| {
        let path = std::env::var_os("PATH").unwrap_or_default();
        Ok(probe_environment(
            &state.media_engine,
            state.sidecar_dir.as_deref(),
            &path,
        ))
    })
    .await
}

fn probe_environment(
    engine: &MediaEngine,
    sidecar: Option<&Path>,
    path: &OsStr,
) -> OnboardingEnvironment {
    let cancel = CancelToken::new();
    OnboardingEnvironment {
        ffmpeg_available: engine.tools(&cancel).available(),
        rclone_available: RcloneStorageProvider::find_executable(sidecar, path).is_ok(),
    }
}

#[tauri::command]
pub(crate) async fn validate_onboarding_directory(
    app: AppHandle,
    window: WebviewWindow,
    path: String,
    name: Option<String>,
) -> Result<String, IpcError> {
    main_only(&window)?;
    super::library::run_blocking(app, move |state| {
        let selected = Path::new(&path);
        if let Some(name) = name {
            return prepare_new(selected, &name, &state.data_dir).map(|(_, _, display)| display);
        }
        reject_managed_dir(selected)?;
        validate_root(selected, &state.data_dir)
            .map(|root| root.display_path)
            .map_err(|err| directory_error(err, "无法读取所选素材目录，请检查路径与权限。"))
    })
    .await
}

#[tauri::command]
pub(crate) async fn create_onboarding_directory(
    app: AppHandle,
    window: WebviewWindow,
    parent: String,
    name: String,
) -> Result<String, IpcError> {
    main_only(&window)?;
    super::library::run_blocking(app, move |state| {
        folders::serialized(state, || {
            create_directory(Path::new(&parent), &name, &state.data_dir)
        })
    })
    .await
}

fn prepare_new(
    parent: &Path,
    name: &str,
    data_dir: &Path,
) -> Result<(PinnedDir, PathBuf, String), IpcError> {
    paths::name(name).map_err(|_| {
        IpcError::new(
            "onboarding_invalid_name",
            "目录名称无效，请使用普通的单层文件夹名称。",
        )
    })?;
    reject_managed_dir(parent)?;
    let pinned = PinnedDir::existing(parent)
        .map_err(|err| directory_error(err, "父目录不存在、无法访问或不是普通文件夹。"))?;
    let target = pinned.path.join(name);
    reject_managed_dir(&target)?;
    reject_private_overlap(&target, data_dir)
        .map_err(|err| directory_error(err, "目标目录不能与 ClipEX 私有数据重叠。"))?;
    if paths::present(&target).map_err(create_error)? {
        return Err(already_exists());
    }
    let display = parent.join(name).to_string_lossy().into_owned();
    Ok((pinned, target, display))
}

fn create_directory(parent: &Path, name: &str, data_dir: &Path) -> Result<String, IpcError> {
    let (_pinned, target, display) = prepare_new(parent, name, data_dir)?;
    // create_dir is atomic with respect to a competing creation; never reuse or overwrite a path.
    fs::create_dir(target).map_err(create_error)?;
    Ok(display)
}

fn reject_managed_dir(path: &Path) -> Result<(), IpcError> {
    if is_ignored_path(path, true) || path.components().any(|part| {
        matches!(part, Component::Normal(name) if [folders::TRASH_DIR, "$Recycle.Bin", "System Volume Information"]
            .iter().any(|reserved| name.eq_ignore_ascii_case(reserved)))
    }) {
        return Err(IpcError::new("onboarding_reserved_directory", "不能使用回收区、系统或历史元数据目录。"));
    }
    Ok(())
}

fn main_only(window: &WebviewWindow) -> Result<(), IpcError> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(IpcError::new("forbidden", "新手引导仅在主窗口可用。"))
    }
}

fn directory_error(mut err: IpcError, message: &str) -> IpcError {
    err.message = message.to_owned();
    err
}

fn already_exists() -> IpcError {
    IpcError::new(
        "onboarding_directory_exists",
        "此位置已有同名文件或文件夹，请换一个名称。",
    )
}

fn create_error(err: io::Error) -> IpcError {
    match err.kind() {
        io::ErrorKind::AlreadyExists => already_exists(),
        io::ErrorKind::PermissionDenied => IpcError::new(
            "onboarding_directory_denied",
            "没有此位置的写入权限，请更换父目录。",
        ),
        _ => IpcError::new(
            "onboarding_directory_io",
            "无法创建目录，请检查父目录与磁盘状态后重试。",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let data = root.join("private");
        fs::create_dir(&data).unwrap();
        (temp, root, data)
    }

    #[test]
    fn creates_only_one_new_empty_directory() {
        let (_temp, root, data) = fixture();
        let name = "素材库";
        let dest = root.join(name);
        assert_eq!(prepare_new(&root, name, &data).unwrap().1, dest);
        assert!(!dest.exists());
        let path = create_directory(&root, name, &data).unwrap();
        assert_eq!(Path::new(&path), dest);
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        assert_eq!(
            create_directory(&root, name, &data).unwrap_err().code,
            "onboarding_directory_exists"
        );
        assert!(create_directory(&root.join("missing"), name, &data).is_err());
        assert!(!root.join("missing").exists());
    }

    #[test]
    fn rejects_illegal_names_and_existing_files_without_modifying_them() {
        let (_temp, root, data) = fixture();
        for name in [
            "",
            "..",
            "a/b",
            "bad:name",
            "COM1.txt",
            "trailing.",
            folders::TRASH_DIR,
        ] {
            assert_eq!(
                create_directory(&root, name, &data).unwrap_err().code,
                "onboarding_invalid_name"
            );
        }
        let original = root.join("original");
        fs::write(&original, b"keep").unwrap();
        assert_eq!(
            create_directory(&root, "original", &data).unwrap_err().code,
            "onboarding_directory_exists"
        );
        assert_eq!(fs::read(&original).unwrap(), b"keep");
    }

    #[test]
    fn does_not_create_under_private_or_managed_storage() {
        let (_temp, root, data) = fixture();
        assert!(create_directory(&data, "other", &data).is_err());
        let trash = root.join(folders::TRASH_DIR);
        fs::create_dir(&trash).unwrap();
        assert!(create_directory(&trash, "other", &data).is_err());
        assert_eq!(fs::read_dir(&trash).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&data).unwrap().count(), 0);
    }

    #[test]
    fn onboarding_respects_shared_engine_failure_without_affecting_rclone() {
        let (_temp, root, data) = fixture();
        let config = data.join("media-engine.json");
        fs::write(&config, b"invalid config").unwrap();
        let engine = MediaEngine::open(&data, None);
        fs::write(root.join("rclone.exe"), b"presence-only fixture").unwrap();
        let result = probe_environment(&engine, Some(&root), OsStr::new(""));
        assert!(!result.ffmpeg_available);
        assert!(result.rclone_available);
        assert_eq!(fs::read(config).unwrap(), b"invalid config");
    }
}
