// 职责：判定闲时调度闸门，读取 Windows 会话的键鼠空闲时间。
// 输入：剪辑避让、内存压力、空闲秒数、CPU 和设置阈值。
// 输出：纯闲时判定与可缺失的系统空闲秒数。
pub fn idle_ready(
    editor: bool,
    shedding: bool,
    idle: Option<u64>,
    cpu: Option<f32>,
    threshold: u64,
) -> bool {
    !editor
        && !shedding
        && idle.is_some_and(|s| s >= threshold)
        && cpu.is_some_and(|percent| (0.0..25.0).contains(&percent))
}

pub fn elapsed_input_seconds(now: u32, last: u32) -> u64 {
    u64::from(now.wrapping_sub(last)) / 1000
}

#[cfg(windows)]
pub(super) fn input_idle_seconds() -> Option<u64> {
    use windows_sys::Win32::{
        System::SystemInformation::GetTickCount,
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the size and layout are Win32's LASTINPUTINFO contract.
    unsafe {
        (GetLastInputInfo(&mut info) != 0)
            .then(|| elapsed_input_seconds(GetTickCount(), info.dwTime))
    }
}

#[cfg(not(windows))]
pub(super) fn input_idle_seconds() -> Option<u64> {
    None
}
