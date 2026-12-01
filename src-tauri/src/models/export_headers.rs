// 职责：为指定的生成绑定补充仓库约定的三行头部。
// 输入：已由 ts-rs 导出的 TypeScript 文件所在目录。
// 输出：保留 ts-rs 声明与提示的 TypeScript 文件。
pub(super) fn prepend(out_dir: &std::path::Path) -> Result<(), ts_rs::ExportError> {
    // Keep ts-rs declarations and its notice intact; prepend project headers on export.
    for (name, purpose, source) in [
        ("AppSettings", "定义应用设置。", "Rust 应用配置契约。"),
        (
            "OnboardingPreferences",
            "提交引导中的两项偏好。",
            "Rust 首次引导 IPC 契约。",
        ),
        (
            "OnboardingStatus",
            "返回首次引导运行状态。",
            "Rust 首次引导 IPC 契约。",
        ),
        (
            "OnboardingEnvironment",
            "返回环境工具可用性。",
            "Rust 首次引导 IPC 契约。",
        ),
        (
            "StillPreview",
            "返回静帧代理认证 URL。",
            "Rust 静帧 IPC 契约。",
        ),
        (
            "AssetMediaSpecs",
            "定义素材规格。",
            "Rust 素材详情 IPC 契约。",
        ),
        (
            "AudioStreamSpecs",
            "定义主音频流规格。",
            "Rust 素材详情 IPC 契约。",
        ),
        (
            "AssetRights",
            "返回素材版权与凭证。",
            "Rust 版权 IPC 契约。",
        ),
        (
            "AssetRightsView",
            "返回面板版权与生效规则。",
            "Rust 版权读取 IPC 契约。",
        ),
        ("RightsRule", "定义版权使用规则。", "Rust 版权规则引擎。"),
        (
            "EffectiveRightsBadge",
            "定义生效版权徽章。",
            "Rust 版权规则引擎。",
        ),
        (
            "ManualLicenseStatus",
            "定义手动许可状态。",
            "Rust 版权 IPC 契约。",
        ),
        (
            "LicenseStatus",
            "定义素材许可状态。",
            "Rust 版权 IPC 契约。",
        ),
        (
            "SaveAssetRightsRequest",
            "提交素材版权编辑。",
            "Rust 版权 IPC 契约。",
        ),
        ("PreviewMode", "定义预览资源档位。", "Rust 视频 IPC 契约。"),
        (
            "PlaybackRoute",
            "定义视频播放路线。",
            "Rust 视频 IPC 契约。",
        ),
        (
            "VideoPreviewRequest",
            "协商视频播放会话。",
            "Rust 视频 IPC 契约。",
        ),
        (
            "VideoPreviewSession",
            "返回已授权播放源。",
            "Rust 视频 IPC 契约。",
        ),
        ("SyncPhase", "定义同步处理阶段。", "Rust 同步数据契约。"),
        ("SyncProgress", "定义脱敏同步进度。", "Rust 同步数据契约。"),
        (
            "SyncProgressPhase",
            "定义进度显示阶段。",
            "Rust 同步数据契约。",
        ),
        (
            "SyncStatus",
            "定义同步状态与最近失败阶段。",
            "Rust 同步数据契约。",
        ),
        (
            "ImportDropResult",
            "报告外部文件拖入结果。",
            "Rust 拖入 IPC 契约。",
        ),
        (
            "MediaMetadataUpdate",
            "更新单条素材媒体元数据。",
            "Rust 主窗口事件契约。",
        ),
    ] {
        let path = out_dir.join(format!("{name}.ts"));
        let mut generated = std::fs::read_to_string(&path)?;
        if name == "SaveAssetRightsRequest" {
            generated = generated
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
        }
        let header = format!(
            "// 职责：{purpose}\n// 输入：{source}\n// 输出：ts-rs 生成的 TypeScript 类型。\n"
        );
        std::fs::write(path, header + &generated)?;
    }
    Ok(())
}
