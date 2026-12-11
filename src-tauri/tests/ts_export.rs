// 职责：隔离导出 ts-rs 契约，与前端绑定逐文件对比。
// 输入：Rust 共享类型、已签入绑定与可选的 CLIPEX_EXPORT_TS 刷新开关。
// 输出：无漂移断言；显式刷新时才更新前端生成文件。
use std::path::PathBuf;

#[path = "ts_export/browser_contracts.rs"]
mod browser_contracts;
#[path = "ts_export/contracts.rs"]
mod contracts;

const EXPECTED: &[&str] = &[
    "McpConfig",
    "McpStatus",
    "McpClientConfig",
    "McpBatchSummary",
    "AiProviderKind",
    "AiProviderPreset",
    "AiSearchRequest",
    "AiSearchMode",
    "AiSearchResult",
    "AiSearchHit",
    "AiExpansion",
    "AiFacet",
    "AiFacets",
    "AiConfigUpdate",
    "AiConfigView",
    "AiConnectionResult",
    "AiStatus",
    "AssetAi",
    "AiQueuePhase",
    "AiQueueView",
    "AiQueueAction",
    "Asset",
    "Note",
    "AssetCardView",
    "CopyrightStatus",
    "SetAssetCopyrightStatusesRequest",
    "MediaType",
    "ThumbStatus",
    "AppSettings",
    "UpdateSettingsView",
    "UpdateRelease",
    "UpdateCheckResult",
    "OnboardingPreferences",
    "OnboardingStatus",
    "OnboardingEnvironment",
    "NetworkProxyConfig",
    "SyncConfig",
    "MemoryTier",
    "SyncMode",
    "ProxyMode",
    "SyncAction",
    "SyncConfigUpdate",
    "SyncConfigView",
    "SyncConflictInfo",
    "BisyncState",
    "BisyncReason",
    "BisyncHealth",
    "BisyncPreparation",
    "SyncMediaConflict",
    "SyncMediaConflictChoice",
    "SyncMediaConflictResolution",
    "SyncPhase",
    "SyncState",
    "SyncStatus",
    "SyncProgress",
    "SyncProgressPhase",
    "HealthStatus",
    "MediaEngineHealth",
    "MediaToolHealth",
    "MediaEngineSource",
    "MediaToolKind",
    "MediaToolFailure",
    "GuardStatus",
    "IpcError",
    "ImportDropResult",
    "RootInfo",
    "FolderNode",
    "AssetEdit",
    "AssetEditValue",
    "AssetEditReceipt",
    "AssetMoveReplay",
    "SubfolderCover",
    "SubfolderCoverKind",
    "FolderMutationResult",
    "TrashMutationResult",
    "TrashKind",
    "TrashEntry",
    "ScanSummary",
    "AssetCardQuery",
    "AssetSortField",
    "AssetSortDir",
    "CardMediaKind",
    "CardRightsFilter",
    "ImportedWithin",
    "AssetCardPage",
    "AssetPathInfo",
    "RuntimePaths",
    "PreviewMode",
    "PlaybackRoute",
    "VideoPreviewRequest",
    "VideoPreviewSession",
    "StillPreview",
    "DragOutcome",
    "DragEffect",
    "AssetDetail",
    "AssetRights",
    "AssetRightsView",
    "RightsRule",
    "EffectiveRightsBadge",
    "ManualLicenseStatus",
    "LicenseStatus",
    "SaveAssetRightsRequest",
    "AssetMediaSpecs",
    "AudioStreamSpecs",
    "LabColor",
    "NoteSaveResult",
    "NoteWriteResult",
    "TagSummary",
    "PortalSite",
    "PortalViewport",
    "PortalMode",
    "PortalNavigation",
    "PortalTabView",
    "PortalTabKind",
    "PortalLayoutAck",
    "PortalTargetAck",
    "PortalDirectRequest",
    "PortalJobStatus",
    "PortalJobState",
    "SnifferChange",
    "PortalTargets",
    "PortalDestination",
    "PortalDownloadView",
    "PortalArchiveRequest",
    "PortalWorkspaceView",
    "PortalViewportStatus",
    "PortalDiagnostic",
    "PortalContentKind",
    "PortalDirectoryMemory",
    "PortalInboxCount",
    "PortalChange",
    "SnifferDownloadRequest",
    "SnifferItem",
    "SnifferKind",
    "SnifferPage",
    "MediaMetadataUpdate",
    "MediaEnrichmentStatus",
];

#[test]
fn bisync_wire_states_and_choices_are_explicit() {
    use clipex_lib::models::{
        BisyncHealth, BisyncPreparation, BisyncReason, BisyncState, SyncMediaConflictChoice,
        SyncMediaConflictResolution,
    };
    use serde_json::{from_value, json, to_value};

    assert_eq!(
        to_value(BisyncHealth {
            state: BisyncState::NeedsRecovery,
            reason: BisyncReason::UnsafeWorkspace,
            confirmation: None,
        })
        .unwrap(),
        json!({"state": "needs_recovery", "reason": "unsafe_workspace", "confirmation": null}),
    );
    assert_eq!(
        from_value::<BisyncPreparation>(json!("initialize")).unwrap(),
        BisyncPreparation::Initialize,
    );
    assert!(from_value::<BisyncPreparation>(json!(null)).is_err());
    assert!(from_value::<SyncMediaConflictResolution>(json!({}))
        .unwrap()
        .choice
        .is_none());
    assert_eq!(
        from_value::<SyncMediaConflictResolution>(json!({"choice": "keep_both"}))
            .unwrap()
            .choice,
        Some(SyncMediaConflictChoice::KeepBoth),
    );
}

#[test]
fn export_ts_bindings_to_frontend() {
    let checkout = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/types/generated");
    let isolated = tempfile::tempdir().expect("create binding export directory");
    let out = isolated.path();
    clipex_lib::models::export_bindings(out).expect("ts-rs export failed");
    for name in EXPECTED {
        let file = out.join(format!("{name}.ts"));
        let text =
            std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        assert!(text.contains("ts-rs"), "{name}.ts lacks generator header");
        assert!(
            text.contains(&format!("export type {name}")),
            "{name}.ts lacks export"
        );
    }
    let mut present: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    present.sort();
    let mut expected: Vec<String> = EXPECTED.iter().map(|name| format!("{name}.ts")).collect();
    expected.sort();
    assert_eq!(present, expected);
    contracts::assert_contracts(out);
    browser_contracts::assert_browser_contracts(out);

    if std::env::var_os("CLIPEX_EXPORT_TS").is_some_and(|flag| flag == "1") {
        for name in &expected {
            std::fs::copy(out.join(name), checkout.join(name)).expect("refresh binding");
        }
    }
    let mut checked_in: Vec<_> = std::fs::read_dir(&checkout)
        .expect("read checked-in bindings")
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    checked_in.sort();
    assert_eq!(checked_in, expected, "checked-in binding file list drifted");
    for name in expected {
        let generated = std::fs::read_to_string(out.join(&name)).unwrap();
        let checked_in = std::fs::read_to_string(checkout.join(&name)).unwrap();
        assert_eq!(
            generated,
            checked_in.replace("\r\n", "\n"),
            "binding drift: {name}"
        );
    }
}
