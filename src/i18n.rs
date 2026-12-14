//! The **interface language** (GLOSSARY.md): Chinese, English or Dutch. It only decides what
//! kitje shows, never what can be searched.
//!
//! Each language is one TOML file in `locales/`, compiled into the exe. Look a text up with
//! `t("tray.open")`, or `tf("…", &[("name", value)])` to fill in `{name}`. A text missing
//! from a language falls back to English, then to the key itself, so nothing shows blank.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
    Nl,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Zh, Lang::En, Lang::Nl];

    /// The value stored in the settings file.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
            Lang::Nl => "nl",
        }
    }

    /// The language's own name, shown the same in every interface language.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Zh => "中文",
            Lang::En => "English",
            Lang::Nl => "Nederlands",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Lang::Zh => include_str!("../locales/zh.toml"),
            Lang::En => include_str!("../locales/en.toml"),
            Lang::Nl => include_str!("../locales/nl.toml"),
        }
    }
}

/// The interface language for a setting ("auto", "zh", "en", "nl") and the Windows display
/// language (e.g. "zh-TW", "nl-BE"). Following the system: any Chinese uses Simplified
/// Chinese, Dutch uses Dutch, everything else English.
pub fn resolve(setting: &str, system: &str) -> Lang {
    let pick = |s: &str| {
        let s = s.trim().to_ascii_lowercase();
        let primary = s.split(['-', '_']).next().unwrap_or("").to_string();
        match primary.as_str() {
            "zh" => Some(Lang::Zh),
            "nl" => Some(Lang::Nl),
            "en" => Some(Lang::En),
            _ => None,
        }
    };
    match setting.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => pick(system).unwrap_or(Lang::En),
        other => pick(other).unwrap_or_else(|| pick(system).unwrap_or(Lang::En)),
    }
}

type Table = HashMap<String, String>;

/// Flatten `[tray] open = "…"` into `tray.open`.
fn parse(source: &str) -> Table {
    fn walk(prefix: &str, v: &toml::Value, out: &mut Table) {
        match v {
            toml::Value::Table(t) => {
                for (k, v) in t {
                    let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    walk(&key, v, out);
                }
            }
            toml::Value::String(s) => {
                out.insert(prefix.to_string(), s.clone());
            }
            _ => {}
        }
    }
    let mut out = Table::new();
    if let Ok(table) = toml::from_str::<toml::Table>(source) {
        walk("", &toml::Value::Table(table), &mut out);
    }
    out
}

static TABLES: LazyLock<[Table; 3]> = LazyLock::new(|| Lang::ALL.map(|l| parse(l.source())));

static CURRENT: AtomicU8 = AtomicU8::new(1); // English until settings are read

fn index(lang: Lang) -> usize {
    match lang {
        Lang::Zh => 0,
        Lang::En => 1,
        Lang::Nl => 2,
    }
}

pub fn current() -> Lang {
    #[cfg(test)]
    if let Some(lang) = TEST_LANG.get() {
        return lang;
    }
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize % 3]
}

#[cfg(test)]
thread_local! {
    static TEST_LANG: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// Tests run in parallel: each sets the language for its own thread.
#[cfg(test)]
pub fn set_test_language(lang: Lang) {
    TEST_LANG.set(Some(lang));
}

pub fn set(lang: Lang) {
    CURRENT.store(index(lang) as u8, Ordering::Relaxed);
}

/// Text in a given language, falling back to English, then to the key.
pub fn text(lang: Lang, key: &str) -> String {
    lookup(&TABLES, lang, key)
}

fn lookup(tables: &[Table; 3], lang: Lang, key: &str) -> String {
    tables[index(lang)]
        .get(key)
        .filter(|s| !s.is_empty())
        .or_else(|| tables[index(Lang::En)].get(key).filter(|s| !s.is_empty()))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Text in the current interface language.
pub fn t(key: &str) -> String {
    text(current(), key)
}

/// Text in the current interface language with `{name}` placeholders filled in.
pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    fill(t(key), args)
}

fn fill(mut s: String, args: &[(&str, &str)]) -> String {
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

/// The Windows display language, e.g. "zh-CN".
pub fn system_language() -> String {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut len = 0u32;
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() || len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len)
            .is_err()
        {
            return String::new();
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }
}

/// Apply the language setting from the config ("auto" follows Windows).
pub fn apply(setting: &str) {
    set(resolve(setting, &system_language()));
}

/// The **number format** (GLOSSARY.md): which character marks the decimals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberFormat {
    /// `1.5`; a comma may group thousands, `;` or `,` separate function arguments.
    Dot,
    /// `1,5`; `;` separates function arguments, nothing groups thousands.
    Comma,
}

impl NumberFormat {
    /// For a setting ("auto", "dot", "comma") and the decimal separator of the Windows regional
    /// format. Following the system, anything but a comma counts as a point.
    pub fn resolve(setting: &str, system_decimal: &str) -> NumberFormat {
        match setting {
            "dot" => NumberFormat::Dot,
            "comma" => NumberFormat::Comma,
            _ if system_decimal.trim() == "," => NumberFormat::Comma,
            _ => NumberFormat::Dot,
        }
    }

    /// The format in use now. Reads the Windows regional format every time, so a change there
    /// applies without restarting kitje.
    pub fn current() -> NumberFormat {
        NumberFormat::resolve(&crate::config::get().number_format, &system_decimal())
    }
}

/// The decimal separator of the user's Windows regional format.
pub fn system_decimal() -> String {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL};
    // The registry holds what Settings last wrote, so it is current even in a long-running
    // process; the locale API is the fallback.
    if let Some(s) = crate::win::reg_string(windows::core::w!("Control Panel\\International"), windows::core::w!("sDecimal")) {
        return s;
    }
    let mut buf = [0u16; 8];
    let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), LOCALE_SDECIMAL, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_format_follows_the_system_decimal_separator() {
        assert_eq!(NumberFormat::resolve("auto", ","), NumberFormat::Comma);
        assert_eq!(NumberFormat::resolve("auto", "."), NumberFormat::Dot);
        assert_eq!(NumberFormat::resolve("auto", "\u{66b}"), NumberFormat::Dot); // Arabic decimal sign
        assert_eq!(NumberFormat::resolve("auto", ""), NumberFormat::Dot);
        assert_eq!(NumberFormat::resolve("comma", "."), NumberFormat::Comma);
        assert_eq!(NumberFormat::resolve("dot", ","), NumberFormat::Dot);
        assert_eq!(NumberFormat::resolve("nonsense", ","), NumberFormat::Comma);
    }
    #[test]
    fn follows_the_system_language() {
        assert_eq!(resolve("auto", "zh-CN"), Lang::Zh);
        assert_eq!(resolve("auto", "zh-TW"), Lang::Zh);
        assert_eq!(resolve("auto", "zh-Hant-HK"), Lang::Zh);
        assert_eq!(resolve("auto", "nl-NL"), Lang::Nl);
        assert_eq!(resolve("auto", "nl-BE"), Lang::Nl);
        assert_eq!(resolve("auto", "en-GB"), Lang::En);
        assert_eq!(resolve("auto", "de-DE"), Lang::En);
        assert_eq!(resolve("auto", "fr-FR"), Lang::En);
        assert_eq!(resolve("", ""), Lang::En);
    }

    #[test]
    fn a_chosen_language_wins() {
        assert_eq!(resolve("nl", "zh-CN"), Lang::Nl);
        assert_eq!(resolve("zh", "en-US"), Lang::Zh);
        assert_eq!(resolve("en", "nl-NL"), Lang::En);
        // An unknown value in a hand-edited file behaves like "auto".
        assert_eq!(resolve("klingon", "nl-NL"), Lang::Nl);
    }

    #[test]
    fn every_language_has_every_text() {
        let tables = &*TABLES;
        for (lang, table) in Lang::ALL.iter().zip(tables.iter()) {
            assert!(!table.is_empty(), "{lang:?} did not parse");
            for other in tables.iter() {
                for key in other.keys() {
                    assert!(table.contains_key(key), "{lang:?} is missing {key}");
                }
            }
            for (key, value) in table {
                assert!(!value.trim().is_empty(), "{lang:?} {key} is blank");
            }
        }
    }

    #[test]
    fn placeholders_match_across_languages() {
        let names = |s: &str| {
            let mut v: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n.to_string()).collect();
            v.sort();
            v
        };
        let tables = &*TABLES;
        for (key, en) in &tables[index(Lang::En)] {
            for lang in [Lang::Zh, Lang::Nl] {
                let other = &tables[index(lang)][key];
                assert_eq!(names(en), names(other), "{lang:?} {key}");
            }
        }
    }

    #[test]
    fn missing_text_falls_back_to_english_then_the_key() {
        let tables = [parse("[a]\nboth = \"中\"\nblank = \"\""), parse("[a]\nboth = \"en\"\nonly_en = \"EN\"\nblank = \"B\""), parse("")];
        assert_eq!(lookup(&tables, Lang::Zh, "a.both"), "中");
        assert_eq!(lookup(&tables, Lang::Zh, "a.only_en"), "EN");
        assert_eq!(lookup(&tables, Lang::Zh, "a.blank"), "B");
        assert_eq!(lookup(&tables, Lang::Nl, "a.only_en"), "EN");
        assert_eq!(lookup(&tables, Lang::Nl, "no.such.key"), "no.such.key");
    }

    #[test]
    fn fills_placeholders() {
        assert_eq!(fill("{n} of {m}".into(), &[("n", "3"), ("m", "9")]), "3 of 9");
    }
}
