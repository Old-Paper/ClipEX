// 职责：OLE 拖拽引擎的 Windows 单元测试：Shell 回读 CF_HDROP、松键不发起拖拽、结果码映射。
// 输入：测试线程上的 OleScope（STA）、build_data_object 与 DragQueryFileW 回读。
// 输出：确认系统 Shell 能按原样解析多路径宽字符载荷，且只有 COPY 被视为成功放下。
use super::*;
use windows_sys::Win32::Foundation::{E_UNEXPECTED, S_OK};
use windows_sys::Win32::System::Ole::{ReleaseStgMedium, DROPEFFECT_MOVE};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

/// Read CF_HDROP back through the data object exactly like a drop target would.
fn read_back(object: &DataObject) -> Vec<String> {
    let format = hdrop_format();
    // SAFETY: GetData fills an STGMEDIUM that we release with ReleaseStgMedium; DragQueryFileW
    // is called with buffers sized from its own length query plus the terminator.
    unsafe {
        assert_eq!((object.vtbl().query_get_data)(object.0, &format), S_OK);
        let mut medium: STGMEDIUM = std::mem::zeroed();
        assert_eq!((object.vtbl().get_data)(object.0, &format, &mut medium), S_OK);
        assert_eq!(medium.tymed, TYMED_HGLOBAL as u32);
        let hdrop = medium.u.hGlobal;
        let count = DragQueryFileW(hdrop, u32::MAX, null_mut(), 0);
        let mut paths = Vec::new();
        for index in 0..count {
            let len = DragQueryFileW(hdrop, index, null_mut(), 0);
            let mut buffer = vec![0u16; len as usize + 1];
            let copied = DragQueryFileW(hdrop, index, buffer.as_mut_ptr(), len + 1);
            assert_eq!(copied, len);
            paths.push(String::from_utf16(&buffer[..len as usize]).unwrap());
        }
        ReleaseStgMedium(&mut medium);
        paths
    }
}

#[test]
fn shell_reads_back_single_and_multi_path_hdrop() {
    let _ole = OleScope::enter().expect("test thread must become STA");
    for paths in [
        vec![r"C:\Media\clip.mp4".to_owned()],
        vec![
            r"D:\素材\镜头 01.mov".to_owned(),
            r"\\nas\share\音频 b.wav".to_owned(),
            r"C:\a\😀.png".to_owned(),
        ],
    ] {
        let object = build_data_object(&paths).unwrap();
        assert_eq!(read_back(&object), paths);
        // Reading twice proves the data object kept its own copy of the HGLOBAL.
        assert_eq!(read_back(&object), paths);
    }
}

#[test]
fn empty_payload_is_rejected_before_com() {
    let _ole = OleScope::enter().unwrap();
    assert_eq!(build_data_object(&[]).err().unwrap().code, "drag_empty");
}

#[test]
fn released_button_never_enters_do_drag_drop() {
    let paths = vec![r"C:\Media\clip.mp4".to_owned()];
    let effect = run_drag_with(&paths, || false).unwrap();
    assert_eq!(effect, DragEffect::None);
}

#[test]
fn only_copy_drop_counts_as_copied() {
    assert_eq!(map_result(DRAGDROP_S_DROP, DROPEFFECT_COPY).unwrap(), DragEffect::Copied);
    assert_eq!(map_result(DRAGDROP_S_DROP, DROPEFFECT_NONE).unwrap(), DragEffect::None);
    assert_eq!(map_result(DRAGDROP_S_DROP, DROPEFFECT_MOVE).unwrap(), DragEffect::None);
    assert_eq!(map_result(DRAGDROP_S_CANCEL, DROPEFFECT_NONE).unwrap(), DragEffect::Cancelled);
    assert_eq!(map_result(E_UNEXPECTED, DROPEFFECT_NONE).unwrap_err().code, "drag_failed");
    assert_eq!(map_result(S_OK, DROPEFFECT_NONE).unwrap(), DragEffect::None);
}

#[test]
fn ole_scope_nests_on_an_sta_thread() {
    let outer = OleScope::enter().unwrap();
    let inner = OleScope::enter().expect("re-entering an STA apartment returns S_FALSE");
    drop(inner);
    drop(outer);
}
