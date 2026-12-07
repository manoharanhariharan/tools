//! Windows Alt+Tab capture for the shared session window.
//!
//! Windows never delivers Alt+Tab to the focused application, so an embedded
//! RDP/VNC client must intercept it with a low-level keyboard hook and forward
//! the chord to the remote while swallowing the local app switch. The hook only
//! acts while the session window owns the foreground and an embedded desktop tab
//! is active; every other key is passed straight through to Windows.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use hr_session::{SessionBackend, SessionCommand, SessionState};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::state::AppState;

/// X11 keycode for Alt, used by the RFB (VNC) path.
const X11_ALT_KEYCODE: u32 = 64;
/// X11 keycode for Tab, used by the RFB (VNC) path.
const X11_TAB_KEYCODE: u32 = 23;

static APP: OnceLock<AppHandle> = OnceLock::new();
static HOOK: AtomicIsize = AtomicIsize::new(0);
static CAPTURE: AtomicBool = AtomicBool::new(false);
/// True between a swallowed Alt+Tab keydown and its matching keyup, so a Tab
/// that was *not* consumed never has its release stolen from Windows.
static TAB_CONSUMED: AtomicBool = AtomicBool::new(false);

pub fn install(app: &AppHandle) -> Result<(), String> {
    let _ = APP.set(app.clone());
    // SAFETY: `hook_proc` matches `HOOKPROC`; low-level hooks run in-process, so
    // no module handle is required. The hook is removed on exit.
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), None, 0) }
        .map_err(|error| error.to_string())?;
    HOOK.store(hook.0 as isize, Ordering::SeqCst);
    Ok(())
}

pub fn uninstall() {
    let raw = HOOK.swap(0, Ordering::SeqCst);
    if raw != 0 {
        // SAFETY: `raw` is the handle returned by `SetWindowsHookExW`.
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(raw as *mut core::ffi::c_void));
        }
    }
}

/// Enables capture while the shared session window is focused.
pub fn set_capture(enabled: bool) {
    CAPTURE.store(enabled, Ordering::SeqCst);
}

fn should_capture(vk_code: u32, alt_down: bool) -> bool {
    alt_down && vk_code == u32::from(VK_TAB.0)
}

/// Returns true when the key was consumed and must not reach Windows.
fn forward_alt_tab() -> bool {
    let Some(app) = APP.get() else {
        return false;
    };
    let state = app.state::<AppState>();
    let Some(id) = state
        .active_session
        .lock()
        .ok()
        .and_then(|value| value.clone())
    else {
        return false;
    };
    let Ok(snapshot) = state.sessions.snapshot(&id) else {
        return false;
    };
    if snapshot.state != SessionState::Connected {
        return false;
    }
    match snapshot.backend {
        SessionBackend::IronRdp => {
            let _ = state.sessions.rdp_alt_tab(&id);
            true
        }
        SessionBackend::Vnc => {
            // RFB has no input-state database, so send a complete chord. If the
            // webview already forwarded Alt we briefly repeat it, which is
            // harmless for X11.
            for (keycode, down) in [
                (X11_ALT_KEYCODE, true),
                (X11_TAB_KEYCODE, true),
                (X11_TAB_KEYCODE, false),
                (X11_ALT_KEYCODE, false),
            ] {
                let _ = state
                    .sessions
                    .send_input(&id, SessionCommand::VncKey { keycode, down });
            }
            true
        }
        // External/terminal/file sessions keep the native app switch.
        _ => false,
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: WH_KEYBOARD_LL passes a KBDLLHOOKSTRUCT through `lparam`.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        let is_tab = info.vkCode == u32::from(VK_TAB.0);
        if down && is_tab && CAPTURE.load(Ordering::SeqCst) {
            let alt_down = info.flags.contains(LLKHF_ALTDOWN)
                // SAFETY: reading the async key state is always safe.
                || unsafe { GetAsyncKeyState(i32::from(VK_MENU.0)) } < 0;
            if should_capture(info.vkCode, alt_down) {
                // Only swallow the press when it was actually delivered to a
                // session; otherwise Windows keeps its native Alt+Tab.
                if forward_alt_tab() {
                    TAB_CONSUMED.store(true, Ordering::SeqCst);
                    return LRESULT(1);
                }
                TAB_CONSUMED.store(false, Ordering::SeqCst);
            }
        } else if up && is_tab && TAB_CONSUMED.swap(false, Ordering::SeqCst) {
            // Swallow the release even if Alt (or the window focus) was lost
            // first, so Windows never sees a lone Tab key-up.
            return LRESULT(1);
        }
    }
    // SAFETY: forwards unhandled events down the hook chain.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_alt_tab_is_captured() {
        assert!(should_capture(u32::from(VK_TAB.0), true));
        assert!(!should_capture(u32::from(VK_TAB.0), false));
        assert!(!should_capture(u32::from(b'A'), true));
    }
}
