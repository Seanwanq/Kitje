//! Install Everything 1.4 with winget, only ever after the user clicked to do so.
//!
//! winget prints its messages in the Windows display language, so the stages come from things
//! that read the same in every language: download progress (a percentage, or "1.2 MB / 1.6 MB"),
//! the UAC prompt (`consent.exe` running) and winget's exit code.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

pub const PACKAGE: &str = "voidtools.Everything";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    Preparing,
    /// Percent done, when winget says.
    Downloading(Option<u8>),
    WaitingForUac,
    Installing,
    Starting,
    Done,
    Failed(Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// winget is not on this machine.
    NoWinget,
    /// The UAC prompt was cancelled.
    Cancelled,
    /// winget or the installer failed; its exit code.
    Error(i32),
    /// Installed, but Everything did not start.
    NotStarted,
}

impl Stage {
    pub fn text_key(&self) -> &'static str {
        match self {
            Stage::Preparing => "install.preparing",
            Stage::Downloading(_) => "install.downloading",
            Stage::WaitingForUac => "install.uac",
            Stage::Installing => "install.installing",
            Stage::Starting => "install.starting",
            Stage::Done => "install.done",
            Stage::Failed(Failure::NoWinget) => "install.no_winget",
            Stage::Failed(Failure::Cancelled) => "install.cancelled",
            Stage::Failed(Failure::Error(_)) => "install.failed",
            Stage::Failed(Failure::NotStarted) => "install.not_started",
        }
    }
}

/// Download progress in a line of winget output: "45%" or "1.20 MB / 1.67 MB".
pub fn progress(line: &str) -> Option<u8> {
    if let Some(i) = line.find('%') {
        let digits: String = line[..i].chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
        if let Ok(p) = digits.parse::<u32>() {
            return Some(p.min(100) as u8);
        }
    }
    let (done, total) = line.split_once('/')?;
    let number = |s: &str| -> Option<f64> {
        let s = s.trim();
        let num: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();
        let unit = s[num.len()..].trim().to_ascii_uppercase();
        let scale = match unit.chars().next()? {
            'K' => 1e3,
            'M' => 1e6,
            'G' => 1e9,
            'B' => 1.0,
            _ => return None,
        };
        Some(num.replace(',', ".").parse::<f64>().ok()? * scale)
    };
    let done = number(done.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == ',' || c == ' ')).next()?)?;
    let total = number(total)?;
    (total > 0.0).then(|| ((done / total * 100.0).round().clamp(0.0, 100.0)) as u8)
}

/// Follows winget's output: preparing, then downloading while progress shows, then
/// installing (or waiting for UAC while its prompt is up).
#[derive(Debug, Default)]
pub struct Tracker {
    downloading: Option<Option<u8>>,
    past_download: bool,
}

impl Tracker {
    /// The stage after this line of output. `uac` says whether the UAC prompt is up.
    pub fn feed(&mut self, line: &str, uac: bool) -> Stage {
        let line = line.trim();
        if !line.is_empty() {
            match progress(line) {
                Some(p) if !self.past_download => self.downloading = Some(Some(p)),
                Some(_) => {}
                None if self.downloading.is_some() => self.past_download = true,
                None => {}
            }
        }
        self.stage(uac)
    }

    pub fn stage(&self, uac: bool) -> Stage {
        if uac {
            Stage::WaitingForUac
        } else if self.past_download {
            Stage::Installing
        } else if let Some(p) = self.downloading {
            Stage::Downloading(p)
        } else {
            Stage::Preparing
        }
    }
}

/// How winget's run ended. `ERROR_CANCELLED` (1223) or MSI's 1602 anywhere in the output, or
/// as the exit code, means the user said no to UAC.
pub fn outcome(code: i32, output: &str) -> Result<(), Failure> {
    let cancelled = |s: &str| s.split(|c: char| !c.is_ascii_digit()).any(|n| n == "1223" || n == "1602");
    match code {
        0 => Ok(()),
        1223 | 1602 => Err(Failure::Cancelled),
        _ if cancelled(output) => Err(Failure::Cancelled),
        _ => Err(Failure::Error(code)),
    }
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn winget_available() -> bool {
    Command::new("winget")
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn uac_prompt_up() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more && !found {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            found = String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case("consent.exe");
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// Install Everything 1.4 and start it, reporting each stage. Blocks until done; run it on
/// a thread of its own.
pub fn install_everything(on_stage: impl Fn(Stage)) -> Result<(), Failure> {
    let fail = |f: Failure| {
        on_stage(Stage::Failed(f.clone()));
        Err(f)
    };
    on_stage(Stage::Preparing);
    if !winget_available() {
        return fail(Failure::NoWinget);
    }
    let child = Command::new("winget")
        .args(["install", "--id", PACKAGE, "--exact", "--source", "winget"])
        .args(["--accept-package-agreements", "--accept-source-agreements"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else { return fail(Failure::NoWinget) };
    let mut stdout = child.stdout.take().expect("piped");
    // Read on a thread so the UAC prompt can be noticed while winget prints nothing.
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        let mut line = Vec::new();
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\r' || b == b'\n' {
                    let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                    line.clear();
                } else {
                    line.push(b);
                }
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
    });
    let mut tracker = Tracker::default();
    let mut output = String::new();
    let mut last = Stage::Preparing;
    loop {
        let stage = match rx.recv_timeout(std::time::Duration::from_millis(300)) {
            Ok(line) => {
                output.push_str(&line);
                output.push('\n');
                tracker.feed(&line, uac_prompt_up())
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => tracker.stage(uac_prompt_up()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if stage != last {
            on_stage(stage.clone());
            last = stage;
        }
    }
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    if let Err(f) = outcome(code, &output) {
        crate::trace(&format!("winget install failed ({code}):\n{output}"));
        return fail(f);
    }
    on_stage(Stage::Starting);
    for _ in 0..3 {
        if crate::troubleshoot::start() {
            on_stage(Stage::Done);
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    fail(Failure::NotStarted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_download_progress() {
        assert_eq!(progress("  ██████████████▒▒▒▒▒▒  1.00 MB / 1.67 MB"), Some(60));
        assert_eq!(progress("  1,67 MB / 1,67 MB"), Some(100));
        assert_eq!(progress("  ███▒▒▒  45%"), Some(45));
        assert_eq!(progress("Found Everything [voidtools.Everything] Version 1.4.1.1032"), None);
        assert_eq!(progress("Downloading https://www.voidtools.com/Everything-1.4.1.1032.x64-Setup.exe"), None);
        assert_eq!(progress("已成功验证安装程序哈希"), None);
    }

    #[test]
    fn follows_the_stages_in_any_language() {
        let mut t = Tracker::default();
        assert_eq!(t.feed("已找到 Everything [voidtools.Everything] 版本 1.4.1.1032", false), Stage::Preparing);
        assert_eq!(t.feed("正在下载 https://www.voidtools.com/Everything-1.4.1.1032.x64-Setup.exe", false), Stage::Preparing);
        assert_eq!(t.feed("  ███▒▒▒  512 KB / 1.67 MB", false), Stage::Downloading(Some(31)));
        assert_eq!(t.feed("  ██████  1.67 MB / 1.67 MB", false), Stage::Downloading(Some(100)));
        assert_eq!(t.feed("已成功验证安装程序哈希", false), Stage::Installing);
        assert_eq!(t.feed("正在启动程序包安装...", true), Stage::WaitingForUac);
        assert_eq!(t.feed("", false), Stage::Installing);
        // A later percentage (from the installer) is not a download any more.
        assert_eq!(t.feed("  100%", false), Stage::Installing);
    }

    #[test]
    fn tells_a_cancelled_uac_prompt_from_other_failures() {
        assert_eq!(outcome(0, ""), Ok(()));
        assert_eq!(outcome(-1978335226, "安装程序失败，退出代码为: 1223"), Err(Failure::Cancelled));
        assert_eq!(outcome(-1978335226, "Installer failed with exit code: 1602"), Err(Failure::Cancelled));
        assert_eq!(outcome(1223, ""), Err(Failure::Cancelled));
        assert_eq!(outcome(-1978335212, "No package found matching input criteria."), Err(Failure::Error(-1978335212)));
        assert_eq!(outcome(-1978335226, "Installer failed with exit code: 12234"), Err(Failure::Error(-1978335226)));
    }
}
