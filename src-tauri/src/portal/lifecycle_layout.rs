// 职责：裁决最新活动标签的原生布局。
// 输入：工作区、活动标签、布局序号、遮挡和视口。
// 输出：应用后的正文区域确认或保持隐藏。
use super::*;
pub(crate) fn resize(
    app: &AppHandle,
    epoch: &str,
    tab: &str,
    layout_seq: u32,
    viewport: PortalViewport,
    occluded: bool,
) -> Result<PortalLayoutAck, IpcError> {
    active(epoch, tab)?;
    STORE.with_borrow_mut(|state| {
        if state
            .layout_seq
            .is_some_and(|previous| (layout_seq.wrapping_sub(previous) as i32) <= 0)
        {
            return Err(stale());
        }
        state.layout_seq = Some(layout_seq);
        state.occluded = occluded || !viewport.valid();
        if viewport.valid() {
            state.viewport = viewport;
        }
        Ok(())
    })?;
    let visible = !guard(app) && show_active(app, tab)?;
    viewport_layout::validate(viewport)?;
    Ok(PortalLayoutAck {
        tab_id: tab.into(),
        layout_seq,
        visible,
    })
}

pub(super) fn show_active(app: &AppHandle, tab: &str) -> Result<bool, IpcError> {
    let job = STORE.with_borrow_mut(|state| {
        if state.tabs.active.as_deref() != Some(tab) {
            return None;
        }
        let slot = state.slots.get_mut(tab)?;
        slot.visible = false;
        Some((
            slot.native.clone()?,
            state.viewport,
            state.occluded
                || slot.pending.is_some()
                || slot.requested.is_some()
                || slot.committed.is_none(),
        ))
    });
    let Some((view, rect, hidden)) = job else {
        return Ok(false);
    };
    let visible = viewport_layout::layout(app, &view, rect, hidden).map_err(|error| {
        fail(app, tab, error.clone());
        diagnostics::ipc(error)
    })?;
    STORE.with_borrow_mut(|state| {
        if let Some(slot) = state.slots.get_mut(tab) {
            slot.visible = visible;
        }
    });
    Ok(visible)
}
