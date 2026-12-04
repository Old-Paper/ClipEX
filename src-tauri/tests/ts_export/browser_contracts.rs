// 职责：核对浏览器 v2 IPC 与事件生成绑定的字段与泄露边界。
// 输入：生产 ts-rs 导出的 TypeScript 绑定目录。
// 输出：tab / epoch、布局确认、主素材选择与终态回归断言。
use std::path::Path;

pub(super) fn assert_browser_contracts(out: &Path) {
    for (name, fields) in [
        (
            "PortalWorkspaceView",
            &[
                "active_tab_id: string | null",
                "workspace_epoch: string",
                "revision: number",
                "tabs: Array<PortalTabView>",
                "queue: Array<PortalDownloadView>",
                "status: PortalViewportStatus",
                "diagnostic: PortalDiagnostic | null",
                "guard_process: string | null",
            ][..],
        ),
        (
            "PortalTabView",
            &[
                "tab_id: string",
                "kind: PortalTabKind",
                "site_id: string | null",
                "url: string | null",
                "suspended: boolean",
                "status: PortalViewportStatus",
                "can_go_back: boolean",
                "can_go_forward: boolean",
                "last_active_seq: number",
            ],
        ),
        ("PortalTabKind", &[r#""start" | "web""#]),
        (
            "PortalViewportStatus",
            &[r#""sleeping" | "booting" | "ready" | "error" | "guard_paused""#],
        ),
        (
            "PortalDiagnostic",
            &["stage: string", "code: string", "message: string"],
        ),
        (
            "PortalLayoutAck",
            &["tab_id: string", "layout_seq: number", "visible: boolean"],
        ),
        (
            "PortalTargetAck",
            &[
                "tab_id: string",
                "target_rev: number",
                "selection_seq: number",
            ],
        ),
        (
            "SnifferPage",
            &[
                "tab_id: string",
                "epoch: string",
                "page: string",
                "items: Array<SnifferItem>",
                "primary_key: string | null",
                "revision: number",
            ],
        ),
        (
            "SnifferChange",
            &[
                "tab_id: string",
                "epoch: string",
                "revision: number",
                "page: SnifferPage | null",
            ],
        ),
        (
            "SnifferDownloadRequest",
            &[
                "tab_id: string",
                "epoch: string",
                "key: string",
                "destination: PortalDestination",
                "target_rev: number",
                "request_id: string",
            ],
        ),
        (
            "PortalDirectRequest",
            &[
                "tab_id: string",
                "epoch: string",
                "key: string",
                "target_rev: number",
                "request_id: string",
            ],
        ),
        (
            "PortalJobStatus",
            &[
                "tab_id: string",
                "epoch: string",
                "request_id: string",
                "state: PortalJobState",
                "asset_id: string | null",
                "code: string | null",
                "message: string | null",
            ],
        ),
        (
            "PortalJobState",
            &[r#""accepted" | "downloading" | "saved" | "duplicate" | "failed""#],
        ),
    ] {
        let text = std::fs::read_to_string(out.join(format!("{name}.ts"))).unwrap();
        for field in fields {
            assert!(text.contains(field), "{name} lacks {field}: {text}");
        }
        for forbidden in [
            "active_site_id",
            "candidates",
            "token",
            "abs_path",
            "native_path",
        ] {
            assert!(!text.contains(forbidden), "{name} exposes {forbidden}");
        }
        if name == "PortalDirectRequest" {
            assert!(!text.contains("destination") && !text.contains("url:"));
        }
    }
}
