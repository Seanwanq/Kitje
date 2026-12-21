//! Searching inside a result (issue #54): once the search field holds a folder's or a
//! browser's whole name, Tab turns it into a capsule, and what follows is searched in it.
//!
//! Each kind of scope says which results it can be made from, what typing inside it finds,
//! and how to tell it is still there. The capsule, the hint and the keys around them are the
//! launcher's (`app`) and the same for every kind.

use crate::browsers::Browser;
use crate::config::Config;
use crate::everything::Kind;
use crate::i18n::tf;
use crate::item::{Action, Icon, Item};

#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    /// Files and folders in this folder and below.
    Folder { name: String, path: String },
    /// Pass what is typed to this browser: an address as it is, anything else as a search.
    Browser {
        name: String,
        /// The app, `shell:AppsFolder\…`: its icon.
        app: String,
        /// The program to start with the address.
        exe: String,
    },
}

impl Scope {
    /// The scope a result can be turned into, if any.
    pub fn of(item: &Item, browsers: &[Browser]) -> Option<Scope> {
        match (&item.icon, item.kind()) {
            (_, Some(Kind::Folder)) => Some(Scope::Folder { name: item.title.clone(), path: item.path.clone() }),
            (Icon::Path(app, Kind::App), _) => {
                let b = browsers.iter().find(|b| b.name.eq_ignore_ascii_case(&item.title))?;
                Some(Scope::Browser { name: item.title.clone(), app: app.clone(), exe: b.handler.clone() })
            }
            _ => None,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Scope::Folder { name, .. } | Scope::Browser { name, .. } => name,
        }
    }

    /// The icon in the capsule: the folder's, or the browser app's.
    pub fn icon(&self) -> Icon {
        match self {
            Scope::Folder { path, .. } => Icon::Path(path.clone(), Kind::Folder),
            Scope::Browser { app, .. } => Icon::Path(app.clone(), Kind::App),
        }
    }

    /// The folder file searches are limited to.
    pub fn folder(&self) -> Option<&str> {
        match self {
            Scope::Folder { path, .. } => Some(path),
            Scope::Browser { .. } => None,
        }
    }

    /// Whether it can still be searched in: the folder is there, the browser installed.
    pub fn still_there(&self, browsers: &[Browser]) -> bool {
        match self {
            Scope::Folder { path, .. } => std::path::Path::new(path).is_dir(),
            Scope::Browser { exe, .. } => browsers.iter().any(|b| b.handler.eq_ignore_ascii_case(exe)),
        }
    }

    /// Results of `q` that the scope makes itself (the browser's row); files come from the
    /// search worker.
    pub fn items(&self, q: &str, cfg: &Config) -> Vec<Item> {
        match self {
            Scope::Folder { .. } => Vec::new(),
            Scope::Browser { name, app, exe } => browser_item(name, app, exe, q, cfg).into_iter().collect(),
        }
    }
}

/// The one row inside a browser: open `q` as it is when it looks like an address, else search
/// it, with the engine its keyword names (when that is allowed) or the default one.
fn browser_item(name: &str, app: &str, exe: &str, q: &str, cfg: &Config) -> Option<Item> {
    let q = q.trim();
    if q.is_empty() {
        return None;
    }
    let icon = Icon::Path(app.to_string(), Kind::App);
    if crate::plugins::as_url(q).is_some() {
        let title = tf("scope.open", &[("browser", name), ("address", q)]);
        return Some(Item::new(title, String::new(), icon, launch(exe, q)));
    }
    let keyword = cfg.browser_keywords.then(|| q.split_once(' ')).flatten().and_then(|(kw, rest)| {
        let rest = rest.trim();
        let engine = cfg.engines.iter().find(|e| e.keyword.eq_ignore_ascii_case(kw))?;
        (!rest.is_empty()).then_some((engine, rest))
    });
    let (engine, words) = match keyword {
        Some(found) => found,
        None => {
            let engine = cfg.engines.iter().find(|e| e.keyword.eq_ignore_ascii_case(&cfg.default_engine)).or(cfg.engines.first())?;
            (engine, q)
        }
    };
    let title = tf("scope.search", &[("browser", name), ("query", words)]);
    let subtitle = tf("scope.search_desc", &[("engine", &engine.name)]);
    Some(Item::new(title, subtitle, icon, launch(exe, &engine.url_for(words))))
}

/// Start the browser with one argument, quoted.
fn launch(exe: &str, arg: &str) -> Action {
    Action::Launch { exe: exe.to_string(), args: format!("\"{}\"", arg.replace('"', "%22")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome() -> Vec<Browser> {
        vec![Browser { name: "Google Chrome".into(), handler: r"C:\Chrome\chrome.exe".into() }]
    }

    fn app(title: &str) -> Item {
        let path = format!("shell:AppsFolder\\{title}");
        let item = Item::new(title, "", Icon::Path(path.clone(), Kind::App), Action::Open(path.clone()));
        Item { remember: true, path, ..item }
    }

    fn folder(path: &str) -> Item {
        let name = path.rsplit('\\').next().unwrap();
        let item = Item::new(name, "", Icon::Path(path.into(), Kind::Folder), Action::Open(path.into()));
        Item { remember: true, path: path.into(), ..item }
    }

    fn cfg() -> Config {
        Config::default()
    }

    fn action(scope: &Scope, q: &str) -> Option<Action> {
        scope.items(q, &cfg()).into_iter().next().map(|i| i.action)
    }

    #[test]
    fn folders_and_registered_browsers_can_be_searched_in() {
        assert_eq!(
            Scope::of(&folder(r"C:\work\project1"), &chrome()),
            Some(Scope::Folder { name: "project1".into(), path: r"C:\work\project1".into() })
        );
        let Some(Scope::Browser { exe, .. }) = Scope::of(&app("google chrome"), &chrome()) else { panic!() };
        assert_eq!(exe, r"C:\Chrome\chrome.exe");
        assert_eq!(Scope::of(&app("Notepad"), &chrome()), None);
        let file = Item { icon: Icon::Path(r"C:\a.txt".into(), Kind::File), ..folder(r"C:\a.txt") };
        assert_eq!(Scope::of(&file, &chrome()), None);
    }

    fn browser() -> Scope {
        Scope::of(&app("Google Chrome"), &chrome()).unwrap()
    }

    fn launched(args: &str) -> Option<Action> {
        Some(Action::Launch { exe: r"C:\Chrome\chrome.exe".into(), args: args.into() })
    }

    #[test]
    fn addresses_go_to_the_browser_as_typed() {
        assert_eq!(action(&browser(), "example.com/a"), launched("\"example.com/a\""));
        assert_eq!(action(&browser(), "https://x.org"), launched("\"https://x.org\""));
    }

    #[test]
    fn other_text_is_searched_with_the_default_engine() {
        assert_eq!(action(&browser(), "rust egui"), launched("\"https://www.google.com/search?q=rust%20egui\""));
    }

    #[test]
    fn an_engine_keyword_picks_the_engine_unless_turned_off() {
        let Some(Action::Launch { args, .. }) = action(&browser(), "bd 天气") else { panic!() };
        assert!(args.contains("baidu.com"), "{args}");
        let off = Config { browser_keywords: false, ..cfg() };
        let Some(Action::Launch { args, .. }) = browser().items("bd 天气", &off).into_iter().next().map(|i| i.action) else { panic!() };
        assert!(args.contains("google.com") && args.contains("bd%20"), "{args}");
    }

    #[test]
    fn rows_have_real_text_in_every_language() {
        use crate::i18n::{Lang, set_test_language};
        for lang in [Lang::Zh, Lang::En, Lang::Nl] {
            set_test_language(lang);
            for q in ["example.com", "rust egui"] {
                let item = browser().items(q, &cfg()).remove(0);
                assert!(!item.title.starts_with("scope.") && !item.subtitle.starts_with("scope."), "{lang:?}: {}", item.title);
            }
            let hint = tf("scope.hint", &[("name", "x")]);
            assert!(!hint.starts_with("scope."), "{lang:?}");
        }
    }

    #[test]
    fn nothing_typed_nothing_to_open() {
        assert!(browser().items("  ", &cfg()).is_empty());
        let f = Scope::of(&folder(r"C:\w"), &chrome()).unwrap();
        assert!(f.items("x", &cfg()).is_empty());
    }
}
