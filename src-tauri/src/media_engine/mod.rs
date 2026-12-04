// 职责：维护每个应用实例唯一的媒体工具配置及健康快照。
// 输入：本机私有配置、安装侧车目录、受控文件选择及显式刷新。
// 输出：所有媒体任务共用的已验证路径；取消和写入失败不污染缓存。
mod resolve;
#[cfg(test)]
mod tests;
use crate::{cancel::CancelToken, media::probe::MediaTools, models::*};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    ffmpeg: Option<PathBuf>,
    ffprobe: Option<PathBuf>,
    #[serde(flatten)]
    extra: ExtraJson,
}

struct Current {
    config: Option<Config>,
    snapshot: Option<MediaEngineHealth>,
}

pub(crate) struct MediaEngine {
    config_file: PathBuf,
    sidecar: Option<PathBuf>,
    current: Mutex<Current>,
}

impl MediaEngine {
    pub(crate) fn open(data: &Path, sidecar: Option<PathBuf>) -> Self {
        let config_file = data.join("media-engine.json");
        let config = match fs::read(&config_file) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(Config::default()),
            Err(_) => None,
        };
        Self {
            config_file,
            sidecar,
            current: Mutex::new(Current {
                config,
                snapshot: None,
            }),
        }
    }

    pub(crate) fn tools(&self, cancel: &CancelToken) -> MediaTools {
        if cancel.is_cancelled() {
            return MediaTools::default();
        }
        paths(&self.health(cancel, false))
    }

    pub(crate) fn health(&self, cancel: &CancelToken, refresh: bool) -> MediaEngineHealth {
        let mut current = self.current.lock().unwrap();
        if !refresh {
            if let Some(snapshot) = &current.snapshot {
                return snapshot.clone();
            }
        }
        let health = inspect(
            current.config.as_ref(),
            self.sidecar.as_deref(),
            &std::env::var_os("PATH").unwrap_or_default(),
            cancel,
        );
        if !cancel.is_cancelled() {
            current.snapshot = Some(health.clone());
        }
        health
    }

    pub(crate) fn configure(
        &self,
        selection: Option<(MediaToolKind, PathBuf)>,
    ) -> Result<MediaEngineHealth, IpcError> {
        let mut current = self.current.lock().unwrap();
        let mut config = current.config.clone().unwrap_or_default();
        if let Some((tool, path)) = selection {
            if !resolve::valid_path(tool, &path) {
                return Err(IpcError::new(
                    "invalid_media_tool",
                    format!(
                        "请选择本机的 {}{}。",
                        tool.name(),
                        std::env::consts::EXE_SUFFIX
                    ),
                ));
            }
            if current.config.is_none() {
                return Err(IpcError::new(
                    "invalid_media_config",
                    "配置损坏，请先恢复内置侧车。",
                ));
            }
            match tool {
                MediaToolKind::Ffmpeg => config.ffmpeg = Some(path),
                MediaToolKind::Ffprobe => config.ffprobe = Some(path),
            }
        } else {
            config.ffmpeg = None;
            config.ffprobe = None;
        }
        let data = self.config_file.parent().expect("private data directory");
        let save = || -> io::Result<()> {
            let mut temp = tempfile::NamedTempFile::new_in(data)?;
            temp.write_all(&serde_json::to_vec_pretty(&config)?)?;
            temp.as_file().sync_all()?;
            temp.persist(&self.config_file)?;
            Ok(())
        };
        save().map_err(|_| {
            IpcError::new(
                "media_engine_save_failed",
                "无法保存引擎配置，原设置未更改。",
            )
        })?;
        let health = inspect(
            Some(&config),
            self.sidecar.as_deref(),
            &std::env::var_os("PATH").unwrap_or_default(),
            &CancelToken::new(),
        );
        current.config = Some(config);
        current.snapshot = Some(health.clone());
        Ok(health)
    }
}

fn inspect(
    config: Option<&Config>,
    sidecar: Option<&Path>,
    path: &OsStr,
    cancel: &CancelToken,
) -> MediaEngineHealth {
    let check = |kind, custom| {
        if config.is_some() {
            resolve::resolve(kind, custom, sidecar, path, cancel)
        } else {
            resolve::failure(
                MediaEngineSource::None,
                None,
                MediaToolFailure::InvalidConfiguration,
            )
        }
    };
    let ffmpeg = check(
        MediaToolKind::Ffmpeg,
        config.and_then(|c| c.ffmpeg.as_deref()),
    );
    let ffprobe = check(
        MediaToolKind::Ffprobe,
        config.and_then(|c| c.ffprobe.as_deref()),
    );
    let ready = ffmpeg.available && ffprobe.available;
    let message = if ready {
        "两项工具均已就绪。"
    } else {
        "部分媒体功能不可用，请检查以下工具。"
    }
    .into();
    MediaEngineHealth {
        ffmpeg,
        ffprobe,
        ready,
        message,
    }
}

fn paths(health: &MediaEngineHealth) -> MediaTools {
    let path = |tool: &MediaToolHealth| {
        tool.path
            .as_ref()
            .filter(|_| tool.available)
            .map(PathBuf::from)
    };
    MediaTools {
        ffmpeg: path(&health.ffmpeg),
        ffprobe: path(&health.ffprobe),
    }
}

pub(crate) fn automatic_tools(
    sidecar: Option<&Path>,
    path: &OsStr,
    cancel: &CancelToken,
) -> MediaTools {
    paths(&inspect(Some(&Config::default()), sidecar, path, cancel))
}
