//! Win32 plumbing: showing/hiding the launcher window, theme, autostart, launching files.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, KEY_SET_VALUE, REG_NOTIFY_CHANGE_LAST_SET, REG_SZ, RRF_RT_REG_BINARY,
    RRF_RT_REG_DWORD, RegCloseKey, RegDeleteValueW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentProcess, GetCurrentThreadId, SetProcessWorkingSetSize};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IsWindowVisible,
    MB_ICONWARNING, MB_OK, MessageBoxW, SW_HIDE, SW_SHOWNORMAL, SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow,
    SetWindowPos, ShowWindow, BringWindowToTop,
};
use windows::core::{HSTRING, PCWSTR, w};

static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static SHOW_PENDING: AtomicBool = AtomicBool::new(false);
static SHOW_DEMO: AtomicBool = AtomicBool::new(false);
static SHOW_QUERY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();
/// The launcher is drawn on composition glass (`glass`) rather than DWM's acrylic.
static GLASS: AtomicBool = AtomicBool::new(false);
/// The glass can play the launcher's appearing and going away (`glass::Motion`, #60).
static MOTION: AtomicBool = AtomicBool::new(false);
/// `hide` plays the going away first (the launcher sets it from its settings).
static ANIMATED_HIDE: AtomicBool = AtomicBool::new(false);
/// The launcher is going away: still shown until the launcher calls `hide_now`.
static CLOSING: AtomicBool = AtomicBool::new(false);
/// The last `show` brought the launcher up from hidden (or from going away).
static APPEAR: AtomicBool = AtomicBool::new(false);

pub fn set_glass(on: bool) {
    GLASS.store(on, Ordering::Relaxed);
}

pub fn glass() -> bool {
    GLASS.load(Ordering::Relaxed)
}

pub fn set_motion(on: bool) {
    MOTION.store(on, Ordering::Relaxed);
}

pub fn motion() -> bool {
    MOTION.load(Ordering::Relaxed)
}

pub fn set_animated_hide(on: bool) {
    ANIMATED_HIDE.store(on, Ordering::Relaxed);
}

pub fn is_closing() -> bool {
    CLOSING.load(Ordering::Relaxed)
}

/// True once after a `show` that brought the launcher up from hidden or going away.
pub fn take_appear() -> bool {
    APPEAR.swap(false, Ordering::Relaxed)
}

fn hwnd() -> Option<HWND> {
    match HWND_RAW.load(Ordering::Relaxed) {
        0 => None,
        v => Some(HWND(v as *mut c_void)),
    }
}

/// Called once the window exists.
pub fn init(hwnd: isize, ctx: eframe::egui::Context) {
    HWND_RAW.store(hwnd, Ordering::Relaxed);
    let _ = CTX.set(ctx);
}

pub fn is_shown() -> bool {
    hwnd().is_some_and(|h| unsafe { IsWindowVisible(h) }.as_bool())
}

fn is_foreground() -> bool {
    hwnd().is_some_and(|h| unsafe { GetForegroundWindow() } == h)
}

/// The global shortcut: open the launcher, or close it if it is already in front. While it is
/// going away, it comes back.
pub fn toggle() {
    if is_shown() && is_foreground() && !is_closing() {
        hide();
    } else {
        show();
    }
}

pub fn show() {
    let Some(h) = hwnd() else { return };
    let closing = CLOSING.swap(false, Ordering::Relaxed);
    if closing || !is_shown() {
        APPEAR.store(true, Ordering::Relaxed);
    }
    unsafe {
        // Centre horizontally on the monitor under the mouse, a little above the middle.
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut rect = RECT::default();
        let _ = GetWindowRect(h, &mut rect);
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let work = info.rcWork;
            let w = rect.right - rect.left;
            let x = work.left + ((work.right - work.left) - w) / 2;
            let y = work.top + (work.bottom - work.top) * 22 / 100;
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
        } else {
            let _ = ShowWindow(h, SW_SHOWNORMAL);
        }
        force_foreground(h);
    }
    SHOW_PENDING.store(true, Ordering::Relaxed);
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Close the launcher: with animations, it goes away first (the launcher plays that and then
/// calls `hide_now`); otherwise it is hidden at once.
pub fn hide() {
    if ANIMATED_HIDE.load(Ordering::Relaxed) && is_shown() {
        if !CLOSING.swap(true, Ordering::Relaxed)
            && let Some(ctx) = CTX.get()
        {
            ctx.request_repaint();
        }
        return;
    }
    hide_now();
}

/// Hide the launcher at once.
pub fn hide_now() {
    CLOSING.store(false, Ordering::Relaxed);
    if let Some(h) = hwnd() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
    // While waiting in the tray, give memory back (mostly the GPU driver's); it pages
    // back in quickly from the standby list on the next show.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if !is_shown() {
            unsafe {
                let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            }
        }
    });
}

/// True once after each `show()`, so the UI can reset focus and selection.
pub fn take_show_pending() -> bool {
    SHOW_PENDING.swap(false, Ordering::Relaxed)
}

/// Show the launcher as the welcome wizard's demonstration of the shortcut: labelled, and
/// hiding again by itself.
pub fn show_demo() {
    SHOW_DEMO.store(true, Ordering::Relaxed);
    show();
}

/// Show the launcher with `query` typed in (the welcome wizard's examples).
pub fn show_with_query(query: String) {
    *SHOW_QUERY.lock().unwrap() = Some(query);
    show();
}

/// After a show: whether it is the demonstration, and the query to type in, if any.
pub fn take_show_extras() -> (bool, Option<String>) {
    (SHOW_DEMO.swap(false, Ordering::Relaxed), SHOW_QUERY.lock().unwrap().take())
}

unsafe fn force_foreground(h: HWND) {
    unsafe {
        if SetForegroundWindow(h).as_bool() && GetForegroundWindow() == h {
            return;
        }
        // Windows only lets the foreground process hand out focus. Borrow its input queue.
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != me {
            let _ = AttachThreadInput(me, fg_thread, true);
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            let _ = AttachThreadInput(me, fg_thread, false);
        }
    }
}

fn dwm_set(h: HWND, attr: i32, value: u32) -> bool {
    unsafe { DwmSetWindowAttribute(h, DWMWINDOWATTRIBUTE(attr), &value as *const u32 as *const c_void, size_of::<u32>() as u32).is_ok() }
}

/// Rounded corners, the acrylic backdrop and the dark/light frame.
/// Returns whether the blurred backdrop is available.
pub fn style_window(dark: bool) -> bool {
    let Some(h) = hwnd() else { return false };
    dwm_set(h, 20, dark as u32); // DWMWA_USE_IMMERSIVE_DARK_MODE
    if glass() {
        // The glass draws the corners, border and backdrop: DWM draws none of them.
        dwm_set(h, 33, 1); // DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND
        dwm_set(h, 34, 0xFFFF_FFFE); // DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE
        dwm_set(h, 38, 1); // DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_NONE
        return true;
    }
    dwm_set(h, 33, 2); // DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND
    dwm_set(h, 38, 3) // DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW (acrylic)
}

/// No non-client drawing from DWM, which takes its drop shadow away (`shadow` draws one).
pub fn drop_dwm_shadow(hwnd: isize) -> bool {
    dwm_set(HWND(hwnd as *mut c_void), 2, 1) // DWMWA_NCRENDERING_POLICY = DWMNCRP_DISABLED
}

/// Let the window use the host backdrop in Windows.UI.Composition (Windows 11 and later).
pub fn use_host_backdrop(hwnd: isize) -> bool {
    dwm_set(HWND(hwnd as *mut c_void), 17, 1) // DWMWA_USE_HOSTBACKDROPBRUSH
}

/// Windows' "Transparency effects" setting.
pub fn transparency_enabled() -> bool {
    reg_dword(PERSONALIZE_KEY, w!("EnableTransparency")) != Some(0)
}

fn reg_dword(path: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            path,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    ok.is_ok().then_some(value)
}

pub fn system_prefers_dark() -> bool {
    reg_dword(PERSONALIZE_KEY, w!("AppsUseLightTheme"))
    .map(|v| v == 0)
    .unwrap_or(true)
}

const ACCENT_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent");
const PERSONALIZE_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

/// The Windows accent colour in the seven shades Windows made of it, lightest first: Light3,
/// Light2, Light1, the accent itself, Dark1, Dark2, Dark3 (issue #56).
pub fn accent_shades() -> Option<[[u8; 3]; 7]> {
    // 8 colours as R, G, B, A bytes; the eighth is unused.
    let mut bytes = [0u8; 32];
    let mut size = bytes.len() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            ACCENT_KEY,
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    };
    if ok.is_err() || size < 28 {
        return None;
    }
    Some(std::array::from_fn(|i| [bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2]]))
}

/// The Windows accent colour as RGB, where `accent_shades` has none. The Start menu's copy,
/// else DWM's (which can lag behind the colour chosen in Settings).
pub fn accent_color() -> Option<[u8; 3]> {
    // Stored as 0xAABBGGRR.
    let v = reg_dword(ACCENT_KEY, w!("AccentColorMenu")).or_else(|| reg_dword(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor")))?;
    Some([(v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8])
}

/// Call `changed`, from a background thread, whenever the accent colour or the light/dark
/// mode changes in Windows' settings. Settings writes several values at once: one call
/// follows them all, a moment later.
pub fn watch_theme(changed: fn()) {
    watch_keys(&[ACCENT_KEY, PERSONALIZE_KEY], changed);
}

/// Call `changed` after values change in any of these keys under HKEY_CURRENT_USER.
fn watch_keys(paths: &[PCWSTR], changed: fn()) {
    for path in paths {
        let path = path.0 as usize;
        std::thread::spawn(move || {
            let mut key = HKEY::default();
            if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(path as *const u16), None, KEY_NOTIFY, &mut key) }.is_err() {
                return;
            }
            // Blocks until a value in the key changes.
            while unsafe { RegNotifyChangeKeyValue(key, false, REG_NOTIFY_CHANGE_LAST_SET, None, false) }.is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(150));
                changed();
            }
            unsafe {
                let _ = RegCloseKey(key);
            }
        });
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn autostart_enabled() -> bool {
    let mut size = 0u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            w!("kitje"),
            windows::Win32::System::Registry::RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
        .is_ok()
    }
}

/// A text value under HKEY_CURRENT_USER.
pub fn reg_string(path: PCWSTR, name: PCWSTR) -> Option<String> {
    let flags = windows::Win32::System::Registry::RRF_RT_REG_SZ;
    let mut size = 0u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, path, name, flags, None, None, Some(&mut size)).ok().ok()?;
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        RegGetValueW(HKEY_CURRENT_USER, path, name, flags, None, Some(buf.as_mut_ptr() as *mut c_void), Some(&mut size))
            .ok()
            .ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

/// The command line in the Run value, if there is one.
pub fn autostart_value() -> Option<String> {
    reg_string(RUN_KEY, w!("kitje"))
}

/// Write (Some) or delete (None) the Run value.
fn set_run_value(value: Option<&str>) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_SET_VALUE | KEY_READ, &mut key).is_err() {
            return;
        }
        match value {
            Some(value) => {
                let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let _ = RegSetValueExW(key, w!("kitje"), None, REG_SZ, Some(bytes));
            }
            None => {
                let _ = RegDeleteValueW(key, w!("kitje"));
            }
        }
        let _ = RegCloseKey(key);
    }
}

pub fn write_autostart(value: &str) {
    set_run_value(Some(value));
}

pub fn set_autostart(enable: bool) {
    if !enable {
        set_run_value(None);
    } else if let Ok(exe) = std::env::current_exe() {
        set_run_value(Some(&crate::autostart::run_value(&exe.to_string_lossy())));
    }
}

/// Returns false if another kitje is already running.
pub fn acquire_single_instance() -> bool {
    acquire_mutex("launcher")
}

/// One named mutex per role ("launcher", "settings"), per settings folder.
pub fn acquire_mutex(role: &str) -> bool {
    let name = HSTRING::from(format!("Local\\kitje-{role}-single-instance{}", crate::config::instance_tag()));
    unsafe {
        let handle = CreateMutexW(None, true, &name);
        let already = windows::Win32::Foundation::GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS;
        // The handle is intentionally leaked: it must live as long as the process.
        handle.is_ok() && !already
    }
}

/// Whether a kitje process holds the single-instance mutex for `role` (it is gone once that
/// process has exited).
pub fn instance_running(role: &str) -> bool {
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let name = HSTRING::from(format!("Local\\kitje-{role}-single-instance{}", crate::config::instance_tag()));
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name) } {
        Ok(handle) => {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
            true
        }
        Err(_) => false,
    }
}
/// Open a file, folder, shortcut or `shell:AppsFolder\…` app the way Explorer would.
pub fn open(path: &str) -> bool {
    shell_execute(path, w!("open"))
}

pub fn open_as_admin(path: &str) -> bool {
    shell_execute(path, w!("runas"))
}

fn shell_execute(path: &str, verb: PCWSTR) -> bool {
    let dir = if path.starts_with("shell:") || path.contains("://") {
        None
    } else {
        std::path::Path::new(path).parent().map(|p| p.to_string_lossy().to_string())
    };
    let file = HSTRING::from(path);
    let dir_h = dir.map(|d| HSTRING::from(d.as_str()));
    let result = unsafe {
        ShellExecuteW(
            None,
            verb,
            &file,
            PCWSTR::null(),
            dir_h.as_ref().map(|d| PCWSTR(d.as_ptr())).unwrap_or(PCWSTR::null()),
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}

/// Start a program with arguments (e.g. `rundll32.exe sysdm.cpl,EditEnvironmentVariables`).
pub fn launch(exe: &str, args: &str) -> bool {
    let file = HSTRING::from(exe);
    let params = HSTRING::from(args);
    let r = unsafe { ShellExecuteW(None, w!("open"), &file, &params, PCWSTR::null(), SW_SHOWNORMAL) };
    r.0 as isize > 32
}

/// Run a command line in a new console that stays open, in the user's home folder.
pub fn run_command(cmd: &str, shell: &str, admin: bool) -> bool {
    let (exe, args) = match shell.to_ascii_lowercase().as_str() {
        "powershell" => ("powershell.exe", format!("-NoExit -Command {cmd}")),
        "pwsh" => ("pwsh.exe", format!("-NoExit -Command {cmd}")),
        _ => ("cmd.exe", format!("/k {cmd}")),
    };
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let (file, params, dir) = (HSTRING::from(exe), HSTRING::from(args), HSTRING::from(home));
    let verb = if admin { w!("runas") } else { w!("open") };
    let r = unsafe { ShellExecuteW(None, verb, &file, &params, &dir, SW_SHOWNORMAL) };
    r.0 as isize > 32
}

/// Lock, sleep, shut down …
pub fn system(cmd: crate::item::SysCmd) {
    use crate::item::SysCmd::*;
    use windows::Win32::System::Power::SetSuspendState;
    use windows::Win32::System::Shutdown::LockWorkStation;
    use windows::Win32::UI::Shell::SHEmptyRecycleBinW;
    let shutdown = |args: &[&str]| {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("shutdown.exe").args(args).creation_flags(CREATE_NO_WINDOW).spawn();
    };
    unsafe {
        match cmd {
            Lock => {
                let _ = LockWorkStation();
            }
            Sleep => {
                SetSuspendState(false, false, false);
            }
            Hibernate => {
                SetSuspendState(true, false, false);
            }
            Shutdown => shutdown(&["/s", "/t", "0"]),
            Restart => shutdown(&["/r", "/t", "0"]),
            SignOut => shutdown(&["/l"]),
            // Windows asks for confirmation itself.
            EmptyRecycleBin => {
                let _ = SHEmptyRecycleBinW(None, PCWSTR::null(), 0);
            }
            KitjeSettings => open_settings(),
            KitjeReload | KitjeQuit => {}
        }
    }
}

/// The job holding the kitje windows the launcher opened (settings, welcome wizard,
/// troubleshooter), as a raw handle. Only the launcher has one.
static WINDOWS_JOB: OnceLock<isize> = OnceLock::new();

/// Called once by the launcher: from now on the kitje windows it opens close when it exits,
/// whether it quits or crashes, because Windows ends a job's processes when its last handle
/// closes. The launcher itself stays out of the job, so the programs it opens are not
/// affected, and what a window starts (Everything, winget, a browser) leaves the job by itself.
pub fn close_windows_with_launcher() {
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    unsafe {
        let job = match CreateJobObjectW(None, PCWSTR::null()) {
            Ok(job) => job,
            Err(e) => {
                crate::trace(&format!("no job for the kitje windows: {e}"));
                return;
            }
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if let Err(e) = set {
            crate::trace(&format!("no job for the kitje windows: {e}"));
            let _ = windows::Win32::Foundation::CloseHandle(job);
            return;
        }
        // Never closed: the handle closes, and the job ends its windows, when the launcher exits.
        let _ = WINDOWS_JOB.set(job.0 as isize);
    }
}

/// Start a kitje window as its own process: `kitje <args>`. In the launcher it goes into the
/// job, so it closes when the launcher does; anywhere else it is only started.
pub fn spawn_window(args: &[&str]) -> Option<std::process::Child> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;
    let exe = std::env::current_exe().ok()?;
    let child = std::process::Command::new(exe).args(args).spawn().ok()?;
    if let Some(&job) = WINDOWS_JOB.get()
        && let Err(e) = unsafe { AssignProcessToJobObject(HANDLE(job as *mut c_void), HANDLE(child.as_raw_handle())) }
    {
        crate::trace(&format!("kitje {} stays open after the launcher: {e}", args.join(" ")));
    }
    Some(child)
}

/// Quit kitje: the tray menu, the launcher's Quit command and `kitje --quit`. The kitje
/// windows it opened close with it (see [`close_windows_with_launcher`]).
pub fn quit() -> ! {
    std::process::exit(0)
}

/// Open the settings window (a second kitje process).
pub fn open_settings() {
    let _ = spawn_window(&["--settings"]);
}

/// Bring a window with this exact title to the front. False if there is none.
pub fn focus_window_titled(title: &str) -> bool {
    unsafe {
        match FindWindowW(PCWSTR::null(), &HSTRING::from(title)) {
            Ok(h) if !h.is_invalid() => {
                if windows::Win32::UI::WindowsAndMessaging::IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, windows::Win32::UI::WindowsAndMessaging::SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
                true
            }
            _ => false,
        }
    }
}

/// Show the item selected in Explorer.
pub fn reveal(path: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn();
}

/// A warning dialog on its own thread, so kitje keeps starting while it is open.
pub fn message_box(text: &str) {
    let text = text.to_string();
    std::thread::spawn(move || {
        let text = HSTRING::from(text.as_str());
        unsafe {
            MessageBoxW(None, &text, w!("kitje"), MB_OK | MB_ICONWARNING);
        }
    });
}

/// Everything's search client listens on this window; the service alone doesn't answer searches.
pub fn everything_running() -> bool {
    unsafe { FindWindowW(w!("EVERYTHING_TASKBAR_NOTIFICATION"), PCWSTR::null()) }.is_ok_and(|h| !h.is_invalid())
}

/// Start Everything (in the background, tray only), wherever it is installed.
pub fn start_everything() -> bool {
    crate::troubleshoot::start()
}

/// Open the Everything troubleshooter window.
pub fn open_troubleshooter() {
    crate::notify::OnClick::Troubleshoot.run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    static CHANGED: AtomicBool = AtomicBool::new(false);

    fn reg(args: &[&str]) {
        assert!(Command::new("reg").args(args).output().expect("reg.exe").status.success(), "reg {args:?}");
    }

    #[test]
    fn a_changed_value_is_noticed() {
        const KEY: &str = r"HKCU\Software\kitje-test-watch";
        reg(&["add", KEY, "/f"]);
        watch_keys(&[w!("Software\\kitje-test-watch")], || CHANGED.store(true, Ordering::Relaxed));
        std::thread::sleep(Duration::from_millis(300));
        reg(&["add", KEY, "/v", "AccentPalette", "/t", "REG_DWORD", "/d", "1", "/f"]);
        let start = Instant::now();
        while !CHANGED.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        reg(&["delete", KEY, "/f"]);
        assert!(CHANGED.load(Ordering::Relaxed));
    }

    #[test]
    fn the_accent_has_seven_shades_from_light_to_dark() {
        let Some(shades) = accent_shades() else { return }; // never personalised
        let light = |[r, g, b]: [u8; 3]| r as u32 + g as u32 + b as u32;
        assert!(light(shades[1]) > light(shades[4]));
    }
}