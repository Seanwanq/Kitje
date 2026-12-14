//! Installed applications, from the shell's AppsFolder: the same list as the Start menu,
//! including Store apps (Settings, Calculator, Terminal, …) that have no shortcut file.

use std::sync::{LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem,
    SIGDN_NORMALDISPLAY, SIGDN_DESKTOPABSOLUTEPARSING,
};
use windows::core::PWSTR;

#[derive(Clone)]
pub struct App {
    pub name: String,
    pub lower: String,
    /// Opens with `shell:AppsFolder\<id>`.
    pub id: String,
}

impl App {
    pub fn launch_path(&self) -> String {
        format!("shell:AppsFolder\\{}", self.id)
    }
}

struct Index {
    apps: Vec<App>,
    loaded: Option<Instant>,
}

static INDEX: LazyLock<RwLock<Index>> = LazyLock::new(|| RwLock::new(Index { apps: Vec::new(), loaded: None }));
static REFRESHING: Mutex<bool> = Mutex::new(false);

/// Reload the app list in the background if it is older than a minute.
pub fn refresh_if_stale() {
    let stale = INDEX.read().unwrap().loaded.is_none_or(|t| t.elapsed() > Duration::from_secs(60));
    if !stale {
        return;
    }
    {
        let mut busy = REFRESHING.lock().unwrap();
        if *busy {
            return;
        }
        *busy = true;
    }
    std::thread::spawn(|| {
        let apps = enumerate();
        if !apps.is_empty() {
            let mut idx = INDEX.write().unwrap();
            idx.apps = apps;
            idx.loaded = Some(Instant::now());
        }
        *REFRESHING.lock().unwrap() = false;
    });
}

pub fn snapshot() -> Vec<App> {
    INDEX.read().unwrap().apps.clone()
}

/// Enumerate the AppsFolder synchronously. Also used before the first search.
pub fn load_now() {
    if INDEX.read().unwrap().loaded.is_none() {
        let apps = enumerate();
        let mut idx = INDEX.write().unwrap();
        idx.apps = apps;
        idx.loaded = Some(Instant::now());
    }
}

fn enumerate() -> Vec<App> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut out = Vec::new();
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        let mut seen = std::collections::HashSet::new();
        loop {
            let mut batch: [Option<IShellItem>; 32] = Default::default();
            let mut fetched = 0u32;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            for item in batch.into_iter().take(fetched as usize).flatten() {
                let (Some(name), Some(id)) =
                    (take(item.GetDisplayName(SIGDN_NORMALDISPLAY)), take(item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)))
                else {
                    continue;
                };
                let lower = name.to_lowercase();
                if lower.starts_with("uninstall") || name.starts_with("卸载") || is_document(&id) {
                    continue;
                }
                if !seen.insert(lower.clone()) {
                    continue;
                }
                out.push(App { name, lower, id });
            }
        }
        out
    }
}

/// Start-menu folders also hold readmes, help files and web links; those aren't apps.
fn is_document(id: &str) -> bool {
    let l = id.to_lowercase();
    [".txt", ".chm", ".pdf", ".htm", ".html", ".rtf", ".md", ".url"].iter().any(|e| l.ends_with(e))
}

fn take(r: windows::core::Result<PWSTR>) -> Option<String> {
    let p = r.ok()?;
    let s = unsafe { p.to_string().ok() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s.filter(|s| !s.is_empty())
}
