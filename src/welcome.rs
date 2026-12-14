//! The welcome wizard's rules, kept apart from its window (`welcome_ui`): when it opens,
//! which settings each interface language starts with, and the order of the greetings.

use std::path::Path;

use crate::config::{Config, Engine};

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

/// The greetings page 1 shows before the language list: the system language first, then the
/// other two, and back to the system language.
pub fn greeting_order(system: &str) -> Vec<&'static str> {
    let all = ["zh", "en", "nl"];
    let first = all.into_iter().find(|&l| l == system).unwrap_or("en");
    let mut order = vec![first];
    order.extend(all.into_iter().filter(|&l| l != first));
    order.push(first);
    order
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

    #[test]
    fn greetings_start_and_end_with_the_system_language() {
        assert_eq!(greeting_order("zh"), ["zh", "en", "nl", "zh"]);
        assert_eq!(greeting_order("nl"), ["nl", "zh", "en", "nl"]);
        assert_eq!(greeting_order("en"), ["en", "zh", "nl", "en"]);
    }
}
