//! A hidden message-only window, so the settings window (and a second `kitje.exe`) can tell
//! the running launcher to reload its settings, to show itself, or to quit (the installer). Messages arrive on the UI
//! thread through the normal message loop, so nothing polls.

use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowExW, HWND_MESSAGE, PostMessageW, RegisterClassW, WINDOW_EX_STYLE,
    WM_APP, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR};

const WM_RELOAD: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
const WM_QUIT_KITJE: u32 = WM_APP + 3;

pub enum Msg {
    Reload,
    Show,
    Quit,
}

static ON_RELOAD: OnceLock<fn()> = OnceLock::new();

fn class_name() -> HSTRING {
    HSTRING::from(format!("kitje-ipc{}", crate::config::instance_tag()))
}

/// Start listening. Call once, on the UI thread.
pub fn listen(on_reload: fn()) {
    let _ = ON_RELOAD.set(on_reload);
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        let class = class_name();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let _ = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            &class,
            &HSTRING::from("kitje"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        );
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_RELOAD => {
            if let Some(f) = ON_RELOAD.get() {
                f();
            }
            LRESULT(0)
        }
        WM_SHOW => {
            crate::win::show();
            LRESULT(0)
        }
        // The same as Quit in the tray menu.
        WM_QUIT_KITJE => std::process::exit(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Tell the running launcher something. False if it isn't running.
pub fn send(msg: Msg) -> bool {
    let code = match msg {
        Msg::Reload => WM_RELOAD,
        Msg::Show => WM_SHOW,
        Msg::Quit => WM_QUIT_KITJE,
    };
    unsafe {
        match FindWindowExW(Some(HWND_MESSAGE), None, &class_name(), PCWSTR::null()) {
            Ok(h) if !h.is_invalid() => PostMessageW(Some(h), code, WPARAM(0), LPARAM(0)).is_ok(),
            _ => false,
        }
    }
}
