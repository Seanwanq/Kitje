//! **Everything troubleshooting** (GLOSSARY.md): find Everything, then check it step by step —
//! installed, a version kitje can use, running, answering kitje, done indexing — and say what
//! fixes each problem. [`gather`] looks at the machine; [`diagnose`] turns what it saw into
//! the checks, so the welcome wizard and the troubleshooter window show the same thing.

use std::path::{Path, PathBuf};

/// What kitje could find out about Everything.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Everything's exe: the running one, else an installed one.
    pub exe: Option<PathBuf>,
    /// File version of that exe, e.g. [1, 4, 1, 1032].
    pub version: Option<[u16; 4]>,
    /// The Lite edition, which has no interface for other programs.
    pub lite: bool,
    /// An Everything process is running.
    pub process: bool,
    /// Everything 1.5 alpha's window (instance "1.5a") is there.
    pub alpha_window: bool,
    /// The window kitje talks to is there.
    pub client_window: bool,
    /// Everything answered kitje.
    pub connected: bool,
    /// Everything has finished building its index.
    pub db_loaded: bool,
}

impl Facts {
    fn alpha(&self) -> bool {
        self.alpha_window
            || self.exe.as_ref().is_some_and(|p| p.to_string_lossy().to_ascii_lowercase().contains("1.5a"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Installed,
    Version,
    Running,
    Connected,
    Indexed,
}

impl Check {
    pub fn title_key(self) -> &'static str {
        match self {
            Check::Installed => "troubleshoot.installed",
            Check::Version => "troubleshoot.version",
            Check::Running => "troubleshoot.running",
            Check::Connected => "troubleshoot.connected",
            Check::Indexed => "troubleshoot.indexed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Failed,
    /// Not done yet, nothing to fix: Everything is indexing.
    Waiting,
    /// Not checked because an earlier check failed.
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    /// Get Everything; there is none.
    Download,
    /// Replace an unusable edition with Everything 1.4.
    Use14,
    Start,
    Restart,
}

impl Fix {
    pub fn label_key(self) -> &'static str {
        match self {
            Fix::Download => "troubleshoot.fix_download",
            Fix::Use14 => "troubleshoot.fix_use14",
            Fix::Start => "troubleshoot.fix_start",
            Fix::Restart => "troubleshoot.fix_restart",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub check: Check,
    pub status: Status,
    /// Key of the explanation, if any.
    pub note: Option<&'static str>,
    pub fix: Option<Fix>,
}

fn line(check: Check, status: Status, note: Option<&'static str>, fix: Option<Fix>) -> Line {
    Line { check, status, note, fix }
}

/// The checks in order. Once one fails, the ones after it are skipped.
pub fn diagnose(f: &Facts) -> Vec<Line> {
    use Check::*;
    use Status::*;
    let mut out = Vec::new();
    let mut failed = false;
    let mut push = |l: Line, out: &mut Vec<Line>| {
        let l = if failed { Line { status: Skipped, note: None, fix: None, ..l } } else { l };
        failed |= l.status == Failed;
        out.push(l);
    };

    let installed = f.exe.is_some() || f.process || f.client_window || f.alpha_window;
    push(
        if installed { line(Installed, Ok, None, None) } else { line(Installed, Failed, Some("troubleshoot.not_installed"), Some(Fix::Download)) },
        &mut out,
    );
    push(
        if f.alpha() {
            line(Version, Failed, Some("troubleshoot.alpha"), Some(Fix::Use14))
        } else if f.lite {
            line(Version, Failed, Some("troubleshoot.lite"), Some(Fix::Use14))
        } else {
            line(Version, Ok, None, None)
        },
        &mut out,
    );
    let running = f.process || f.client_window;
    push(
        if running { line(Running, Ok, None, None) } else { line(Running, Failed, Some("troubleshoot.not_running"), Some(Fix::Start)) },
        &mut out,
    );
    push(
        if f.client_window && f.connected {
            line(Connected, Ok, None, None)
        } else {
            line(Connected, Failed, Some("troubleshoot.no_answer"), Some(Fix::Restart))
        },
        &mut out,
    );
    push(
        if f.db_loaded { line(Indexed, Ok, None, None) } else { line(Indexed, Waiting, Some("troubleshoot.indexing"), None) },
        &mut out,
    );
    out
}

/// Everything works for kitje.
pub fn all_ok(lines: &[Line]) -> bool {
    lines.iter().all(|l| l.status == Status::Ok)
}

pub fn version_text(v: [u16; 4]) -> String {
    format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3])
}

// ---------------------------------------------------------------------------------------------
// Looking at the machine

const EXE_NAMES: &[&str] = &["everything.exe", "everything64.exe"];

/// Find Everything: the running process first, then the uninstall entries in the registry,
/// then the usual folders (including winget's portable packages).
pub fn locate() -> Option<PathBuf> {
    running_exe().or_else(installed_exe).or_else(|| usual_paths().into_iter().find(|p| p.is_file()))
}

fn usual_paths() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        r"C:\Program Files\Everything\Everything.exe",
        r"C:\Program Files (x86)\Everything\Everything.exe",
        r"C:\Program Files\Everything 1.5a\Everything64.exe",
        r"C:\Program Files\Everything 1.5\Everything64.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let packages = Path::new(&local).join(r"Microsoft\WinGet\Packages");
        if let Ok(dirs) = std::fs::read_dir(packages) {
            for d in dirs.flatten() {
                if d.file_name().to_string_lossy().to_ascii_lowercase().starts_with("voidtools.everything") {
                    v.extend(EXE_NAMES.iter().map(|n| d.path().join(n)));
                }
            }
        }
    }
    v
}

/// Whether a process with this exe name (any case) is running.
pub fn process_running(exe_name: &str) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more && !found {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            found = String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(exe_name);
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}
/// The exe of a running Everything process.
fn running_exe() -> Option<PathBuf> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
            if EXE_NAMES.contains(&name.as_str()) {
                if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                    let mut buf = [0u16; 1024];
                    let mut size = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut size).is_ok() {
                        found = Some(PathBuf::from(String::from_utf16_lossy(&buf[..size as usize])));
                    }
                    let _ = CloseHandle(h);
                }
                if found.is_some() {
                    break;
                }
            }
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// An Everything exe named by an uninstall entry (NSIS, MSI or winget; machine or user).
fn installed_exe() -> Option<PathBuf> {
    installed_exe_where(|_| true)
}

/// Whether this exe is a 1.5 build (the alpha installs into "Everything 1.5a").
fn is_15(p: &Path) -> bool {
    p.to_string_lossy().to_ascii_lowercase().contains("1.5")
}

/// Start the installed Everything 1.4, not a running or installed 1.5 alpha. Used after
/// installing 1.4 with winget.
pub fn start_stable() -> bool {
    let exe = installed_exe_where(|p| !is_15(p)).or_else(|| usual_paths().into_iter().find(|p| p.is_file() && !is_15(p)));
    match exe {
        Some(exe) => std::process::Command::new(exe).arg("-startup").spawn().is_ok(),
        None => false,
    }
}

fn installed_exe_where(keep: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW};
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    for (root, view) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, KEY_WOW64_64KEY)] {
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(root, &windows::core::HSTRING::from(UNINSTALL), None, KEY_READ | view, &mut key).is_err() {
                continue;
            }
            let mut i = 0;
            loop {
                let mut name = [0u16; 256];
                let mut len = name.len() as u32;
                if RegEnumKeyExW(key, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                    break;
                }
                i += 1;
                let sub = format!("{UNINSTALL}\\{}", String::from_utf16_lossy(&name[..len as usize]));
                let value = |v: &str| read_string(root, &sub, v, view);
                let display = value("DisplayName").unwrap_or_default();
                if !display.starts_with("Everything") || !value("Publisher").unwrap_or_default().to_ascii_lowercase().contains("voidtools") {
                    continue;
                }
                let from_icon = value("DisplayIcon").map(|s| PathBuf::from(s.split(',').next().unwrap_or("").trim_matches('"')));
                let from_dir = value("InstallLocation").map(|d| EXE_NAMES.iter().map(|n| Path::new(d.trim_matches('"')).join(n)).collect::<Vec<_>>());
                let candidates = from_icon.into_iter().chain(from_dir.into_iter().flatten());
                if let Some(exe) = candidates.into_iter().find(|p| p.is_file() && is_everything_exe(p) && keep(p)) {
                    let _ = RegCloseKey(key);
                    return Some(exe);
                }
            }
            let _ = RegCloseKey(key);
        }
    }
    None
}

fn is_everything_exe(p: &Path) -> bool {
    p.file_name().is_some_and(|n| EXE_NAMES.contains(&n.to_string_lossy().to_ascii_lowercase().as_str()))
}

fn read_string(root: windows::Win32::System::Registry::HKEY, path: &str, name: &str, view: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Option<String> {
    use windows::Win32::System::Registry::{RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegGetValueW, KEY_WOW64_32KEY};
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | if view == KEY_WOW64_32KEY { RRF_SUBKEY_WOW6432KEY } else { RRF_SUBKEY_WOW6464KEY };
    let (path, name) = (windows::core::HSTRING::from(path), windows::core::HSTRING::from(name));
    let mut size = 0u32;
    unsafe {
        RegGetValueW(root, &path, &name, flags, None, None, Some(&mut size)).ok().ok()?;
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        RegGetValueW(root, &path, &name, flags, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)).ok().ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

/// File version and whether the version resource calls it Lite.
fn exe_info(exe: &Path) -> (Option<[u16; 4]>, bool) {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
    use windows::core::{HSTRING, w};
    let path = HSTRING::from(exe.as_os_str());
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return (None, false);
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(&path, None, size, data.as_mut_ptr() as *mut _).is_err() {
            return (None, false);
        }
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let mut version = None;
        if VerQueryValueW(data.as_ptr() as *const _, w!("\\"), &mut ptr, &mut len).as_bool() && len as usize >= std::mem::size_of::<VS_FIXEDFILEINFO>() {
            let info = &*(ptr as *const VS_FIXEDFILEINFO);
            let (ms, ls) = (info.dwFileVersionMS, info.dwFileVersionLS);
            version = Some([(ms >> 16) as u16, ms as u16, (ls >> 16) as u16, ls as u16]);
        }
        // Lite says so in its description or product name, in any language block.
        let mut lite = false;
        if VerQueryValueW(data.as_ptr() as *const _, w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool() && len >= 4 {
            let langs = std::slice::from_raw_parts(ptr as *const u16, len as usize / 2);
            for pair in langs.chunks(2).filter(|c| c.len() == 2) {
                for field in ["FileDescription", "ProductName"] {
                    let q = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\{field}", pair[0], pair[1]));
                    if VerQueryValueW(data.as_ptr() as *const _, &q, &mut ptr, &mut len).as_bool() && len > 0 {
                        let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr as *const u16, len as usize));
                        lite |= s.to_ascii_lowercase().contains("lite");
                    }
                }
            }
        }
        (version, lite)
    }
}

fn window_exists(class: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe { FindWindowW(&windows::core::HSTRING::from(class), windows::core::PCWSTR::null()) }.is_ok_and(|h| !h.is_invalid())
}

/// Look at the machine now, without talking to Everything (`connected` and `db_loaded` stay
/// false). Safe on any thread, also while the search worker uses the SDK.
pub fn look() -> Facts {
    let running = running_exe();
    let exe = running.clone().or_else(installed_exe).or_else(|| usual_paths().into_iter().find(|p| p.is_file()));
    let (version, lite) = exe.as_deref().map(exe_info).unwrap_or((None, false));
    Facts {
        lite: lite || exe.as_ref().is_some_and(|p| p.to_string_lossy().to_ascii_lowercase().contains("lite")),
        exe,
        version,
        process: running.is_some(),
        alpha_window: window_exists("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)"),
        client_window: window_exists("EVERYTHING_TASKBAR_NOTIFICATION"),
        connected: false,
        db_loaded: false,
    }
}

/// [`look`], and ask Everything whether it answers and has its index. Talks to Everything
/// through the SDK, so call it only where no search worker runs.
pub fn gather() -> Facts {
    let facts = look();
    let (connected, db_loaded) = if facts.client_window { crate::everything::ipc_status() } else { (false, false) };
    Facts { connected, db_loaded, ..facts }
}

/// Start Everything in the background (tray only). False if it cannot be found.
pub fn start() -> bool {
    match locate() {
        Some(exe) => std::process::Command::new(exe).arg("-startup").spawn().is_ok(),
        None => false,
    }
}

/// Close the running Everything and start it again.
pub fn restart() -> bool {
    let Some(exe) = locate() else { return false };
    if let Ok(mut child) = std::process::Command::new(&exe).arg("-exit").spawn() {
        let _ = child.wait();
    }
    for _ in 0..50 {
        if running_exe().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::process::Command::new(exe).arg("-startup").spawn().is_ok()
}

pub const DOWNLOAD_URL: &str = "https://www.voidtools.com/downloads/";

#[cfg(test)]
mod tests {
    use super::*;
    use Check::*;
    use Status::*;

    fn statuses(f: &Facts) -> Vec<(Check, Status, Option<Fix>)> {
        diagnose(f).into_iter().map(|l| (l.check, l.status, l.fix)).collect()
    }

    fn installed() -> Facts {
        Facts { exe: Some(r"C:\Program Files\Everything\Everything.exe".into()), version: Some([1, 4, 1, 1032]), ..Default::default() }
    }

    #[test]
    fn not_installed() {
        assert_eq!(
            statuses(&Facts::default()),
            [(Installed, Failed, Some(Fix::Download)), (Version, Skipped, None), (Running, Skipped, None), (Connected, Skipped, None), (Indexed, Skipped, None)]
        );
    }

    #[test]
    fn installed_but_not_running() {
        assert_eq!(
            statuses(&installed()),
            [(Installed, Ok, None), (Version, Ok, None), (Running, Failed, Some(Fix::Start)), (Connected, Skipped, None), (Indexed, Skipped, None)]
        );
    }

    #[test]
    fn running_and_ready() {
        let f = Facts { process: true, client_window: true, connected: true, db_loaded: true, ..installed() };
        assert!(all_ok(&diagnose(&f)));
    }

    #[test]
    fn running_but_still_indexing() {
        let f = Facts { process: true, client_window: true, connected: true, ..installed() };
        assert_eq!(statuses(&f).last(), Some(&(Indexed, Waiting, None)));
        assert!(!all_ok(&diagnose(&f)));
    }

    #[test]
    fn running_but_not_answering() {
        let f = Facts { process: true, ..installed() };
        assert_eq!(statuses(&f)[3], (Connected, Failed, Some(Fix::Restart)));
    }

    #[test]
    fn alpha_is_not_supported() {
        let f = Facts {
            exe: Some(r"C:\Program Files\Everything 1.5a\Everything64.exe".into()),
            version: Some([1, 5, 0, 1383]),
            process: true,
            alpha_window: true,
            ..Default::default()
        };
        let lines = diagnose(&f);
        assert_eq!((lines[1].status, lines[1].note, lines[1].fix), (Failed, Some("troubleshoot.alpha"), Some(Fix::Use14)));
        // Found by its window alone, too.
        let f = Facts { alpha_window: true, process: true, ..Default::default() };
        assert_eq!(statuses(&f)[..2], [(Installed, Ok, None), (Version, Failed, Some(Fix::Use14))]);
    }

    #[test]
    fn lite_is_not_supported() {
        let f = Facts { lite: true, process: true, ..installed() };
        let lines = diagnose(&f);
        assert_eq!((lines[1].status, lines[1].note, lines[1].fix), (Failed, Some("troubleshoot.lite"), Some(Fix::Use14)));
    }

    #[test]
    #[ignore = "looks at this machine"]
    fn gathers_facts_here() {
        let f = gather();
        println!("{f:#?}");
        for l in diagnose(&f) {
            println!("{:?} {:?} {:?} {:?}", l.check, l.status, l.note, l.fix);
        }
    }
}
