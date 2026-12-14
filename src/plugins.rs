//! Results that don't come from Everything: system commands, Windows Settings pages, open
//! windows, web search, URLs, command lines and the dictionary prefix. All of it is local and
//! takes well under a millisecond, so it runs on the UI thread on every keystroke.

use crate::catalog::{Command, KITJE, Names, RECYCLE_BIN, RECYCLE_BIN_KEYWORDS, SETTINGS, SYSTEM};
use crate::config::{Config, Engine};
use crate::everything::Kind;
use crate::i18n::{t, tf};
use crate::matching::Needle;
use crate::item::{Action, Icon, Item, Tint, glyph};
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

/// How well the query matches a name in any of the languages, or one of the other keywords.
fn names_score(needle: &Needle, names: &Names, keywords: &[&str]) -> i64 {
    best_score(needle, &names.all()).max(best_score(needle, keywords))
}

fn command_items(needle: &Needle, list: &[Command], bonus: i64) -> Vec<Item> {
    list.iter()
        .filter_map(|c| {
            let s = names_score(needle, &c.names, c.keywords);
            (s >= 550).then(|| Item::new(c.names.title(), t(c.desc), Icon::Glyph(c.glyph, c.tint), Action::System(c.cmd)).score(s + bonus))
        })
        .collect()
}

fn system_commands(needle: &Needle) -> Vec<Item> {
    let mut out = command_items(needle, SYSTEM, COMMAND_BONUS);
    let s = names_score(needle, &RECYCLE_BIN, RECYCLE_BIN_KEYWORDS);
    if s >= 550 {
        out.push(
            Item::new(RECYCLE_BIN.title(), t("commands.open_recycle_bin"), Icon::Glyph(glyph::DELETE, Tint::Gray), Action::Open("shell:RecycleBinFolder".into()))
                .score(s + COMMAND_BONUS),
        );
    }
    out
}

fn kitje_commands(needle: &Needle) -> Vec<Item> {
    command_items(needle, KITJE, COMMAND_BONUS - 300)
}

fn settings_pages(needle: &Needle) -> Vec<Item> {
    SETTINGS
        .iter()
        .filter_map(|p| {
            let s = names_score(needle, &p.names, p.keywords);
            if s < 550 {
                return None;
            }
            let sub = t(if p.is_settings_app() { "commands.settings_page" } else { "commands.system_tool" });
            Some(Item::new(p.names.title(), sub, Icon::Glyph(p.glyph, Tint::Gray), p.action()).score(s + COMMAND_BONUS - 100))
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
    use crate::item::SysCmd;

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

    fn found(l: &Local, a: &Action) -> Option<Item> {
        l.sections.iter().flat_map(|(_, items)| items).find(|i| &i.action == a).cloned()
    }

    #[test]
    fn commands_are_found_in_every_language() {
        use crate::i18n::Lang;
        let cfg = Config::default();
        let shutdown = Action::System(SysCmd::Shutdown);
        let display = Action::Open("ms-settings:display".into());
        for (lang, shutdown_title, display_title) in
            [(Lang::Zh, "关机", "屏幕"), (Lang::En, "Shut down", "Display"), (Lang::Nl, "Afsluiten", "Beeldscherm")]
        {
            crate::i18n::set_test_language(lang);
            for q in ["关机", "shutdown", "afsluiten"] {
                let item = found(&local(q, &cfg), &shutdown).unwrap_or_else(|| panic!("{lang:?} {q}"));
                assert_eq!(item.title, shutdown_title);
            }
            for q in ["屏幕", "display", "beeldscherm"] {
                let item = found(&local(q, &cfg), &display).unwrap_or_else(|| panic!("{lang:?} {q}"));
                assert_eq!(item.title, display_title);
            }
        }
    }

    #[test]
    fn every_command_and_page_has_three_names() {
        let has_han = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let names = SYSTEM.iter().map(|c| &c.names).chain(KITJE.iter().map(|c| &c.names)).chain(SETTINGS.iter().map(|p| &p.names));
        for n in names {
            assert!(!n.zh.trim().is_empty() && !n.en.trim().is_empty() && !n.nl.trim().is_empty(), "{n:?}");
            assert!(!has_han(n.en) && !has_han(n.nl), "{n:?}");
        }
    }

    #[test]
    fn every_page_is_found_by_its_name_in_each_language() {
        let cfg = Config::default();
        for page in SETTINGS {
            let action = page.action();
            for name in [page.names.zh, page.names.en, page.names.nl] {
                assert!(found(&local(name, &cfg), &action).is_some(), "{name}");
            }
        }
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
