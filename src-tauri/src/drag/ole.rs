// 职责：在 STA UI 线程执行 OLE DoDragDrop：Shell 数据对象承载 CF_HDROP，允许效果仅 DROPEFFECT_COPY。
// 输入：validate 输出的普通路径、主键按下检测（GetAsyncKeyState，考虑左右键互换）。
// 输出：DragEffect（copied/cancelled/none）或结构化 IpcError；COM 对象与 HGLOBAL 均在本模块内配平释放。
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::core::{IUnknown_Vtbl, BOOL, GUID, HRESULT};
use windows_sys::Win32::Foundation::{GlobalFree, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, HGLOBAL};
use windows_sys::Win32::System::Com::{FORMATETC, DVASPECT_CONTENT, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT};
use windows_sys::Win32::System::Ole::{
    DoDragDrop, OleFlushClipboard, OleInitialize, OleSetClipboard, OleUninitialize, CF_HDROP,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::Shell::{SHCreateDataObject, DROPFILES};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

use super::dropfiles::{encode_drop_files, DROPFILES_HEADER_LEN};
use super::source::DropSourcePtr;
use crate::models::{DragEffect, IpcError};

const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
const _: () = assert!(std::mem::size_of::<DROPFILES>() == DROPFILES_HEADER_LEN);

/// Leading slots of the IDataObject vtable; only the methods we call are typed.
#[repr(C)]
struct DataObjectVtbl {
    base: IUnknown_Vtbl,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_data_here: *const c_void,
    query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
    get_canonical_format_etc: *const c_void,
    set_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *const STGMEDIUM, BOOL) -> HRESULT,
}

/// Owned IDataObject reference created by `SHCreateDataObject` (enumeration, async-capability and
/// cross-apartment marshalling come from the shell implementation, not hand-written COM).
pub(super) struct DataObject(*mut c_void);

impl DataObject {
    fn vtbl(&self) -> &DataObjectVtbl {
        // SAFETY: self.0 is a live COM object whose first field is its vtable pointer.
        unsafe { &**(self.0 as *const *const DataObjectVtbl) }
    }
}

impl Drop for DataObject {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns exactly one reference obtained from SHCreateDataObject.
        unsafe {
            (self.vtbl().base.Release)(self.0);
        }
    }
}

/// Balanced OleInitialize/OleUninitialize. The Tauri UI thread is already STA, so this normally
/// returns S_FALSE and only bumps the apartment count; an MTA thread is refused, never converted.
struct OleScope;

impl OleScope {
    fn enter() -> Result<Self, IpcError> {
        // SAFETY: reserved pointer must be null; balanced in Drop only when this succeeded.
        let hr = unsafe { OleInitialize(null()) };
        if hr < 0 {
            return Err(com_error("ole_init_failed", "OleInitialize", hr));
        }
        Ok(Self)
    }
}

impl Drop for OleScope {
    fn drop(&mut self) {
        // SAFETY: paired with the successful OleInitialize in `enter` on the same thread.
        unsafe { OleUninitialize() };
    }
}

fn hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT,
        lindex: -1,
        tymed: TYMED_HGLOBAL as u32,
    }
}

fn com_error(code: &'static str, call: &str, hr: HRESULT) -> IpcError {
    IpcError::new(code, format!("{call} failed (HRESULT 0x{:08X}).", hr as u32))
}

fn global_from_bytes(bytes: &[u8]) -> Result<HGLOBAL, IpcError> {
    let oom = || IpcError::new("drag_failed", "Could not allocate the drag payload.");
    // SAFETY: the block is locked only for the copy, sized exactly, and freed on lock failure.
    unsafe {
        let global = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len());
        if global.is_null() {
            return Err(oom());
        }
        let target = GlobalLock(global);
        if target.is_null() {
            GlobalFree(global);
            return Err(oom());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len());
        GlobalUnlock(global);
        Ok(global)
    }
}

/// Build the shell data object and hand it a CF_HDROP HGLOBAL (ownership moves on success).
pub(super) fn build_data_object(paths: &[String]) -> Result<DataObject, IpcError> {
    let bytes = encode_drop_files(paths)?;
    let mut raw = null_mut();
    // SAFETY: no PIDLs and no inner object are passed; `raw` receives an AddRef'd IDataObject.
    let hr = unsafe { SHCreateDataObject(null(), 0, null(), null_mut(), &IID_IDATAOBJECT, &mut raw) };
    if hr < 0 || raw.is_null() {
        return Err(com_error("drag_failed", "SHCreateDataObject", hr));
    }
    let object = DataObject(raw);
    let global = global_from_bytes(&bytes)?;
    let medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL as u32,
        u: STGMEDIUM_0 { hGlobal: global },
        pUnkForRelease: null_mut(),
    };
    let format = hdrop_format();
    // SAFETY: fRelease = TRUE transfers the HGLOBAL to the data object only when SetData succeeds.
    let hr = unsafe { (object.vtbl().set_data)(object.0, &format, &medium, 1) };
    if hr < 0 {
        // SAFETY: SetData failed, so the HGLOBAL is still ours to free.
        unsafe { GlobalFree(global) };
        return Err(com_error("drag_failed", "IDataObject::SetData(CF_HDROP)", hr));
    }
    Ok(object)
}

/// Physical primary button state. GetAsyncKeyState reports physical buttons, so map through
/// SM_SWAPBUTTON to match the logical button the WebView saw in `pointerdown`.
pub(super) fn primary_button_down() -> bool {
    // SAFETY: plain Win32 state queries without pointers.
    unsafe {
        let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
        let key = if swapped { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(i32::from(key)) < 0
    }
}

pub(super) fn map_result(hr: HRESULT, effect: DROPEFFECT) -> Result<DragEffect, IpcError> {
    match hr {
        DRAGDROP_S_DROP if effect & DROPEFFECT_COPY != 0 => Ok(DragEffect::Copied),
        DRAGDROP_S_DROP => Ok(DragEffect::None),
        DRAGDROP_S_CANCEL => Ok(DragEffect::Cancelled),
        hr if hr < 0 => Err(com_error("drag_failed", "DoDragDrop", hr)),
        _ => Ok(DragEffect::None),
    }
}

/// Modal OLE drag. Only DROPEFFECT_COPY is offered, so targets (Explorer, Premiere Pro) can never
/// perform a move/optimised-move that deletes the original. If the button was released while the
/// IPC was in flight, no drag starts and `None` is returned (avoids an instant drop under cursor).
pub(super) fn run_drag_with(
    paths: &[String],
    button_down: impl Fn() -> bool,
) -> Result<DragEffect, IpcError> {
    let _ole = OleScope::enter()?;
    if !button_down() {
        return Ok(DragEffect::None);
    }
    let object = build_data_object(paths)?;
    let source = DropSourcePtr::new();
    let mut effect: DROPEFFECT = DROPEFFECT_NONE;
    // SAFETY: both interface pointers stay alive for the whole modal call; OLE AddRefs as needed.
    let hr = unsafe { DoDragDrop(object.0, source.as_raw(), DROPEFFECT_COPY, &mut effect) };
    map_result(hr, effect)
}

pub(super) fn copy_to_clipboard(paths: &[String]) -> Result<(), IpcError> {
    let _ole = OleScope::enter()?;
    let object = build_data_object(paths)?;
    // SAFETY: a live IDataObject on the STA; OleSetClipboard retains its own reference.
    let hr = unsafe { OleSetClipboard(object.0) };
    if hr < 0 {
        return Err(com_error("clipboard_failed", "OleSetClipboard", hr));
    }
    // SAFETY: this thread owns the clipboard object. Flush materializes CF_HDROP across exits.
    let hr = unsafe { OleFlushClipboard() };
    if hr < 0 {
        return Err(com_error("clipboard_failed", "OleFlushClipboard", hr));
    }
    Ok(())
}

#[cfg(test)]
#[path = "ole_tests.rs"]
mod tests;
