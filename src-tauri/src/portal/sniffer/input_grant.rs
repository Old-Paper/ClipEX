// 职责：把前台子视图的短命真实输入记录为一次性快速保存授权。
// 输入：Windows 原生鼠标/键盘输入、子宿主 HWND 与文档失效。
// 输出：可撤销的单次核销；不改变或吞掉系统输入。
use std::{cell::RefCell, collections::HashMap, mem::size_of, ptr::null_mut, time::{Duration, Instant}};

use windows_sys::Win32::{Foundation::HWND, UI::{Input::KeyboardAndMouse::{VK_RETURN, VK_SPACE}, WindowsAndMessaging::*}};

const TTL: Duration = Duration::from_millis(750);

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[derive(Default)]
struct State {
    hosts: HashMap<HWND, Option<Instant>>,
    hooks: Option<(HHOOK, HHOOK)>,
    enter_down: bool,
}

pub(super) struct InputGrant(HWND);

impl InputGrant {
    pub fn install(host: HWND) -> Result<Self, std::io::Error> {
        STATE.with(|shared| {
            let mut state = shared.borrow_mut();
            if state.hooks.is_none() {
                unsafe {
                    let module = GetWindowLongPtrW(host, GWLP_HINSTANCE) as _;
                    let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
                    if mouse.is_null() { return Err(std::io::Error::last_os_error()); }
                    let key = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), module, 0);
                    if key.is_null() {
                        let error = std::io::Error::last_os_error();
                        UnhookWindowsHookEx(mouse);
                        return Err(error);
                    }
                    state.hooks = Some((mouse, key));
                }
            }
            state.hosts.insert(host, None);
            Ok(Self(host))
        })
    }

    pub fn revoke(&self) {
        let _ = self.take();
    }

    fn take(&self) -> Option<Instant> {
        STATE.with(|state| state.borrow_mut().hosts.get_mut(&self.0)?.take())
    }

    pub fn consume(&self, after: Instant) -> bool {
        self.take().is_some_and(|when| eligible(when, after, Instant::now())) && foreground(self.0)
    }
}

impl Drop for InputGrant {
    fn drop(&mut self) {
        STATE.with(|shared| {
            let mut state = shared.borrow_mut();
            state.hosts.remove(&self.0);
            if state.hosts.is_empty() {
                if let Some((mouse, key)) = state.hooks.take() {
                    unsafe { UnhookWindowsHookEx(mouse); UnhookWindowsHookEx(key); }
                }
                state.enter_down = false;
            }
        });
    }
}

fn eligible(when: Instant, after: Instant, now: Instant) -> bool {
    when >= after && now.checked_duration_since(when).is_some_and(|age| age <= TTL)
}

fn foreground(host: HWND) -> bool {
    unsafe { IsWindowVisible(host) != 0 && GetAncestor(host, GA_ROOT) == GetForegroundWindow() }
}

fn record(state: &mut State, target: HWND) {
    for (&host, grant) in &mut state.hosts {
        let inside = !target.is_null() && (host == target || unsafe { IsChild(host, target) != 0 });
        *grant = (inside && foreground(host)).then(Instant::now);
    }
}

unsafe extern "system" fn mouse_proc(n: i32, w: usize, l: isize) -> isize {
    if n >= 0 && w as u32 == WM_LBUTTONUP && l != 0 {
        let data = &*(l as *const MSLLHOOKSTRUCT);
        if data.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) == 0 {
            STATE.with(|cell| {
                if let Ok(mut state) = cell.try_borrow_mut() {
                    record(&mut state, WindowFromPoint(data.pt));
                }
            });
        }
    }
    CallNextHookEx(null_mut(), n, w, l)
}

unsafe extern "system" fn key_proc(n: i32, w: usize, l: isize) -> isize {
    if n >= 0 && l != 0 {
        let data = &*(l as *const KBDLLHOOKSTRUCT);
        if data.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED) == 0 {
            let up = w as u32 == WM_KEYUP;
            let down = w as u32 == WM_KEYDOWN;
            STATE.with(|cell| {
                let Ok(mut state) = cell.try_borrow_mut() else { return; };
                let enter = data.vkCode == u32::from(VK_RETURN);
                let activate = (enter && down && !state.enter_down) || (up && data.vkCode == u32::from(VK_SPACE));
                if enter && (down || up) { state.enter_down = down; }
                if activate {
                    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
                    if GetGUIThreadInfo(0, &mut info) != 0 { record(&mut state, info.hwndFocus); }
                }
            });
        }
    }
    CallNextHookEx(null_mut(), n, w, l)
}

#[cfg(test)]
#[test]
fn grant_expires() {
    let now = Instant::now();
    assert!(eligible(now, now, now + TTL));
    assert!(!eligible(now, now, now + TTL + Duration::from_millis(1)));
    assert!(!eligible(now, now + Duration::from_millis(1), now + TTL));
}
