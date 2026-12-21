//! User settings, stored in `%APPDATA%\kitje\config.toml` and edited in the settings window.
//!
//! `KITJE_HOME` points kitje at another settings folder (and makes it a separate instance),
//! which keeps tests away from the real settings.

use std::path::PathBuf;
use std::sync::{LazyLock, RwLock};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Engine {
    /// Typed before the search, e.g. "g" in "g rust egui".
    pub keyword: String,
    pub name: String,
    /// `{q}` is replaced with the URL-encoded search.
    pub url: String,
}

impl Engine {
    pub fn new(keyword: &str, name: &str, url: &str) -> Self {
        Self { keyword: keyword.into(), name: name.into(), url: url.into() }
    }

    pub fn url_for(&self, query: &str) -> String {
        self.url.replace("{q}", &url_encode(query))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    /// Global shortcut, e.g. "Alt+Space", "Ctrl+Shift+Space", "Win+S".
    pub hotkey: String,
    /// "auto", "dark" or "light".
    pub theme: String,
    /// Interface language: "auto" (same as Windows), "zh", "en" or "nl".
    pub language: String,
    /// Decimal separator: "auto" (same as the Windows regional format), "dot" or "comma".
    pub number_format: String,
    /// Local currency: "auto" (the currency of the Windows regional format) or a code like "EUR".
    pub local_currency: String,
    /// Search files with Everything. Off is fallback mode: apps, windows, commands and the
    /// calculator only, and never a notification about Everything.
    pub use_everything: bool,
    /// In fallback mode, show a grey row where files would be, offering to install Everything.
    pub files_hint: bool,
    /// Window width in logical pixels.
    pub width: f32,
    /// Maximum number of result rows (section headers not counted).
    pub max_results: usize,
    /// Maximum number of applications shown.
    pub max_apps: usize,
    /// Hide the window as soon as it loses focus.
    pub hide_on_blur: bool,
    /// Animate the window and the result list.
    pub animations: bool,
    /// Find names with Chinese characters by their pinyin too (apps, windows, commands, history).
    pub pinyin: bool,

    /// Offer "search the web" under the results.
    pub web_fallback: bool,
    /// Keyword of the engine used for that row.
    pub default_engine: String,
    pub engines: Vec<Engine>,
    /// Inside a browser (issue #54), an engine keyword ("bd 天气") picks the engine.
    pub browser_keywords: bool,

    /// Exchange rates for "100 usd to cny" (downloaded from open.er-api.com, no search text sent).
    pub currency: bool,
    /// Lock, sleep, shut down, empty the recycle bin …
    pub system_commands: bool,
    /// Windows Settings pages and control panel tools.
    pub settings_pages: bool,
    /// Open windows matching the search, and all of them after the prefix.
    pub windows: bool,
    pub windows_prefix: String,
    /// Run a command line after the prefix.
    pub shell_prefix: String,
    /// "cmd", "powershell" or "pwsh".
    pub shell: String,
    /// Look up words online (Youdao) after the prefix. Only text after the prefix is sent.
    pub dictionary: bool,
    pub dictionary_prefix: String,

    /// Path fragments that are never shown in file results.
    pub exclude: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Alt+Space".into(),
            theme: "auto".into(),
            language: "auto".into(),
            number_format: "auto".into(),
            local_currency: "auto".into(),
            use_everything: true,
            files_hint: true,
            width: 720.0,
            max_results: 9,
            max_apps: 4,
            hide_on_blur: true,
            animations: true,
            pinyin: true,
            web_fallback: true,
            default_engine: "g".into(),
            engines: default_engines(),
            browser_keywords: true,
            currency: true,
            system_commands: true,
            settings_pages: true,
            windows: true,
            windows_prefix: "<".into(),
            shell_prefix: ">".into(),
            shell: "cmd".into(),
            dictionary: true,
            dictionary_prefix: "d".into(),
            exclude: DEFAULT_EXCLUDES.iter().map(|s| s.to_string()).collect(),
        }
    }
}

pub fn default_engines() -> Vec<Engine> {
    vec![
        Engine::new("g", "Google", "https://www.google.com/search?q={q}"),
        Engine::new("bd", "百度", "https://www.baidu.com/s?wd={q}"),
        Engine::new("b", "Bing", "https://www.bing.com/search?q={q}"),
        Engine::new("gh", "GitHub", "https://github.com/search?q={q}"),
        Engine::new("yt", "YouTube", "https://www.youtube.com/results?search_query={q}"),
        Engine::new("bili", "哔哩哔哩", "https://search.bilibili.com/all?keyword={q}"),
        Engine::new("zh", "知乎", "https://www.zhihu.com/search?q={q}"),
        Engine::new("wiki", "维基百科", "https://zh.wikipedia.org/w/index.php?search={q}"),
        Engine::new("tr", "Google 翻译", "https://translate.google.com/?sl=auto&tl=zh-CN&text={q}"),
    ]
}

pub const DEFAULT_EXCLUDES: &[&str] = &[
    "\\$Recycle.Bin\\",
    "\\System Volume Information\\",
    "\\Windows\\WinSxS\\",
    "\\Windows\\Prefetch\\",
    "\\Windows\\Containers\\",
    "\\ProgramData\\Docker\\",
    "\\Program Files\\WindowsApps\\",
    "\\Microsoft\\Windows\\Recent\\",
    "\\Windows\\servicing\\",
    "\\Windows\\SoftwareDistribution\\",
    "\\Windows\\Installer\\",
    "\\AppData\\Local\\Temp\\",
    "\\AppData\\Local\\Packages\\",
    "\\AppData\\Local\\Microsoft\\",
    "\\node_modules\\",
    "\\.git\\",
    "\\target\\debug\\",
    "\\target\\release\\",
];

const HEADER: &str = "# kitje settings. Change them in the settings window (tray menu → 设置), or edit\n\
# this file and choose 重新加载设置 in the tray menu.\n\n";

static CONFIG: LazyLock<RwLock<Config>> = LazyLock::new(|| {
    let cfg = load_from_disk();
    crate::i18n::apply(&cfg.language);
    RwLock::new(cfg)
});

/// Make a config the current one, and apply what follows from it right away.
fn install(cfg: Config) {
    crate::i18n::apply(&cfg.language);
    *CONFIG.write().unwrap() = cfg;
}

pub fn get() -> Config {
    CONFIG.read().unwrap().clone()
}

pub fn reload() -> Config {
    let cfg = load_from_disk();
    install(cfg.clone());
    cfg
}

/// The settings folder.
pub fn dir() -> PathBuf {
    if let Some(home) = std::env::var_os("KITJE_HOME") {
        return PathBuf::from(home);
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("kitje")
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

/// Appended to names of system-wide objects (mutex, IPC window) so a `KITJE_HOME` test
/// instance runs beside the real one.
pub fn instance_tag() -> String {
    match std::env::var_os("KITJE_HOME") {
        None => String::new(),
        Some(home) => {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            home.hash(&mut h);
            format!("-{:x}", h.finish())
        }
    }
}

/// Make sure the config file exists, writing the defaults if it doesn't.
pub fn ensure_file() -> PathBuf {
    let path = path();
    if !path.exists() {
        let _ = save(&Config::default());
    }
    path
}

pub fn save(cfg: &Config) -> std::io::Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = toml::to_string_pretty(cfg).map_err(std::io::Error::other)?;
    // Write then rename, so the launcher never reads a half-written file.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, format!("{HEADER}{body}"))?;
    std::fs::rename(tmp, &path)?;
    install(sanitize(cfg.clone()));
    Ok(())
}

fn load_from_disk() -> Config {
    let path = ensure_file();
    match std::fs::read_to_string(&path) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(cfg) => sanitize(cfg),
            Err(err) => {
                crate::win::message_box(&format!(
                    "Could not read {}:\n\n{err}\n\nUsing default settings.",
                    path.display()
                ));
                Config::default()
            }
        },
        Err(_) => Config::default(),
    }
}

pub fn sanitize(mut cfg: Config) -> Config {
    cfg.width = cfg.width.clamp(480.0, 1600.0);
    cfg.max_results = cfg.max_results.clamp(1, 30);
    cfg.max_apps = cfg.max_apps.min(cfg.max_results);
    if cfg.engines.is_empty() {
        cfg.engines = default_engines();
    }
    for p in [&mut cfg.windows_prefix, &mut cfg.shell_prefix, &mut cfg.dictionary_prefix] {
        *p = p.trim().to_string();
    }
    cfg
}

/// Percent-encode for a URL query value.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
