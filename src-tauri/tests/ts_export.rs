// 职责：通过 ts-rs 把 models.rs 的契约导出到 src/types/generated/ 并核对产物。
// 输入：clipex_lib::models::export_bindings 与 CARGO_MANIFEST_DIR。
// 输出：生成的 .ts 文件（由 ts-rs 写入头部）与存在性/内容断言；不手改生成物。
use std::path::PathBuf;

#[path = "ts_export/contracts.rs"]
mod contracts;
#[path = "ts_export/browser_contracts.rs"]
mod browser_contracts;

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
    "SyncPhase",
    "SyncState",
    "SyncStatus",
    "SyncProgress",
    "SyncProgressPhase",
    "HealthStatus",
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
fn export_ts_bindings_to_frontend() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/types/generated");
    clipex_lib::models::export_bindings(&out).expect("ts-rs export failed");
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
    contracts::assert_contracts(&out);
    browser_contracts::assert_browser_contracts(&out);
}
