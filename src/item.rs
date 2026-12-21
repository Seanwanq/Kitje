//! A result row, whoever produced it.

use crate::everything::{Hit, Kind};

/// Icon of a row: a shell icon for a path, or a glyph from Segoe Fluent Icons on a coloured tile.
#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    Path(String, Kind),
    Glyph(char, Tint),
}

/// Tile colours for glyph icons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    Accent,
    Orange,
    Red,
    Green,
    Blue,
    Purple,
    Gray,
}

impl Tint {
    /// The tile's colour; `accent` is the window's accent (`style::accent`).
    pub fn rgb(self, accent: [u8; 3]) -> [u8; 3] {
        match self {
            Tint::Accent => accent,
            Tint::Orange => [255, 149, 0],
            Tint::Red => [255, 69, 58],
            Tint::Green => [48, 176, 82],
            Tint::Blue => [0, 122, 255],
            Tint::Purple => [175, 82, 222],
            Tint::Gray => [120, 120, 128],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SysCmd {
    Lock,
    Sleep,
    Hibernate,
    Shutdown,
    Restart,
    SignOut,
    EmptyRecycleBin,
    KitjeSettings,
    KitjeReload,
    KitjeQuit,
}

impl SysCmd {
    /// Needs a second Enter: these can't be undone.
    pub fn needs_confirm(self) -> bool {
        matches!(self, SysCmd::Shutdown | SysCmd::Restart | SysCmd::SignOut | SysCmd::Hibernate)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A file, folder, app, URL, `ms-settings:` page …: whatever ShellExecute opens.
    Open(String),
    /// A program with arguments.
    Launch { exe: String, args: String },
    /// An address, in the browser that registered this http ProgId.
    OpenWith { progid: String, url: String },
    Copy(String),
    StartEverything,
    /// Open the Everything troubleshooter (the hint row in fallback mode).
    Troubleshoot,
    /// A command line, run in a console.
    Run(String),
    /// Bring this window (HWND) to the front.
    Switch(isize),
    System(SysCmd),
    /// Nothing to do (an information row).
    None,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    /// Path for "show in folder" and "copy path"; empty when there is none.
    pub path: String,
    pub icon: Icon,
    pub action: Action,
    /// Higher is better; used to pick the top hit.
    pub score: i64,
    /// Remember it in the history when opened (files and apps).
    pub remember: bool,
}

impl Item {
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>, icon: Icon, action: Action) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            path: String::new(),
            icon,
            action,
            score: 0,
            remember: false,
        }
    }

    pub fn score(mut self, score: i64) -> Self {
        self.score = score;
        self
    }

    pub fn from_hit(h: &Hit) -> Self {
        let subtitle = match h.kind {
            Kind::App => crate::i18n::t("launcher.app_subtitle"),
            _ => h.dir.clone(),
        };
        Self {
            title: h.title.clone(),
            subtitle,
            path: h.path.clone(),
            icon: Icon::Path(h.path.clone(), h.kind),
            action: Action::Open(h.path.clone()),
            score: h.score,
            remember: true,
        }
    }

    pub fn kind(&self) -> Option<Kind> {
        match &self.icon {
            Icon::Path(_, k) if self.remember => Some(*k),
            _ => None,
        }
    }

    /// An answer (calculator, currency): the title is the result, shown big.
    pub fn is_answer(&self) -> bool {
        matches!(self.icon, Icon::Glyph(glyph::CALC | glyph::MONEY, _)) && matches!(self.action, Action::Copy(_))
    }

    /// The title names what it opens (an app, file, window, command, setting) or is an
    /// answer, so the search field may complete it. Rows that restate the search (web,
    /// address, command line, dictionary) or only inform do not.
    pub fn completes(&self) -> bool {
        match (&self.action, &self.icon) {
            (Action::None | Action::Run(_) | Action::StartEverything | Action::Troubleshoot, _) => false,
            (Action::Copy(_), _) => self.is_answer(),
            (Action::Open(_), Icon::Glyph(glyph::GLOBE | glyph::LINK, _)) => false,
            _ => true,
        }
    }

    /// Stable identity for animations and keeping the selection.
    pub fn key(&self) -> String {
        if self.path.is_empty() { format!("{}\u{1}{:?}", self.title, self.action) } else { self.path.clone() }
    }
}

/// Glyph code points in Segoe Fluent Icons / Segoe MDL2 Assets.
pub mod glyph {
    pub const SEARCH: char = '\u{E721}';
    pub const CALC: char = '\u{E8EF}';
    pub const GLOBE: char = '\u{E774}';
    pub const LINK: char = '\u{E71B}';
    pub const SETTINGS: char = '\u{E713}';
    pub const POWER: char = '\u{E7E8}';
    pub const LOCK: char = '\u{E72E}';
    pub const RESTART: char = '\u{E777}';
    pub const SLEEP: char = '\u{E708}';
    pub const SIGN_OUT: char = '\u{E748}';
    pub const DELETE: char = '\u{E74D}';
    pub const BOOK: char = '\u{E82D}';
    pub const TERMINAL: char = '\u{E756}';
    pub const WINDOW: char = '\u{E7C4}';
    pub const WARNING: char = '\u{E7BA}';
    pub const MONEY: char = '\u{E8C7}';
    pub const RELOAD: char = '\u{E72C}';
    pub const CLOSE: char = '\u{E711}';
    pub const DISPLAY: char = '\u{E7F4}';
    pub const BLUETOOTH: char = '\u{E702}';
    pub const WIFI: char = '\u{E701}';
    pub const NETWORK: char = '\u{E968}';
    pub const VOLUME: char = '\u{E767}';
    pub const BATTERY: char = '\u{E83F}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const MOUSE: char = '\u{E962}';
    pub const PERSONALIZE: char = '\u{E771}';
    pub const UPDATE: char = '\u{E895}';
    pub const PRINTER: char = '\u{E749}';
    pub const INFO: char = '\u{E946}';
    pub const CLIPBOARD: char = '\u{E77F}';
    pub const CODE: char = '\u{E943}';
    pub const FONT: char = '\u{E8D2}';
    pub const LANGUAGE: char = '\u{E775}';
    pub const CLOCK: char = '\u{E823}';
    pub const BELL: char = '\u{EA8F}';
    pub const SHIELD: char = '\u{EA18}';
    pub const DRIVE: char = '\u{EDA2}';
    pub const APPS: char = '\u{E71D}';
    pub const TOOLS: char = '\u{E90F}';
    pub const PERSON: char = '\u{E77B}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const MOON: char = '\u{E708}';
    pub const CHECK: char = '\u{E73E}';
    pub const MORE: char = '\u{E712}';
    pub const DASH: char = '\u{E738}';
    pub const CHROME_MINIMIZE: char = '\u{E921}';
    pub const CHROME_MAXIMIZE: char = '\u{E922}';
    pub const CHROME_RESTORE: char = '\u{E923}';
    pub const CHROME_CLOSE: char = '\u{E8BB}';
}
