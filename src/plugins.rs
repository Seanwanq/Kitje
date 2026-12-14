//! Results that don't come from Everything: system commands, Windows Settings pages, open
//! windows, web search, URLs, command lines and the dictionary prefix. All of it is local and
//! takes well under a millisecond, so it runs on the UI thread on every keystroke.

use crate::config::{Config, Engine};
use crate::everything::Kind;
use crate::i18n::{t, tf};
use crate::matching::Needle;
use crate::item::{Action, Icon, Item, SysCmd, Tint, glyph};
use crate::winlist;

#[derive(Default)]
pub struct Local {
    /// A prefix was typed: show only these results, skip the file search.
    pub exclusive: bool,
    /// Shown as a chip in the search bar, e.g. "命令行", "Google".
    pub mode: Option<String>,
    /// Goes first, above everything else.
    pub top: Option<Item>,
    /// Extra sections, in order.
    pub sections: Vec<(String, Vec<Item>)>,
    /// Look this up in the dictionary (online).
    pub dict_word: Option<String>,
    /// "Search the web for …", shown last.
    pub web: Option<Item>,
}

/// Bonus that lets a well-matching command compete with apps for the top hit.
const COMMAND_BONUS: i64 = 1400;

pub fn local(query: &str, cfg: &Config) -> Local {
    let q = query.trim();
    let mut out = Local::default();
    if q.is_empty() {
        return out;
    }

    // Prefix modes.
    if let Some(cmd) = strip_prefix(q, &cfg.shell_prefix) {
        return shell_mode(cmd.trim(), cfg);
    }
    if cfg.windows {
        if let Some(rest) = strip_prefix(q, &cfg.windows_prefix) {
            out.exclusive = true;
            out.mode = Some(t("windows.mode"));
            let items = windows_matching(&Needle::new(rest, cfg.pinyin), usize::MAX);
            if items.is_empty() {
                out.top = Some(Item::new(t("windows.none"), "", Icon::Glyph(glyph::WINDOW, Tint::Purple), Action::None));
            } else {
                out.sections.push((t("launcher.section.windows"), items));
            }
            return out;
        }
    }
    if cfg.dictionary && !cfg.dictionary_prefix.is_empty() {
        if let Some(word) = strip_word_prefix(q, &cfg.dictionary_prefix) {
            return dict_mode(word.trim());
        }
    }

    let needle = Needle::new(q, cfg.pinyin);

    // "g something": search the web with that engine.
    if let Some((kw, rest)) = q.split_once(' ') {
        let rest = rest.trim();
        if let Some(engine) = cfg.engines.iter().find(|e| e.keyword.eq_ignore_ascii_case(kw)) {
            if !rest.is_empty() {
                out.mode = Some(engine.name.clone());
                out.top = Some(web_item(engine, rest).score(i64::MAX / 2));
            }
        }
    }

    if out.top.is_none() {
        if let Some(url) = as_url(q) {
            out.top = Some(
                Item::new(tf("url.open", &[("url", &url)]), t("url.desc"), Icon::Glyph(glyph::LINK, Tint::Blue), Action::Open(url))
                    .score(i64::MAX / 2),
            );
        }
    }

    let long_enough = q.chars().count() >= 2 || !q.is_ascii();
    if long_enough {
        let mut commands = Vec::new();
        if cfg.system_commands {
            commands.extend(system_commands(&needle));
        }
        commands.extend(kitje_commands(&needle));
        if cfg.settings_pages {
            commands.extend(settings_pages(&needle));
        }
        commands.sort_by(|a, b| b.score.cmp(&a.score));
        commands.truncate(4);
        if !commands.is_empty() {
            out.sections.push((t("launcher.section.commands"), commands));
        }
        if cfg.windows {
            let wins = windows_matching(&needle, 3);
            if !wins.is_empty() {
                out.sections.push((t("launcher.section.windows"), wins));
            }
        }
    }

    // Not when an engine keyword already made web search the top hit.
    if cfg.web_fallback && out.mode.is_none() {
        let engine = cfg
            .engines
            .iter()
            .find(|e| e.keyword.eq_ignore_ascii_case(&cfg.default_engine))
            .or(cfg.engines.first());
        out.web = engine.map(|e| web_item(e, q));
    }
    out
}

/// "> dir" with prefix ">" gives "dir". Empty prefixes never match.
fn strip_prefix<'a>(q: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() { None } else { q.strip_prefix(prefix) }
}

/// Like `strip_prefix`, but a word prefix ("d") needs a space after it ("d apple").
fn strip_word_prefix<'a>(q: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = q.get(prefix.len()..)?;
    if !q[..prefix.len()].eq_ignore_ascii_case(prefix) {
        return None;
    }
    if prefix.chars().all(|c| c.is_alphanumeric()) {
        rest.starts_with(' ').then_some(rest)
    } else {
        Some(rest)
    }
}

fn best_score(needle: &Needle, names: &[&str]) -> i64 {
    names.iter().map(|n| needle.score(&n.to_lowercase())).max().unwrap_or(0)
}

fn web_item(engine: &Engine, q: &str) -> Item {
    Item::new(
        tf("web.search", &[("engine", &engine.name), ("query", q)]),
        tf("web.desc", &[("keyword", &engine.keyword), ("engine", &engine.name)]),
        Icon::Glyph(glyph::GLOBE, Tint::Blue),
        Action::Open(engine.url_for(q)),
    )
}

fn shell_mode(cmd: &str, cfg: &Config) -> Local {
    let shell = match cfg.shell.to_ascii_lowercase().as_str() {
        "powershell" => "Windows PowerShell".to_string(),
        "pwsh" => "PowerShell 7".to_string(),
        _ => t("shell.cmd"),
    };
    let top = if cmd.is_empty() {
        Item::new(t("shell.prompt"), tf("shell.runs_in", &[("shell", &shell)]), Icon::Glyph(glyph::TERMINAL, Tint::Gray), Action::None)
    } else {
        Item::new(
            tf("shell.run", &[("command", cmd)]),
            tf("shell.run_desc", &[("shell", &shell)]),
            Icon::Glyph(glyph::TERMINAL, Tint::Gray),
            Action::Run(cmd.to_string()),
        )
    };
    Local { exclusive: true, mode: Some(t("shell.mode")), top: Some(top), ..Default::default() }
}

fn dict_mode(word: &str) -> Local {
    let mut out = Local { exclusive: true, mode: Some(t("dictionary.mode")), ..Default::default() };
    if word.is_empty() {
        out.top = Some(Item::new(
            t("dictionary.prompt"),
            t("dictionary.prompt_desc"),
            Icon::Glyph(glyph::BOOK, Tint::Green),
            Action::None,
        ));
        return out;
    }
    out.dict_word = Some(word.to_string());
    out.web = Some(Item::new(
        tf("dictionary.open_web", &[("word", word)]),
        t("dictionary.open_web_desc"),
        Icon::Glyph(glyph::GLOBE, Tint::Green),
        Action::Open(crate::online::dict_web_url(word)),
    ));
    out
}

fn windows_matching(needle: &Needle, max: usize) -> Vec<Item> {
    let mut items: Vec<Item> = winlist::list()
        .into_iter()
        .filter_map(|w| {
            let program = winlist::program_name(&w.exe);
            let score = if needle.is_empty() {
                1
            } else {
                needle.score(&w.title.to_lowercase()).max(needle.score(&program.to_lowercase()))
            };
            if score <= 0 || (max != usize::MAX && score < 400) {
                return None;
            }
            let icon = if w.exe.is_empty() {
                Icon::Glyph(glyph::WINDOW, Tint::Purple)
            } else {
                Icon::Path(w.exe.clone(), Kind::File)
            };
            Some(
                Item::new(w.title, tf("windows.switch_to", &[("program", &program)]), icon, Action::Switch(w.hwnd))
                    .score(score + COMMAND_BONUS - 700),
            )
        })
        .collect();
    if !needle.is_empty() {
        items.sort_by(|a, b| b.score.cmp(&a.score));
    }
    items.truncate(max);
    items
}

fn system_commands(needle: &Needle) -> Vec<Item> {
    use SysCmd::*;
    let list: &[(SysCmd, &str, &str, char, Tint, &[&str])] = &[
        (Lock, "锁定电脑", "系统命令", glyph::LOCK, Tint::Orange, &["锁定电脑", "锁屏", "锁定", "lock", "lock screen"]),
        (Sleep, "睡眠", "系统命令", glyph::SLEEP, Tint::Purple, &["睡眠", "sleep", "suspend"]),
        (Hibernate, "休眠", "系统命令 · 需要再按一次 Enter 确认", glyph::MOON, Tint::Purple, &["休眠", "hibernate"]),
        (Shutdown, "关机", "系统命令 · 需要再按一次 Enter 确认", glyph::POWER, Tint::Red, &["关机", "shutdown", "shut down", "power off"]),
        (Restart, "重启", "系统命令 · 需要再按一次 Enter 确认", glyph::RESTART, Tint::Orange, &["重启", "重新启动", "restart", "reboot"]),
        (SignOut, "注销", "系统命令 · 需要再按一次 Enter 确认", glyph::SIGN_OUT, Tint::Gray, &["注销", "登出", "sign out", "log off", "logout", "log out"]),
        (EmptyRecycleBin, "清空回收站", "系统命令", glyph::DELETE, Tint::Red, &["清空回收站", "empty recycle bin", "empty trash", "recycle bin"]),
    ];
    let mut out: Vec<Item> = list
        .iter()
        .filter_map(|(cmd, title, sub, g, tint, names)| {
            let s = best_score(needle, names);
            (s >= 550).then(|| Item::new(*title, *sub, Icon::Glyph(*g, *tint), Action::System(*cmd)).score(s + COMMAND_BONUS))
        })
        .collect();
    let s = best_score(needle, &["回收站", "recycle bin", "trash"]);
    if s >= 550 {
        out.push(
            Item::new("回收站", "打开回收站", Icon::Glyph(glyph::DELETE, Tint::Gray), Action::Open("shell:RecycleBinFolder".into()))
                .score(s + COMMAND_BONUS),
        );
    }
    out
}

fn kitje_commands(needle: &Needle) -> Vec<Item> {
    let list: &[(SysCmd, &str, &str, char, &[&str])] = &[
        (SysCmd::KitjeSettings, "kitje 设置", "快捷键、主题、插件和搜索引擎", glyph::SETTINGS, &["kitje 设置", "kitje settings", "kitje", "preferences", "偏好设置"]),
        (SysCmd::KitjeReload, "重新加载 kitje 设置", "kitje", glyph::RELOAD, &["重新加载", "reload kitje", "kitje reload"]),
        (SysCmd::KitjeQuit, "退出 kitje", "kitje", glyph::CLOSE, &["退出 kitje", "quit kitje", "exit kitje", "kitje quit"]),
    ];
    list.iter()
        .filter_map(|(cmd, title, sub, g, names)| {
            let s = best_score(needle, names);
            (s >= 550).then(|| Item::new(*title, *sub, Icon::Glyph(*g, Tint::Accent), Action::System(*cmd)).score(s + COMMAND_BONUS - 300))
        })
        .collect()
}

/// (title, what to open, glyph, other names)
const SETTINGS: &[(&str, &str, char, &[&str])] = &[
    ("显示", "ms-settings:display", glyph::DISPLAY, &["display", "屏幕", "分辨率", "resolution", "缩放", "scale", "亮度", "brightness"]),
    ("夜间模式", "ms-settings:nightlight", glyph::DISPLAY, &["night light", "护眼"]),
    ("声音", "ms-settings:sound", glyph::VOLUME, &["sound", "音量", "volume", "音频", "audio", "麦克风", "microphone"]),
    ("通知", "ms-settings:notifications", glyph::BELL, &["notifications", "勿扰", "do not disturb"]),
    ("电源和电池", "ms-settings:powersleep", glyph::BATTERY, &["power", "battery", "电池", "电源", "节能"]),
    ("存储", "ms-settings:storagesense", glyph::DRIVE, &["storage", "磁盘空间", "disk space"]),
    ("多任务处理", "ms-settings:multitasking", glyph::WINDOW, &["multitasking", "贴靠", "snap", "虚拟桌面"]),
    ("剪贴板", "ms-settings:clipboard", glyph::CLIPBOARD, &["clipboard", "剪贴板历史"]),
    ("关于本机", "ms-settings:about", glyph::INFO, &["about", "系统信息", "system info", "电脑名称", "pc name", "版本"]),
    ("蓝牙和设备", "ms-settings:bluetooth", glyph::BLUETOOTH, &["bluetooth", "设备", "devices"]),
    ("打印机和扫描仪", "ms-settings:printers", glyph::PRINTER, &["printers", "打印", "print", "扫描仪"]),
    ("鼠标", "ms-settings:mousetouchpad", glyph::MOUSE, &["mouse", "触摸板", "touchpad"]),
    ("输入", "ms-settings:typing", glyph::KEYBOARD, &["typing", "键盘", "keyboard"]),
    ("WLAN", "ms-settings:network-wifi", glyph::WIFI, &["wifi", "wi-fi", "无线", "wireless"]),
    ("网络和 Internet", "ms-settings:network-status", glyph::NETWORK, &["network", "网络", "internet", "以太网", "ethernet"]),
    ("代理", "ms-settings:network-proxy", glyph::NETWORK, &["proxy", "代理服务器"]),
    ("VPN", "ms-settings:network-vpn", glyph::SHIELD, &["vpn"]),
    ("个性化", "ms-settings:personalization", glyph::PERSONALIZE, &["personalization", "外观"]),
    ("背景", "ms-settings:personalization-background", glyph::PERSONALIZE, &["background", "壁纸", "wallpaper", "桌面背景"]),
    ("颜色", "ms-settings:colors", glyph::PERSONALIZE, &["colors", "深色模式", "dark mode", "浅色模式", "light mode", "主题色", "accent"]),
    ("主题", "ms-settings:themes", glyph::PERSONALIZE, &["themes", "theme"]),
    ("任务栏", "ms-settings:taskbar", glyph::APPS, &["taskbar"]),
    ("字体", "ms-settings:fonts", glyph::FONT, &["fonts", "font"]),
    ("安装的应用", "ms-settings:appsfeatures", glyph::APPS, &["apps", "installed apps", "卸载", "uninstall", "应用和功能", "programs"]),
    ("默认应用", "ms-settings:defaultapps", glyph::APPS, &["default apps", "默认程序", "打开方式"]),
    ("启动应用", "ms-settings:startupapps", glyph::APPS, &["startup apps", "开机启动", "自启动", "startup"]),
    ("账户信息", "ms-settings:yourinfo", glyph::PERSON, &["account", "账户", "账号", "your info"]),
    ("登录选项", "ms-settings:signinoptions", glyph::LOCK, &["sign-in options", "密码", "password", "pin", "windows hello"]),
    ("日期和时间", "ms-settings:dateandtime", glyph::CLOCK, &["date", "time", "时间", "日期", "时区", "time zone"]),
    ("语言和区域", "ms-settings:regionlanguage", glyph::LANGUAGE, &["language", "region", "语言", "区域", "输入法", "ime"]),
    ("Windows 更新", "ms-settings:windowsupdate", glyph::UPDATE, &["windows update", "更新", "update", "系统更新"]),
    ("隐私和安全性", "ms-settings:privacy", glyph::SHIELD, &["privacy", "隐私", "安全", "security", "权限", "permissions"]),
    ("Windows 安全中心", "windowsdefender:", glyph::SHIELD, &["windows security", "defender", "杀毒", "防火墙", "firewall", "antivirus"]),
    ("开发者选项", "ms-settings:developers", glyph::CODE, &["developers", "developer mode", "开发人员", "开发者模式"]),
    ("Windows 设置", "ms-settings:", glyph::SETTINGS, &["settings", "windows settings", "设置", "系统设置"]),
    // Classic tools.
    ("控制面板", "control.exe", glyph::TOOLS, &["control panel", "control"]),
    ("设备管理器", "devmgmt.msc", glyph::TOOLS, &["device manager", "驱动", "driver"]),
    ("任务管理器", "taskmgr.exe", glyph::TOOLS, &["task manager", "taskmgr", "进程", "processes"]),
    ("服务", "services.msc", glyph::TOOLS, &["services"]),
    ("磁盘管理", "diskmgmt.msc", glyph::DRIVE, &["disk management", "分区", "partition"]),
    ("计算机管理", "compmgmt.msc", glyph::TOOLS, &["computer management"]),
    ("事件查看器", "eventvwr.msc", glyph::TOOLS, &["event viewer", "日志", "event log"]),
    ("任务计划程序", "taskschd.msc", glyph::CLOCK, &["task scheduler", "计划任务"]),
    ("注册表编辑器", "regedit.exe", glyph::TOOLS, &["registry", "regedit", "注册表"]),
    ("环境变量", "rundll32.exe|sysdm.cpl,EditEnvironmentVariables", glyph::CODE, &["environment variables", "env", "path", "系统变量"]),
    ("系统属性", "sysdm.cpl", glyph::INFO, &["system properties", "高级系统设置"]),
    ("网络连接", "ncpa.cpl", glyph::NETWORK, &["network connections", "网卡", "适配器", "adapter"]),
    ("程序和功能", "appwiz.cpl", glyph::APPS, &["programs and features", "卸载程序"]),
    ("电源选项", "powercfg.cpl", glyph::BATTERY, &["power options", "电源计划"]),
    ("资源监视器", "resmon.exe", glyph::TOOLS, &["resource monitor", "resmon"]),
    ("组策略", "gpedit.msc", glyph::TOOLS, &["group policy", "gpedit"]),
];

fn settings_pages(needle: &Needle) -> Vec<Item> {
    SETTINGS
        .iter()
        .filter_map(|(title, target, g, names)| {
            let s = needle.score(&title.to_lowercase()).max(best_score(needle, names));
            if s < 550 {
                return None;
            }
            let (action, sub) = match target.split_once('|') {
                Some((exe, args)) => (Action::Launch { exe: exe.into(), args: args.into() }, "系统工具"),
                None if target.starts_with("ms-settings:") => (Action::Open(target.to_string()), "Windows 设置"),
                None => (Action::Open(target.to_string()), "系统工具"),
            };
            Some(Item::new(*title, sub, Icon::Glyph(*g, Tint::Gray), action).score(s + COMMAND_BONUS - 100))
        })
        .collect()
}

/// Something to open in the browser: "github.com", "https://…", "localhost:3000", "10.0.0.1".
pub fn as_url(q: &str) -> Option<String> {
    if q.contains(char::is_whitespace) || q.len() < 4 {
        return None;
    }
    let lower = q.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return (q.len() > 8).then(|| q.to_string());
    }
    if lower.starts_with("www.") || lower.starts_with("localhost:") {
        return Some(format!("http{}://{q}", if lower.starts_with("www.") { "s" } else { "" }));
    }
    let host = lower.split(['/', '?', '#']).next().unwrap_or("");
    let host_only = match host.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    };
    let parts: Vec<&str> = host_only.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok()) {
        return Some(format!("http://{q}"));
    }
    const TLDS: &[&str] = &[
        "com", "cn", "org", "net", "io", "dev", "app", "ai", "co", "me", "gov", "edu", "uk", "de", "jp", "tv", "cc",
        "xyz", "info", "top", "tech", "site", "us", "eu", "fr", "hk", "tw", "kr", "ru", "nl", "ca", "au", "in",
    ];
    let valid_label = |l: &&str| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if parts.len() >= 2 && parts.iter().all(valid_label) && TLDS.contains(parts.last().unwrap()) {
        return Some(format!("https://{q}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(as_url("github.com").as_deref(), Some("https://github.com"));
        assert_eq!(as_url("github.com/foo?x=1").as_deref(), Some("https://github.com/foo?x=1"));
        assert_eq!(as_url("https://a.b").as_deref(), Some("https://a.b"));
        assert_eq!(as_url("localhost:3000").as_deref(), Some("http://localhost:3000"));
        assert_eq!(as_url("192.168.1.1").as_deref(), Some("http://192.168.1.1"));
        assert_eq!(as_url("readme.md"), None);
        assert_eq!(as_url("main.rs"), None);
        assert_eq!(as_url("report 2023.com"), None);
        assert_eq!(as_url("1.2.3"), None);
    }

    #[test]
    fn prefixes() {
        assert_eq!(strip_word_prefix("d apple", "d"), Some(" apple"));
        assert_eq!(strip_word_prefix("docs", "d"), None);
        assert_eq!(strip_word_prefix("D apple", "d"), Some(" apple"));
        assert_eq!(strip_word_prefix("?apple", "?"), Some("apple"));
        assert_eq!(strip_prefix("> dir", ">"), Some(" dir"));
        assert_eq!(strip_prefix("dir", ""), None);
    }

    #[test]
    fn launcher_text_follows_the_interface_language() {
        let cfg = Config::default();
        let has_han = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        for lang in [crate::i18n::Lang::En, crate::i18n::Lang::Nl] {
            crate::i18n::set_test_language(lang);
            for q in ["> ipconfig", ">", "d apple", "d ", "github.com", "g rust egui", "<", "report"] {
                let l = local(q, &cfg);
                let mut texts: Vec<String> = l.mode.iter().cloned().collect();
                for it in l.top.iter().chain(l.web.iter()).chain(l.sections.iter().flat_map(|(_, s)| s.iter())) {
                    texts.extend([it.subtitle.clone()]);
                    if !matches!(it.action, Action::Switch(_)) {
                        texts.push(it.title.clone()); // window titles are other programs' text
                    }
                }
                texts.extend(l.sections.iter().map(|(title, _)| title.clone()));
                for text in texts {
                    assert!(!has_han(&text), "{lang:?} {q:?}: {text}");
                }
            }
        }
        crate::i18n::set_test_language(crate::i18n::Lang::Nl);
        assert_eq!(local("> dir", &cfg).top.unwrap().title, "dir uitvoeren");
        crate::i18n::set_test_language(crate::i18n::Lang::Zh);
        assert_eq!(local("> dir", &cfg).top.unwrap().title, "运行 dir");
    }

    #[test]
    fn commands_match_by_pinyin() {
        let mut cfg = Config::default();
        let finds = |l: &Local, a: &Action| l.sections.iter().any(|(_, items)| items.iter().any(|i| &i.action == a));
        assert!(finds(&local("guanji", &cfg), &Action::System(SysCmd::Shutdown)));
        assert!(finds(&local("gj", &cfg), &Action::System(SysCmd::Shutdown)));
        assert!(finds(&local("lanya", &cfg), &Action::Open("ms-settings:bluetooth".into())));
        cfg.pinyin = false;
        assert!(!finds(&local("guanji", &cfg), &Action::System(SysCmd::Shutdown)));
    }

    #[test]
    fn commands_match() {
        let cfg = Config::default();
        let l = local("关机", &cfg);
        assert!(l.sections.iter().any(|(_, items)| items.iter().any(|i| i.action == Action::System(SysCmd::Shutdown))));
        let l = local("lock", &cfg);
        assert!(l.sections.iter().any(|(_, items)| items.iter().any(|i| i.action == Action::System(SysCmd::Lock))));
        let l = local("> ipconfig", &cfg);
        assert!(l.exclusive);
        assert_eq!(l.top.unwrap().action, Action::Run("ipconfig".into()));
        let l = local("g rust egui", &cfg);
        assert!(matches!(l.top.unwrap().action, Action::Open(u) if u.contains("google.com/search?q=rust%20egui")));
        let l = local("d apple", &cfg);
        assert_eq!(l.dict_word.as_deref(), Some("apple"));
        let l = local("蓝牙", &cfg);
        assert!(l.sections.iter().any(|(_, items)| items.iter().any(|i| i.action == Action::Open("ms-settings:bluetooth".into()))));
    }
}
