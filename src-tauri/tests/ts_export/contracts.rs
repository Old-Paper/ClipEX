// 职责：核对生成的类型字段、敏感数据隔离和头注释。
// 输入：ts-rs 写入绑定的输出目录。
// 输出：每项导出契约变化的回归断言。
use std::path::Path;

pub(super) fn assert_contracts(out: &Path) {
    for name in [
        "McpConfig",
        "McpStatus",
        "McpClientConfig",
        "McpBatchSummary",
    ] {
        let text = std::fs::read_to_string(out.join(format!("{name}.ts"))).unwrap();
        assert!(text.starts_with("// 职责："));
        assert!(text.lines().nth(1).unwrap().starts_with("// 输入："));
        assert!(text.lines().nth(2).unwrap().starts_with("// 输出："));
        assert!(!text.contains("Authorization") && !text.contains(" token:"));
        assert_eq!(
            text.contains("client_config: string"),
            name == "McpClientConfig"
        );
    }
    let ai = std::fs::read_to_string(out.join("AiConfigView.ts")).unwrap();
    assert!(ai.contains("has_api_key: boolean"));
    assert!(ai.contains("api_key_tail: string | null"));
    assert!(!ai.contains(", api_key:"));
    assert!(ai.contains("preset: AiProviderPreset | null"));
    assert!(ai.contains("disable_thinking: boolean"));
    assert!(ai.contains("batch_interval_ms: number"));
    let ai_update = std::fs::read_to_string(out.join("AiConfigUpdate.ts")).unwrap();
    assert!(ai_update.contains("batch_interval_ms?: number | null"));
    let search = std::fs::read_to_string(out.join("AiSearchRequest.ts")).unwrap();
    assert!(search.contains("query: AssetCardQuery"));
    assert!(search.contains("mode: AiSearchMode"));
    assert!(search.contains("expansion: AiExpansion | null"));
    let mode = std::fs::read_to_string(out.join("AiSearchMode.ts")).unwrap();
    assert!(mode.contains(r#""local" | "semantic""#));
    let asset = std::fs::read_to_string(out.join("Asset.ts")).unwrap();
    assert!(asset.contains("size_bytes: string"), "{asset}");
    assert!(asset.contains("updated_at: number"));
    let settings = std::fs::read_to_string(out.join("AppSettings.ts")).unwrap();
    assert!(settings.contains("onboarding_completed: boolean"));
    assert!(settings.contains("ignore_sidecar_files: boolean"));
    let preferences = std::fs::read_to_string(out.join("OnboardingPreferences.ts")).unwrap();
    assert!(preferences.contains("close_to_tray: boolean"));
    assert!(preferences.contains("ignore_sidecar_files: boolean"));
    let status = std::fs::read_to_string(out.join("OnboardingStatus.ts")).unwrap();
    assert!(status.contains("onboarding_suppressed: boolean"));
    let env = std::fs::read_to_string(out.join("OnboardingEnvironment.ts")).unwrap();
    assert!(env.contains("ffmpeg_available: boolean"));
    assert!(env.contains("rclone_available: boolean"));
    assert!(
        !settings.contains("extra:"),
        "flattened extra map must stay Rust-only"
    );
    for name in [
        "AppSettings",
        "SyncConfig",
        "SyncConfigView",
        "SyncStatus",
        "SyncConflictInfo",
    ] {
        let text = std::fs::read_to_string(out.join(format!("{name}.ts"))).unwrap();
        for secret in [
            "oauth_client_secret:",
            "oauth_client_secret?",
            "refresh_token",
            "access_token",
        ] {
            assert!(
                !text.contains(secret),
                "{name}: {secret} must never be in an output type"
            );
        }
    }
    for name in [
        "AppSettings",
        "OnboardingPreferences",
        "OnboardingStatus",
        "OnboardingEnvironment",
        "SyncPhase",
        "SyncStatus",
        "ImportDropResult",
        "MediaEnrichmentStatus",
        "MediaMetadataUpdate",
        "VideoPreviewRequest",
        "VideoPreviewSession",
        "StillPreview",
        "AssetMediaSpecs",
        "AudioStreamSpecs",
        "AssetRights",
        "LicenseStatus",
        "SaveAssetRightsRequest",
        "PortalContentKind",
        "PortalDirectoryMemory",
        "PortalInboxCount",
        "PlaybackRoute",
        "PreviewMode",
    ] {
        let text = std::fs::read_to_string(out.join(format!("{name}.ts"))).unwrap();
        for (line, prefix) in text.lines().zip(["// 职责：", "// 输入：", "// 输出："]) {
            assert!(line.starts_with(prefix), "{name}.ts lacks {prefix}");
        }
        for (index, line) in text.lines().enumerate() {
            assert_eq!(
                line,
                line.trim_end(),
                "{name}.ts:{}: trailing whitespace",
                index + 1
            );
        }
    }
    let session = std::fs::read_to_string(out.join("VideoPreviewSession.ts")).unwrap();
    for field in [
        "audio_only: boolean",
        "cover_data_url: string | null",
        "transcode_error: IpcError | null",
    ] {
        assert!(session.contains(field), "{session}");
    }
    let status = std::fs::read_to_string(out.join("SyncStatus.ts")).unwrap();
    assert!(status.contains("last_error_phase: SyncPhase | null"));
    assert!(status.contains("progress: SyncProgress | null"));
    assert!(status.contains("folder_order_revision: number"));
    let progress = std::fs::read_to_string(out.join("SyncProgress.ts")).unwrap();
    assert!(progress.contains("done_bytes: number"));
    assert!(progress.contains("percent: number | null"));
    let view = std::fs::read_to_string(out.join("SyncConfigView.ts")).unwrap();
    assert!(view.contains("has_client_secret: boolean"));
    let input = std::fs::read_to_string(out.join("SyncConfigUpdate.ts")).unwrap();
    assert!(input.contains("oauth_client_secret?:"));
    assert!(!input.contains("refresh_token"));
    let scan = std::fs::read_to_string(out.join("ScanSummary.ts")).unwrap();
    assert!(scan.contains("removed_ignored: number"), "{scan}");
    let paths = std::fs::read_to_string(out.join("RuntimePaths.ts")).unwrap();
    assert!(paths.contains("thumbs_root_dir: string"), "{paths}");
    let outcome = std::fs::read_to_string(out.join("DragOutcome.ts")).unwrap();
    for field in [
        "effect: DragEffect",
        "file_count: number",
        "elevated: boolean",
    ] {
        assert!(outcome.contains(field), "{outcome}");
    }
    let effect = std::fs::read_to_string(out.join("DragEffect.ts")).unwrap();
    assert!(
        effect.contains(r#""copied" | "cancelled" | "none""#),
        "{effect}"
    );
    assert!(
        !effect.contains("move"),
        "drag must never expose a move effect"
    );
    let folders = std::fs::read_to_string(out.join("FolderNode.ts")).unwrap();
    for field in [
        "root_id: string",
        "rel_dir: string",
        "parent_rel_dir: string | null",
        "name: string",
        "direct_count: number",
        "total_count: number",
    ] {
        assert!(folders.contains(field), "{folders}");
    }
    let query = std::fs::read_to_string(out.join("AssetCardQuery.ts")).unwrap();
    assert!(query.contains("folder_rel_path?: string | null"), "{query}");
    assert!(query.contains("include_subfolders?: boolean"), "{query}");
    for field in [
        "search_text?: string | null",
        "tag_prefix?: string | null",
        "min_rating?: number | null",
        "color_lab?: LabColor | null",
        "color_tolerance?: number | null",
        "only_with_notes?: boolean | null",
    ] {
        assert!(query.contains(field), "{query}");
    }
    for (name, fields) in [
        (
            "AssetDetail",
            &[
                "card: AssetCardView",
                "abs_path: string | null",
                "size_bytes: string",
                "video_codec: string | null",
                "note_body: string",
                "note_updated_at: number | null",
                "tags: Array<string>",
                "colors: Array<LabColor>",
            ][..],
        ),
        ("LabColor", &["l: number", "a: number", "b: number"]),
        (
            "NoteSaveResult",
            &["updated_at: number", "has_note: boolean"],
        ),
        (
            "NoteWriteResult",
            &[
                r#""status": "saved""#,
                "& NoteSaveResult",
                r#""status": "conflict""#,
                "body: string",
                "updated_at: number | null",
            ],
        ),
        ("TagSummary", &["tag: string", "asset_count: number"]),
        (
            "ImportDropResult",
            &[
                "copied: number",
                "in_place: number",
                "locked_sources: number",
                "mounted: number",
                "mounted_root_ids: Array<string>",
                "skipped: number",
                "renamed: number",
                "warnings: Array<string>",
            ],
        ),
    ] {
        let text = std::fs::read_to_string(out.join(format!("{name}.ts"))).unwrap();
        for field in fields {
            assert!(text.contains(field), "{text}");
        }
    }
    // list_tags accepts an optional rootId, but the shared dictionary response stays unscoped.
    let tags = std::fs::read_to_string(out.join("TagSummary.ts")).unwrap();
    assert!(
        !tags.contains("root_id") && !tags.contains("rootId"),
        "{tags}"
    );
    let rights = std::fs::read_to_string(out.join("AssetRights.ts")).unwrap();
    for field in [
        "license_status: ManualLicenseStatus",
        "downloaded_at: number | null",
        "certificate_text: string",
        "certificate_saved_at: number | null",
        "updated_at: number",
    ] {
        assert!(rights.contains(field), "{rights}");
    }
    for (name, fields) in [
        (
            "AssetRightsView",
            &["record: AssetRights | null", "rights_rule: RightsRule"][..],
        ),
        (
            "ManualLicenseStatus",
            &["paid_commercial", "non_commercial", "unknown"][..],
        ),
        (
            "EffectiveRightsBadge",
            &[
                "pixabay_certified",
                "free_commercial",
                "attribution_commercial",
                "paid_commercial",
                "non_commercial",
                "unverified",
            ][..],
        ),
        (
            "RightsRule",
            &[
                "effective_badge: EffectiveRightsBadge",
                "commercial_allowed: boolean | null",
                "attribution_line: string | null",
                "usage_rule: string",
            ][..],
        ),
    ] {
        let text = std::fs::read_to_string(out.join(format!("{name}.ts"))).unwrap();
        for field in fields {
            assert!(text.contains(field), "{text}");
        }
    }
    let rights_request = std::fs::read_to_string(out.join("SaveAssetRightsRequest.ts")).unwrap();
    assert!(
        rights_request.contains("certificate_text?: string"),
        "{rights_request}"
    );
    assert!(!rights_request.contains("updated_at"));
    assert!(!rights_request.contains("device_id"));
    let health = std::fs::read_to_string(out.join("HealthStatus.ts")).unwrap();
    assert!(
        !health.contains("dir"),
        "health_check must not expose local paths"
    );
}
