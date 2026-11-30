// 职责：最小 COM IDropSource 实现：Esc 或按下右键取消，主键松开即放下，使用系统默认拖拽光标。
// 输入：OLE DoDragDrop 模态循环回调的 Esc 状态与 MK_* 键位标志（逻辑主键）。
// 输出：堆上引用计数对象的裸接口指针；仅在发起拖拽的 STA 线程使用，最后一次 Release 释放。
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::core::{IUnknown_Vtbl, BOOL, GUID, HRESULT, IID_IUnknown};
use windows_sys::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_NOINTERFACE, E_POINTER,
    S_OK,
};
use windows_sys::Win32::System::Ole::DROPEFFECT;
use windows_sys::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};

const IID_IDROPSOURCE: GUID = GUID::from_u128(0x00000121_0000_0000_c000_000000000046);

#[repr(C)]
struct DropSourceVtbl {
    base: IUnknown_Vtbl,
    query_continue_drag: unsafe extern "system" fn(*mut c_void, BOOL, MODIFIERKEYS_FLAGS) -> HRESULT,
    give_feedback: unsafe extern "system" fn(*mut c_void, DROPEFFECT) -> HRESULT,
}

#[repr(C)]
struct DropSource {
    vtbl: &'static DropSourceVtbl,
    refs: AtomicU32,
}

static VTBL: DropSourceVtbl = DropSourceVtbl {
    base: IUnknown_Vtbl {
        QueryInterface: query_interface,
        AddRef: add_ref,
        Release: release,
    },
    query_continue_drag,
    give_feedback,
};

/// Owned reference to the drop source; releasing it drops our count (OLE holds its own refs).
pub(super) struct DropSourcePtr(*mut c_void);

impl DropSourcePtr {
    pub(super) fn new() -> Self {
        let object = Box::new(DropSource {
            vtbl: &VTBL,
            refs: AtomicU32::new(1),
        });
        Self(Box::into_raw(object).cast())
    }

    pub(super) fn as_raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for DropSourcePtr {
    fn drop(&mut self) {
        // SAFETY: self.0 came from DropSourcePtr::new and this wrapper owns exactly one reference.
        unsafe {
            release(self.0);
        }
    }
}

/// Pure decision used by QueryContinueDrag. The key state reflects the logical buttons, so a
/// left-handed (swapped) mouse still drags with its primary button.
pub(super) fn continue_decision(escape: bool, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
    if escape || keys & MK_RBUTTON != 0 {
        DRAGDROP_S_CANCEL
    } else if keys & MK_LBUTTON == 0 {
        DRAGDROP_S_DROP
    } else {
        S_OK
    }
}

fn same_guid(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    if same_guid(iid, &IID_IUnknown) || same_guid(iid, &IID_IDROPSOURCE) {
        add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    let object = &*(this as *const DropSource);
    object.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    let remaining = {
        let object = &*(this as *const DropSource);
        object.refs.fetch_sub(1, Ordering::AcqRel) - 1
    };
    if remaining == 0 {
        drop(Box::from_raw(this as *mut DropSource));
    }
    remaining
}

unsafe extern "system" fn query_continue_drag(
    _this: *mut c_void,
    escape: BOOL,
    keys: MODIFIERKEYS_FLAGS,
) -> HRESULT {
    continue_decision(escape != 0, keys)
}

unsafe extern "system" fn give_feedback(_this: *mut c_void, _effect: DROPEFFECT) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continue_drag_truth_table() {
        assert_eq!(continue_decision(false, MK_LBUTTON), S_OK);
        assert_eq!(continue_decision(false, 0), DRAGDROP_S_DROP);
        assert_eq!(continue_decision(true, MK_LBUTTON), DRAGDROP_S_CANCEL);
        assert_eq!(continue_decision(false, MK_LBUTTON | MK_RBUTTON), DRAGDROP_S_CANCEL);
        assert_eq!(continue_decision(true, 0), DRAGDROP_S_CANCEL);
    }

    #[test]
    fn com_identity_and_reference_counting() {
        let source = DropSourcePtr::new();
        let raw = source.as_raw();
        let mut out = std::ptr::null_mut();
        // SAFETY: raw is a live DropSource; every successful QueryInterface is balanced by Release.
        unsafe {
            let vtbl = &**(raw as *const *const DropSourceVtbl);
            assert_eq!((vtbl.base.QueryInterface)(raw, &IID_IDROPSOURCE, &mut out), S_OK);
            assert_eq!(out, raw);
            assert_eq!((vtbl.base.QueryInterface)(raw, &IID_IUnknown, &mut out), S_OK);
            assert_eq!((vtbl.base.Release)(raw), 2);
            assert_eq!((vtbl.base.Release)(raw), 1);
            let other = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
            assert_eq!((vtbl.base.QueryInterface)(raw, &other, &mut out), E_NOINTERFACE);
            assert!(out.is_null());
            assert_eq!((vtbl.give_feedback)(raw, 1), DRAGDROP_S_USEDEFAULTCURSORS);
            assert_eq!((vtbl.query_continue_drag)(raw, 0, MK_LBUTTON), S_OK);
        }
        drop(source);
    }
}
