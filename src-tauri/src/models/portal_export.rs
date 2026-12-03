// 职责：导出素材网和浏览器领域具名 DTO，写入项目头注释。
// 输入：本 crate 的 serde + ts-rs 契约、生成目录。
// 输出：主窗口使用的 TypeScript 绑定，不复制协议字段。
use std::{fs, path::Path};
use ts_rs::TS;

use super::{
    PortalArchiveRequest, PortalChange, PortalDirectRequest, PortalDirectoryMemory,
    PortalInboxCount, PortalJobStatus, PortalLayoutAck, PortalMode, PortalNavigation, PortalSite,
    PortalTargetAck, PortalTargets, PortalViewport, PortalWorkspaceView, SnifferChange,
    SnifferDownloadRequest, SnifferPage,
};

pub(super) fn export(out: &Path) -> Result<(), ts_rs::ExportError> {
    PortalWorkspaceView::export_all_to(out)?;
    PortalMode::export_all_to(out)?;
    PortalSite::export_all_to(out)?;
    PortalNavigation::export_all_to(out)?;
    PortalViewport::export_all_to(out)?;
    PortalTargets::export_all_to(out)?;
    PortalArchiveRequest::export_all_to(out)?;
    PortalChange::export_all_to(out)?;
    PortalDirectoryMemory::export_all_to(out)?;
    PortalInboxCount::export_all_to(out)?;
    PortalLayoutAck::export_all_to(out)?;
    PortalTargetAck::export_all_to(out)?;
    SnifferPage::export_all_to(out)?;
    SnifferDownloadRequest::export_all_to(out)?;
    SnifferChange::export_all_to(out)?;
    PortalDirectRequest::export_all_to(out)?;
    PortalJobStatus::export_all_to(out)?;
    for (name, duty) in [
        ("PortalWorkspaceView", "显示素材网工作区状态"),
        ("PortalViewportStatus", "标识原生素材网生命周期"),
        ("PortalDiagnostic", "显示脱敏的原生素材网诊断"),
        ("PortalMode", "选择下载归档模式"),
        ("PortalSite", "选择已核验的素材网站点"),
        ("PortalNavigation", "选择原生浏览器导航操作"),
        ("PortalViewport", "定位子视图的 CSS 像素矩形"),
        ("PortalTargets", "选择媒体类别归档目标"),
        ("PortalDestination", "定位挂载库内的归档目录"),
        ("PortalArchiveRequest", "提交归档选项"),
        ("PortalChange", "通知主窗口刷新浏览和索引状态"),
        ("PortalTabView", "保留轻量浏览快照"),
        ("PortalDownloadView", "显示待归档下载摘要"),
        ("PortalContentKind", "标识归档内容类别"),
        ("PortalDirectoryMemory", "读取已显式选择的目录记忆"),
        ("PortalInboxCount", "报告在线库的未分类素材数"),
        ("PortalTabKind", "区分起始页与网页标签"),
        ("PortalLayoutAck", "确认原生视口应用的布局序号"),
        ("PortalTargetAck", "确认直下目录选择与授权修订"),
    ] {
        header(out, name, duty, "素材网 IPC")?;
    }
    for name in [
        "SnifferKind",
        "SnifferItem",
        "SnifferPage",
        "SnifferDownloadRequest",
        "SnifferChange",
        "PortalDirectRequest",
        "PortalJobStatus",
        "PortalJobState",
    ] {
        header(out, name, "展示嗅探资源或提交下载", "素材网嗅探 IPC")?;
    }
    Ok(())
}

fn header(out: &Path, name: &str, duty: &str, domain: &str) -> std::io::Result<()> {
    let path = out.join(format!("{name}.ts"));
    let generated = fs::read_to_string(&path)?;
    fs::write(path, format!(
        "// 职责：{duty}。\n// 输入：Rust {domain} 契约。\n// 输出：ts-rs 生成的 TypeScript 类型。\n{generated}"
    ))
}
