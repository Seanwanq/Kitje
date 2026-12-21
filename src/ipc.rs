//! A hidden message-only window, so the settings window, the welcome wizard (and a second
//! `kitje.exe`) can tell the running launcher to reload its settings, to show itself (with a
//! query typed in), to open the Everything troubleshooter, or to quit (the installer), and ask
//! whether its shortcut works. Messages
//! arrive on the UI thread through the normal message loop, so nothing polls.

use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, FindWindowExW, HWND_MESSAGE, PostMessageW, RegisterClassW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WINDOW_EX_STYLE, WM_APP, WM_COPYDATA, WNDCLASSW, WS_OVERLAPPED,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::core::{HSTRING, PCWSTR};

const WM_RELOAD: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
const WM_QUIT_KITJE: u32 = WM_APP + 3;
const WM_HOTKEY_CHECK: u32 = WM_APP + 4;
const WM_WELCOME_PAGE: u32 = WM_APP + 5;
const WM_WELCOME_CLOSED: u32 = WM_APP + 6;
const WM_DEMO: u32 = WM_APP + 7;
const WM_TROUBLESHOOT: u32 = WM_APP + 8;
/// WM_COPYDATA's dwData for "show with this query".
const COPY_QUERY: usize = 1;

pub enum Msg {
    Reload,
    Show,
    Quit,
    /// The welcome wizard shows this page (`welcome::PAGES`: the user finished it).
    WelcomePage(usize),
    /// The welcome wizard's process ended (sent by the launcher to itself).
    WelcomeClosed,
    /// Show the launcher as the shortcut page's demonstration (sent by the launcher to itself).
    Demo,
    /// Open the Everything troubleshooter, as the launcher's own window, so it closes when the
    /// launcher quits (sent by the settings window).
    Troubleshoot,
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
        WM_QUIT_KITJE => crate::win::quit(),
        WM_TROUBLESHOOT => {
            crate::win::open_troubleshooter();
            LRESULT(0)
        }
        // Apply the settings (the wizard may have just saved a new shortcut), then answer
        // whether the shortcut is registered.
        WM_HOTKEY_CHECK => {
            if let Some(f) = ON_RELOAD.get() {
                f();
            }
            LRESULT(crate::tray::hotkey_registered() as isize)
        }
        WM_WELCOME_PAGE => {
            crate::welcome_watch::page(wparam.0);
            LRESULT(0)
        }
        WM_WELCOME_CLOSED => {
            crate::welcome_watch::closed();
            LRESULT(0)
        }
        WM_DEMO => {
            crate::win::show_demo();
            LRESULT(0)
        }
        WM_COPYDATA => {
            let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            if data.dwData == COPY_QUERY && !data.lpData.is_null() {
                let bytes = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
                crate::win::show_with_query(String::from_utf8_lossy(bytes).into_owned());
            }
            LRESULT(1)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn launcher() -> Option<HWND> {
    unsafe { FindWindowExW(Some(HWND_MESSAGE), None, &class_name(), PCWSTR::null()) }.ok().filter(|h| !h.is_invalid())
}

/// Tell the running launcher something. False if it isn't running.
pub fn send(msg: Msg) -> bool {
    let (code, wparam) = match msg {
        Msg::Reload => (WM_RELOAD, 0),
        Msg::Show => (WM_SHOW, 0),
        Msg::Quit => (WM_QUIT_KITJE, 0),
        Msg::WelcomePage(page) => (WM_WELCOME_PAGE, page),
        Msg::WelcomeClosed => (WM_WELCOME_CLOSED, 0),
        Msg::Demo => (WM_DEMO, 0),
        Msg::Troubleshoot => (WM_TROUBLESHOOT, 0),
    };
    let Some(h) = launcher() else { return false };
    unsafe { PostMessageW(Some(h), code, WPARAM(wparam), LPARAM(0)) }.is_ok()
}

/// Have the running launcher apply the settings and say whether its shortcut is registered.
/// None if it isn't running or doesn't answer.
pub fn hotkey_works() -> Option<bool> {
    let h = launcher()?;
    let mut result = 0usize;
    let ok = unsafe { SendMessageTimeoutW(h, WM_HOTKEY_CHECK, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 3000, Some(&mut result)) };
    (ok.0 != 0).then_some(result != 0)
}

/// Open the running launcher with `query` typed in. False if it isn't running.
pub fn show_query(query: &str) -> bool {
    let Some(h) = launcher() else { return false };
    let data = COPYDATASTRUCT { dwData: COPY_QUERY, cbData: query.len() as u32, lpData: query.as_ptr() as *mut _ };
    let ok = unsafe { SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_ABORTIFHUNG, 3000, None) };
    ok.0 != 0
}
