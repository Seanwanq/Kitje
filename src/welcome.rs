//! The welcome wizard's rules, kept apart from its window (`welcome_ui`): when it opens,
//! which settings each interface language starts with, and how page 1 comes in.

use std::path::Path;

use crate::config::{Config, Engine};
use crate::i18n::Lang;

/// The wizard's pages, in order.
pub const PAGES: usize = 6;

/// First run: there is no settings file yet in the settings folder. (An upgrade from an older
/// kitje has one, so it is not a first run.)
pub fn is_first_run(dir: &Path) -> bool {
    !dir.join("config.toml").exists()
}

/// The settings a first run starts with when the interface language is `lang` ("zh", "en" or
/// "nl"). Chinese keeps kitje's usual defaults; English and Dutch turn the (English–Chinese)
/// dictionary off and keep international search engines only.
pub fn defaults_for(lang: &str) -> Config {
    let mut cfg = Config::default();
    apply_language_defaults(&mut cfg, lang);
    cfg
}

/// Change only what depends on the language, so choices made elsewhere in the wizard stay.
pub fn apply_language_defaults(cfg: &mut Config, lang: &str) {
    if lang == "zh" {
        cfg.dictionary = true;
        cfg.engines = crate::config::default_engines();
        cfg.default_engine = "g".into();
        return;
    }
    let translate = if lang == "nl" { "Google Vertalen" } else { "Google Translate" };
    cfg.dictionary = false;
    cfg.engines = vec![
        Engine::new("g", "Google", "https://www.google.com/search?q={q}"),
        Engine::new("b", "Bing", "https://www.bing.com/search?q={q}"),
        Engine::new("gh", "GitHub", "https://github.com/search?q={q}"),
        Engine::new("yt", "YouTube", "https://www.youtube.com/results?search_query={q}"),
        Engine::new("wiki", "Wikipedia", &format!("https://{lang}.wikipedia.org/w/index.php?search={{q}}")),
        Engine::new("tr", translate, &format!("https://translate.google.com/?sl=auto&tl={lang}&text={{q}}")),
    ];
    cfg.default_engine = "g".into();
}

/// The order page 1 lists the languages in (issue #49): the system's language first, then the
/// others in their usual order (`Lang::ALL`).
pub fn language_order(system: Lang) -> [Lang; Lang::ALL.len()] {
    let mut order = Lang::ALL;
    // Stable, so the others keep their order.
    order.sort_by_key(|&l| l != system);
    order
}

/// Page 1's entrance (issue #46), `t` seconds into it (`intro_time`): kitje's icon holds in the
/// middle, then moves up while the greeting and then the language list fade in under it. Each
/// value runs from 0 to 1, eased. It takes as long with any number of languages. The icon's own
/// fade-in keeps to when the icon came (`icon_shown`), not to this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Intro {
    /// How far the icon has moved from the middle up to its place.
    pub rise: f32,
    /// How far the greeting has faded in.
    pub greeting: f32,
    /// How far the language list (with its title and hint) has faded in.
    pub list: f32,
}

/// The icon fades in over this long.
const INTRO_ICON: f32 = 0.25;
/// How long the icon holds in the middle before it moves up.
const INTRO_HOLD: f32 = 0.40;
/// How long it takes to move up.
const INTRO_RISE: f32 = 0.45;
// When the greeting and the list start to fade in, and how long that takes.
const INTRO_GREETING: f32 = 0.55;
const INTRO_LIST: f32 = 0.65;
const INTRO_FADE: f32 = 0.30;
/// When the entrance is over.
pub const INTRO_END: f32 = INTRO_LIST + INTRO_FADE;

/// Where page 1's entrance is `t` seconds into it: the icon holds, then rises while the
/// greeting and then the list fade in. All of it is 1 from INTRO_END on.
pub fn intro(t: f32) -> Intro {
    let ease = crate::style::ease_out;
    Intro {
        rise: ease((t - INTRO_HOLD) / INTRO_RISE),
        greeting: ease((t - INTRO_GREETING) / INTRO_FADE),
        list: ease((t - INTRO_LIST) / INTRO_FADE),
    }
}

/// The longest the entrance waits for kitje's icon before it starts without it.
const INTRO_WAIT: f32 = 0.30;

/// How far into page 1's entrance it is (the `t` for `intro`), `open` seconds after the wizard's
/// first frame, when kitje's icon was first there at `icon_at` seconds (None: not yet). The shell
/// loads the icon on another thread, so the entrance waits for it rather than have it pop in
/// mid-way; an icon that is slow or never comes holds the page up for INTRO_WAIT at most.
pub fn intro_time(open: f32, icon_at: Option<f32>) -> f32 {
    let start = icon_at.map_or(INTRO_WAIT, |at| at.min(INTRO_WAIT));
    (open - start).max(0.0)
}

/// How far kitje's icon has faded (and grown) in, `open` seconds after the wizard's first frame,
/// when it was first there at `icon_at` seconds (None: not yet). It fades in over INTRO_ICON
/// from when it came, so one that comes after INTRO_WAIT still fades in, wherever the entrance
/// has got it to; one that comes in time is shown before the entrance moves it.
pub fn icon_shown(open: f32, icon_at: Option<f32>) -> f32 {
    icon_at.map_or(0.0, |at| crate::style::ease_out((open - at) / INTRO_ICON))
}

/// Whether PowerToys Run is turned on, from PowerToys' general settings file
/// (`%LOCALAPPDATA%\Microsoft\PowerToys\settings.json`). It takes Alt+Space by default.
pub fn powertoys_run_enabled(settings_json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(settings_json)
        .ok()
        .and_then(|v| v["enabled"]["PowerToys Run"].as_bool())
        .unwrap_or(false)
}

/// Whether PowerToys is running with PowerToys Run turned on.
pub fn powertoys_run_active() -> bool {
    let running = crate::troubleshoot::process_running("PowerToys.exe");
    let file = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join(r"Microsoft\PowerToys\settings.json"));
    running && file.and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|json| powertoys_run_enabled(&json))
}

/// One card on the "try it" page: what it types into the launcher, and the key of the grey
/// line under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub input: String,
    pub label: &'static str,
}

/// The four example cards for the interface language `lang` and the settings: `wx` (WeChat
/// by its pinyin initials) only in Chinese, the dictionary only when it is on.
pub fn examples(lang: &str, cfg: &Config) -> Vec<Example> {
    let ex = |input: String, label| Example { input, label };
    let mut all = vec![ex("chrome".into(), "welcome.try.chrome")];
    if lang == "zh" {
        all.push(ex("wx".into(), "welcome.try.wx"));
    }
    all.push(ex("12*3".into(), "welcome.try.calc"));
    if cfg.dictionary {
        all.push(ex(format!("{} apple", cfg.dictionary_prefix.trim()), "welcome.try.dict"));
    }
    all.push(ex(format!("{} ipconfig", cfg.shell_prefix.trim()), "welcome.try.shell"));
    // Only three of the above in English or Dutch without the dictionary: a web search fills
    // the fourth card.
    all.push(ex(format!("{} kitje", cfg.default_engine), "welcome.try.web"));
    all.truncate(4);
    all
}

/// The keys of a shortcut ("Alt+Space") as Windows virtual-key codes, one group per key: the
/// shortcut is held when one key of every group is down (either Windows key). None for a key
/// the shortcut page cannot watch.
pub fn hotkey_keys(hotkey: &str) -> Option<Vec<Vec<u16>>> {
    let key = |name: &str| -> Option<Vec<u16>> {
        let lower = name.to_ascii_lowercase();
        let name = lower.strip_prefix("key").or_else(|| lower.strip_prefix("digit")).filter(|r| r.len() == 1).unwrap_or(&lower);
        let vk = match name {
            "ctrl" | "control" => 0x11,
            "alt" => 0x12,
            "shift" => 0x10,
            "win" | "windows" | "super" | "meta" | "cmd" => return Some(vec![0x5B, 0x5C]),
            "space" => 0x20,
            "enter" | "return" => 0x0D,
            "tab" => 0x09,
            "esc" | "escape" => 0x1B,
            "backspace" => 0x08,
            "backquote" | "`" => 0xC0,
            "minus" | "-" => 0xBD,
            "equal" | "=" => 0xBB,
            "comma" | "," => 0xBC,
            "period" | "." => 0xBE,
            "slash" | "/" => 0xBF,
            "semicolon" | ";" => 0xBA,
            "bracketleft" | "[" => 0xDB,
            "bracketright" | "]" => 0xDD,
            "backslash" | "\\" => 0xDC,
            "quote" | "'" => 0xDE,
            "left" | "arrowleft" => 0x25,
            "up" | "arrowup" => 0x26,
            "right" | "arrowright" => 0x27,
            "down" | "arrowdown" => 0x28,
            "home" => 0x24,
            "end" => 0x23,
            "pageup" => 0x21,
            "pagedown" => 0x22,
            "insert" => 0x2D,
            "delete" => 0x2E,
            n if n.len() == 1 && n.as_bytes()[0].is_ascii_alphanumeric() => n.as_bytes()[0].to_ascii_uppercase() as u16,
            n => match n.strip_prefix('f').and_then(|d| d.parse::<u16>().ok()) {
                Some(f @ 1..=24) => 0x70 + f - 1,
                _ => return None,
            },
        };
        Some(vec![vk])
    };
    let parts: Vec<&str> = hotkey.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    parts.into_iter().map(key).collect()
}

/// "Hello" in each interface language.
pub fn hello(lang: &str) -> &'static str {
    match lang {
        "zh" => "你好",
        "nl" => "Hallo",
        _ => "Hello",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keywords(cfg: &Config) -> Vec<&str> {
        cfg.engines.iter().map(|e| e.keyword.as_str()).collect()
    }

    fn engine<'a>(cfg: &'a Config, keyword: &str) -> &'a Engine {
        cfg.engines.iter().find(|e| e.keyword == keyword).unwrap()
    }

    #[test]
    fn first_run_is_when_there_is_no_settings_file() {
        let dir = std::env::temp_dir().join(format!("kitje-welcome-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(is_first_run(&dir), "no folder at all");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(is_first_run(&dir), "an empty folder");
        std::fs::write(dir.join("history.txt"), "1\tC:\\a.txt\n").unwrap();
        assert!(is_first_run(&dir), "other files but no settings");
        std::fs::write(dir.join("config.toml"), "hotkey = \"Alt+Space\"\n").unwrap();
        assert!(!is_first_run(&dir), "settings from an older kitje");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chinese_keeps_the_usual_defaults() {
        assert_eq!(defaults_for("zh"), Config::default());
    }

    #[test]
    fn english_and_dutch_use_international_engines_and_no_dictionary() {
        for lang in ["en", "nl"] {
            let cfg = defaults_for(lang);
            assert!(!cfg.dictionary, "{lang}: the dictionary is English–Chinese");
            assert_eq!(keywords(&cfg), ["g", "b", "gh", "yt", "wiki", "tr"], "{lang}");
            assert_eq!(cfg.default_engine, "g");
            // Everything else is as usual.
            assert_eq!(Config { dictionary: true, engines: Config::default().engines, ..cfg }, Config::default());
        }
        assert_eq!(engine(&defaults_for("en"), "wiki").url, "https://en.wikipedia.org/w/index.php?search={q}");
        assert_eq!(engine(&defaults_for("nl"), "wiki").url, "https://nl.wikipedia.org/w/index.php?search={q}");
        assert_eq!(engine(&defaults_for("en"), "tr").url, "https://translate.google.com/?sl=auto&tl=en&text={q}");
        assert_eq!(engine(&defaults_for("nl"), "tr").url, "https://translate.google.com/?sl=auto&tl=nl&text={q}");
        assert_eq!(engine(&defaults_for("nl"), "wiki").name, "Wikipedia");
        assert_eq!(engine(&defaults_for("nl"), "tr").name, "Google Vertalen");
        assert_eq!(engine(&defaults_for("en"), "tr").name, "Google Translate");
    }

    #[test]
    fn switching_language_keeps_other_choices() {
        let mut cfg = Config { hotkey: "Ctrl+Space".into(), use_everything: false, ..defaults_for("zh") };
        apply_language_defaults(&mut cfg, "en");
        assert_eq!(cfg.hotkey, "Ctrl+Space");
        assert!(!cfg.use_everything);
        assert!(!cfg.dictionary);
        apply_language_defaults(&mut cfg, "zh");
        assert!(cfg.dictionary);
        assert_eq!(cfg.engines, Config::default().engines);
        assert_eq!(cfg.hotkey, "Ctrl+Space");
    }

    #[test]
    fn notices_when_powertoys_run_is_on() {
        let on = r#"{"startup":true,"enabled":{"AdvancedPaste":true,"PowerToys Run":true,"ColorPicker":false},"theme":"system"}"#;
        let off = r#"{"enabled":{"PowerToys Run":false,"ColorPicker":true}}"#;
        assert!(powertoys_run_enabled(on));
        assert!(!powertoys_run_enabled(off));
        assert!(!powertoys_run_enabled(r#"{"enabled":{"ColorPicker":true}}"#), "not listed");
        assert!(!powertoys_run_enabled(""), "no file");
        assert!(!powertoys_run_enabled("{not json"), "broken file");
    }

    fn inputs(lang: &str, cfg: &Config) -> Vec<String> {
        examples(lang, cfg).into_iter().map(|e| e.input).collect()
    }

    #[test]
    fn examples_fit_the_language_and_the_dictionary() {
        let zh = defaults_for("zh");
        assert_eq!(inputs("zh", &zh), ["chrome", "wx", "12*3", "d apple"]);
        let zh_no_dict = Config { dictionary: false, ..zh.clone() };
        assert_eq!(inputs("zh", &zh_no_dict), ["chrome", "wx", "12*3", "> ipconfig"]);
        let en_dict = Config { dictionary: true, ..defaults_for("en") };
        assert_eq!(inputs("en", &en_dict), ["chrome", "12*3", "d apple", "> ipconfig"]);
        // English and Dutch start without the dictionary: still four cards.
        assert_eq!(inputs("en", &defaults_for("en")), ["chrome", "12*3", "> ipconfig", "g kitje"]);
        assert_eq!(inputs("nl", &defaults_for("nl")), ["chrome", "12*3", "> ipconfig", "g kitje"]);
        // The prefixes are the ones in the settings.
        let own = Config { dictionary_prefix: "dict".into(), shell_prefix: "$".into(), dictionary: false, ..zh };
        assert_eq!(inputs("zh", &Config { dictionary: true, ..own.clone() })[3], "dict apple");
        assert_eq!(inputs("zh", &own)[3], "$ ipconfig");
        assert!(examples("zh", &defaults_for("zh")).iter().all(|e| e.label.starts_with("welcome.try.")));
    }

    #[test]
    fn shortcut_keys_as_virtual_keys() {
        assert_eq!(hotkey_keys("Alt+Space"), Some(vec![vec![0x12], vec![0x20]]));
        assert_eq!(hotkey_keys("ctrl + shift + k"), Some(vec![vec![0x11], vec![0x10], vec![0x4B]]));
        assert_eq!(hotkey_keys("Win+S"), Some(vec![vec![0x5B, 0x5C], vec![0x53]]));
        assert_eq!(hotkey_keys("Ctrl+Alt+F12"), Some(vec![vec![0x11], vec![0x12], vec![0x7B]]));
        assert_eq!(hotkey_keys("Alt+Backquote"), Some(vec![vec![0x12], vec![0xC0]]));
        assert_eq!(hotkey_keys("Ctrl+1"), Some(vec![vec![0x11], vec![0x31]]));
        assert_eq!(hotkey_keys("Ctrl+KeyJ"), Some(vec![vec![0x11], vec![0x4A]]));
        assert_eq!(hotkey_keys("Ctrl+Nonsense"), None);
        assert_eq!(hotkey_keys(""), None);
    }

    #[test]
    fn the_icon_holds_in_the_middle_then_moves_up() {
        // Stays in the middle for 0.4 s.
        assert_eq!(intro(0.0).rise, 0.0);
        assert_eq!(intro(0.39).rise, 0.0, "still in the middle");
        // Then moves up over 0.45 s.
        let half = intro(0.4 + 0.225).rise;
        assert!(half > 0.0 && half < 1.0, "moving at {half}");
        assert_eq!(intro(0.85).rise, 1.0, "up by 0.85 s");
        assert_eq!(intro(5.0).rise, 1.0, "and stays up");
    }

    #[test]
    fn the_greeting_then_the_list_fade_in_as_the_icon_moves_up() {
        for t in [0.0, 0.2, 0.4] {
            assert_eq!((intro(t).greeting, intro(t).list), (0.0, 0.0), "nothing but the icon at {t}");
        }
        // The greeting comes first, the list after it.
        let t = steps(0.4, 0.85).find(|&t| intro(t).greeting > 0.0).expect("greeting during the move");
        assert_eq!(intro(t).list, 0.0, "the list waits for the greeting");
        assert!(steps(0.4, INTRO_END).all(|t| intro(t).list <= intro(t).greeting));
        // All of it is over in about a second.
        let shown = Intro { rise: 1.0, greeting: 1.0, list: 1.0 };
        assert_eq!(intro(1.0), shown);
        assert_eq!(intro(INTRO_END), shown, "over at INTRO_END");
        assert!(intro(INTRO_END - 0.05).list < 1.0, "and not long before");
        // Never goes back.
        let frames: Vec<Intro> = steps(0.0, 1.2).map(intro).collect();
        for w in frames.windows(2) {
            let (a, b) = (w[0], w[1]);
            assert!(a.rise <= b.rise && a.greeting <= b.greeting && a.list <= b.list, "{a:?} → {b:?}");
        }
    }

    #[test]
    fn the_entrance_waits_for_the_icon_but_not_for_long() {
        // Nothing moves while the icon is still loading.
        assert_eq!(intro_time(0.0, None), 0.0);
        assert_eq!(intro_time(0.2, None), 0.0, "still waiting for the icon");
        // It starts when the icon is there, from the beginning.
        assert_eq!(intro_time(0.12, Some(0.12)), 0.0);
        assert!((intro_time(0.62, Some(0.12)) - 0.5).abs() < 1e-6);
        // An icon that is there at once: no wait at all.
        assert!((intro_time(0.4, Some(0.0)) - 0.4).abs() < 1e-6);
        // An icon that never comes (or comes late) holds the page up for 0.3 s at most.
        assert!((intro_time(0.5, None) - 0.2).abs() < 1e-6);
        assert!((intro_time(0.5, Some(0.45)) - 0.2).abs() < 1e-6, "a late icon does not restart it");
        // Never goes back, whenever the icon comes.
        for icon_at in [None, Some(0.0), Some(0.1), Some(0.29), Some(0.3), Some(0.7)] {
            let times: Vec<f32> = steps(0.0, 1.5)
                .map(|open| intro_time(open, icon_at.filter(|&at| at <= open)))
                .collect();
            assert!(times.windows(2).all(|w| w[0] <= w[1]), "{icon_at:?}: {times:?}");
        }
    }

    #[test]
    fn the_system_language_comes_first_then_the_usual_order() {
        assert_eq!(language_order(Lang::Zh), [Lang::Zh, Lang::En, Lang::Nl]);
        assert_eq!(language_order(Lang::En), [Lang::En, Lang::Zh, Lang::Nl]);
        assert_eq!(language_order(Lang::Nl), [Lang::Nl, Lang::Zh, Lang::En]);
    }

    #[test]
    fn the_icon_fades_in_when_it_comes_even_late() {
        // Not there yet: nothing to show.
        assert_eq!(icon_shown(0.5, None), 0.0);
        // Fades in over 0.25 s from when it came, whenever that is.
        for at in [0.0, 0.12, 0.3, 0.7, 2.0] {
            assert!(icon_shown(at, Some(at)) < 0.01, "starts hidden when it comes at {at}");
            let half = icon_shown(at + 0.12, Some(at));
            assert!(half > 0.0 && half < 1.0, "fading in at {half} when it came at {at}");
            assert_eq!(icon_shown(at + 0.25, Some(at)), 1.0, "fully shown 0.25 s after it came at {at}");
            assert!(steps(at, at + 0.5).all(|t| icon_shown(t, Some(at)) <= icon_shown(t + 0.01, Some(at))));
        }
        // An icon that comes in time is fully shown before the entrance moves it up.
        for at in [0.0, 0.12, 0.3] {
            let up = steps(at, 2.0).find(|&open| intro(intro_time(open, Some(at))).rise > 0.0).unwrap();
            assert_eq!(icon_shown(up, Some(at)), 1.0, "shown before it rises when it came at {at}");
        }
    }

    /// Times from `from` up to (not including) `to`, 10 ms apart.
    fn steps(from: f32, to: f32) -> impl Iterator<Item = f32> {
        let n = ((to - from) / 0.01).ceil() as usize;
        (0..n).map(move |i| from + i as f32 * 0.01)
    }
}
