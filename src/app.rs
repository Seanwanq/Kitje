//! The launcher window: a search field over a sectioned result list, styled after Spotlight.

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, TextEdit, TextFormat,
    ViewportCommand, pos2, text::LayoutJob, vec2,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::config::{self, Config};
use crate::everything::{self, Hit, Kind, Request, Response};
use crate::i18n::{t, tf};
use crate::icons::{self, Icons};
use crate::browsers::Browser;
use crate::ime::Composition;
use crate::item::{Action, Icon, Item, SysCmd, Tint, glyph};
use crate::motion::Spring;
use crate::online::{self, DictEntry};
use crate::plugins::{self, Local};
use crate::scope::Scope;
use crate::style::{self, ease_out, icon_font};
use crate::{calc, completion, currency, tray, win, winlist};

const BAR_H: f32 = 60.0;
const ROW_H: f32 = 46.0;
const HEADER_H: f32 = 28.0;
const LIST_PAD: f32 = 6.0;
const FOOTER_H: f32 = 34.0;
/// The list is never taller than this: six and a half rows, so the cut-off row says there is more.
const MAX_LIST_H: f32 = 6.5 * ROW_H;
/// The scroll bar stays this long after the list last scrolled, then fades out over `SCROLLBAR_FADE_S`.
const SCROLLBAR_HOLD_S: f32 = 0.8;
const SCROLLBAR_FADE_S: f32 = 0.2;
const SEARCH_ID: &str = "kitje-search";
/// How long the window takes to fade in.
const FADE_S: f32 = 0.14;
/// The longest a query's results are held back for its last file stage (see `commit`).
const BATCH_WAIT: Duration = Duration::from_millis(200);
/// One sweep of the loading light along the bar's bottom edge.
const FLOW_S: f32 = 1.1;
/// Padding inside the completion's rounded tint.
const COMPLETION_PAD: f32 = 6.0;
/// Height of the capsule a folder or browser becomes when searching in it, and of its icon.
const CAPSULE_H: f32 = 30.0;
const CAPSULE_ICON: f32 = 18.0;

#[derive(Clone, Copy, PartialEq)]
enum How {
    Open,
    /// Ctrl+Enter: show in Explorer.
    Reveal,
    /// Ctrl+Shift+Enter: run as administrator.
    Admin,
}

enum Row {
    Header(String),
    Item(usize),
}

/// Keys that act on the result list.
#[derive(Clone, Copy, PartialEq)]
enum ListKey {
    Down,
    Up,
    Enter(How),
    CopyPath,
}

/// How much of the composition glass's tint covers the blurred backdrop (of 255), dark and
/// light: little, so the glass looks clear rather than frosted (#58). What keeps text legible
/// over a bright (or, light, a dark) backdrop is the smoke under it (`glass::SMOKE`, #64).
const GLASS_ALPHA_DARK: u8 = 153;
const GLASS_ALPHA_LIGHT: u8 = 153;

/// The launcher's colours; the welcome wizard uses them too.
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) tint: Color32,
    pub(crate) text: Color32,
    pub(crate) dim: Color32,
    pub(crate) header: Color32,
    pub(crate) line: Color32,
    pub(crate) accent: Color32,
    /// Text and glyphs on the accent (`style::on_accent`).
    pub(crate) on_accent: Color32,
    pub(crate) hover: Color32,
    /// Behind the search field's completion.
    pub(crate) completion: Color32,
    pub(crate) footer: Color32,
    pub(crate) key_bg: Color32,
    pub(crate) key_line: Color32,
    pub(crate) danger: Color32,
    pub(crate) ok: Color32,
    pub(crate) warn: Color32,
    /// On composition glass (`glass`): the tint over the blurred backdrop, and the border.
    pub(crate) glass: Color32,
    pub(crate) rim: Color32,
}

impl Palette {
    pub(crate) fn new(dark: bool, blur: bool) -> Self {
        let accent = style::accent(dark);
        let on_accent = style::on_accent(accent);
        let a = if blur { 178 } else { 250 };
        if dark {
            Self {
                tint: Color32::from_rgba_unmultiplied(30, 30, 33, a),
                text: Color32::from_rgb(238, 238, 242),
                // At least 4.3:1 on the smoked glass over white (#64).
                dim: Color32::from_rgb(175, 175, 183),
                header: Color32::from_rgb(165, 165, 173),
                line: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                accent,
                on_accent,
                hover: Color32::from_rgba_unmultiplied(255, 255, 255, 12),
                completion: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                footer: Color32::from_rgba_unmultiplied(255, 255, 255, 8),
                key_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                key_line: Color32::from_rgba_unmultiplied(255, 255, 255, 30),
                danger: Color32::from_rgb(255, 105, 97),
                ok: Color32::from_rgb(48, 209, 88),
                warn: Color32::from_rgb(255, 179, 64),
                glass: Color32::from_rgba_unmultiplied(28, 28, 32, GLASS_ALPHA_DARK),
                rim: Color32::from_rgba_unmultiplied(255, 255, 255, 60),
            }
        } else {
            Self {
                tint: Color32::from_rgba_unmultiplied(248, 248, 250, a),
                text: Color32::from_rgb(22, 22, 26),
                // At least 3.8:1 on the smoked glass over black (#64).
                dim: Color32::from_rgb(84, 84, 92),
                header: Color32::from_rgb(96, 96, 104),
                line: Color32::from_rgba_unmultiplied(0, 0, 0, 20),
                accent,
                on_accent,
                hover: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
                completion: Color32::from_rgba_unmultiplied(0, 0, 0, 16),
                footer: Color32::from_rgba_unmultiplied(0, 0, 0, 6),
                key_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
                key_line: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                danger: Color32::from_rgb(215, 40, 40),
                ok: Color32::from_rgb(30, 158, 70),
                warn: Color32::from_rgb(199, 119, 0),
                glass: Color32::from_rgba_unmultiplied(240, 240, 242, GLASS_ALPHA_LIGHT),
                rim: Color32::from_rgba_unmultiplied(0, 0, 0, 64),
            }
        }
    }
}

/// Selected text in the search field: the accent, see-through.
fn set_text_selection(ctx: &egui::Context, p: &Palette) {
    let fill = style::with_alpha(p.accent, 110);
    ctx.all_styles_mut(|s| s.visuals.selection.bg_fill = fill);
}

/// The online dictionary's answer for the current word.
enum Dict {
    Idle,
    Waiting(u64),
    Done(Result<Vec<DictEntry>, String>),
}

pub struct Kitje {
    cfg: Config,
    query: String,
    sent_query: String,
    /// When kitje last looked into an Everything failure.
    fault_checked: Option<Instant>,
    next_id: u64,

    // Inputs to the result list.
    local: Local,
    files: Option<Response>,
    files_done: bool,
    dict: Dict,

    items: Vec<Item>,
    rows: Vec<Row>,
    selected: usize,
    /// The selection was moved by keyboard or mouse since the last keystroke.
    user_moved: bool,
    /// Collecting a new query's results to show them at once, at the latest at this time.
    /// Until then the list keeps showing the last query's results.
    batch_until: Option<Instant>,
    /// List keys pressed while collecting, run on the new results.
    queued: Vec<ListKey>,
    /// Key of a command waiting for its confirming second Enter.
    confirm: Option<String>,
    /// The search field showed a completion last frame, so → takes it.
    completion_shown: bool,
    /// Searching inside a folder or a browser (issue #54): the capsule left of the text.
    scope: Option<Scope>,
    /// The capsule is selected (Backspace in an empty field): the next Backspace removes it.
    scope_selected: bool,
    /// The scope the last search was for, compared like `sent_query`.
    sent_scope: Option<Scope>,
    /// The search field showed "Tab to search in …" last frame, so Tab enters that scope.
    scope_hint_shown: bool,
    /// The browsers Windows offers for http links, read each time the window shows.
    browsers: Vec<Browser>,

    search_tx: Sender<Request>,
    search_rx: Receiver<Response>,
    online_tx: Sender<online::Request>,
    online_rx: Receiver<online::Response>,
    icons: Icons,
    palette: Palette,
    dark: bool,
    blur: bool,
    /// `style::theme_generation` when the palette was made.
    theme_seen: u64,
    was_focused: bool,
    /// Pinyin being typed: the window height waits for it (see `ime`).
    composition: Composition,
    /// Hold the height still while composing: only needed under eframe (egui#9308, see `ime`).
    hold_height_while_composing: bool,
    started: bool,
    startup_frames: u8,
    sent_at: Instant,

    /// How far the list is scrolled, in points from its top.
    scroll: f32,
    /// When the list last scrolled by wheel or keyboard: shows the scroll bar.
    scrolled_at: Option<Instant>,

    // Animation.
    /// The window's height as last set, and the spring it follows.
    height: f32,
    height_spring: Spring,
    shown_at: Instant,
    /// Shown as the welcome wizard's demonstration of the shortcut: labelled, hides by itself.
    demo: Option<Instant>,
    /// Where the selection highlight is drawn, on screen.
    sel_y: Option<f32>,
    /// The results changed: the highlight jumps to the selected row instead of sliding.
    snap_sel: bool,
    last_frame: Instant,
    /// Since when the launcher has been going away (`win::hide` with animations, #60).
    closing: Option<Instant>,
    /// How the glass should move after this frame (`GlassApp::take_motion`).
    motion: Option<crate::glass::Motion>,
}

impl Kitje {
    /// With eframe's renderer (the fallback, `KITJE_RENDERER=glow`).
    pub fn from_eframe(cc: &eframe::CreationContext<'_>) -> Self {
        let hwnd = cc.window_handle().ok().and_then(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        });
        Self { hold_height_while_composing: true, ..Self::new(&cc.egui_ctx, hwnd) }
    }

    pub fn new(ctx: &egui::Context, hwnd: Option<isize>) -> Self {
        let ctx = ctx.clone();
        if let Some(hwnd) = hwnd {
            win::init(hwnd, ctx.clone());
        }
        style::install_fonts(&ctx);
        style::follow_system(&ctx);
        let theme_seen = style::theme_generation();
        ctx.all_styles_mut(|s| s.interaction.selectable_labels = false);

        let cfg = config::get();
        let dark = style::is_dark(&cfg);
        let blur = win::style_window(dark);
        let palette = Palette::new(dark, blur);
        set_text_selection(&ctx, &palette);
        crate::apps::refresh_if_stale();
        let repaint = ctx.clone();
        let (search_tx, search_rx) = everything::spawn(move || repaint.request_repaint());
        let repaint = ctx.clone();
        let (online_tx, online_rx) = online::spawn(move || repaint.request_repaint());

        Self {
            icons: Icons::new(ctx.clone()),
            palette,
            cfg,
            query: String::new(),
            sent_query: String::new(),
            fault_checked: None,
            next_id: 0,
            local: Local::default(),
            files: None,
            files_done: true,
            dict: Dict::Idle,
            items: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            user_moved: false,
            batch_until: None,
            queued: Vec::new(),
            confirm: None,
            completion_shown: false,
            scope: None,
            scope_selected: false,
            sent_scope: None,
            scope_hint_shown: false,
            browsers: Vec::new(),
            search_tx,
            search_rx,
            online_tx,
            online_rx,
            dark,
            blur,
            theme_seen,
            was_focused: false,
            composition: Composition::default(),
            hold_height_while_composing: false,
            started: false,
            startup_frames: 0,
            sent_at: Instant::now(),
            scroll: 0.0,
            scrolled_at: None,
            height: BAR_H,
            height_spring: Spring::new(BAR_H),
            shown_at: Instant::now(),
            demo: None,
            sel_y: None,
            snap_sel: false,
            last_frame: Instant::now(),
            closing: None,
            motion: None,
        }
    }

    /// Colours and frame for the theme setting and Windows' colours as they are now.
    fn refresh_theme(&mut self, ctx: &egui::Context) {
        self.theme_seen = style::theme_generation();
        let dark = style::is_dark(&self.cfg);
        if dark != self.dark || !self.started {
            self.dark = dark;
            self.blur = win::style_window(dark);
        }
        self.palette = Palette::new(self.dark, self.blur);
        set_text_selection(ctx, &self.palette);
    }

    fn on_show(&mut self, ctx: &egui::Context) {
        self.cfg = config::get();
        self.refresh_theme(ctx);
        // The whole glass appears and goes away where it can (#60); elsewhere the content fades
        // in (`draw`) and the window hides at once.
        let animated = self.cfg.animations && win::motion();
        win::set_animated_hide(animated);
        if win::take_appear() {
            self.motion = Some(if animated { crate::glass::Motion::In } else { crate::glass::Motion::Rest });
        }
        crate::apps::refresh_if_stale();
        self.was_focused = false;
        self.composition.reset();
        self.selected = 0;
        self.confirm = None;
        self.completion_shown = false;
        self.scope_hint_shown = false;
        self.scope_selected = false;
        self.shown_at = Instant::now();
        let (demo, query) = win::take_show_extras();
        self.demo = demo.then(Instant::now);
        if let Some(query) = query {
            self.query = query;
            self.scope = None;
        }
        // The capsule stays while what it stands for is still there; search it afresh.
        self.browsers = crate::browsers::list();
        self.scope = self.scope.take().and_then(|s| s.refresh(&self.browsers));
        if self.scope.is_some() {
            self.sent_scope = None;
        }
        self.sel_y = None;
        self.scroll = 0.0;
        self.scrolled_at = None;
        self.queued.clear();
        // Windows may have opened or closed since: refresh plugin results.
        if !self.query.trim().is_empty() && self.scope.is_none() {
            self.local = plugins::local(&self.query, &self.cfg);
            self.rebuild();
        }
        // Like Spotlight: keep the last search, selected, so typing replaces it.
        self.set_search_cursor(ctx, 0);
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique(SEARCH_ID)));
    }

    /// Select the search text from char `from` to its end (from its end: a plain cursor there).
    fn set_search_cursor(&self, ctx: &egui::Context, from: usize) {
        let id = egui::Id::unique(SEARCH_ID);
        if let Some(mut state) = TextEdit::load_state(ctx, id) {
            let len = self.query.chars().count();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(from.min(len)),
                egui::text::CCursor::new(len),
            )));
            TextEdit::store_state(ctx, id, state);
        }
    }

    /// → on a shown completion: the selected item's name becomes the search.
    fn accept_completion(&mut self, ctx: &egui::Context) {
        let Some(item) = self.items.get(self.selected) else { return };
        self.query = item.title.clone();
        self.completion_shown = false;
        self.set_search_cursor(ctx, usize::MAX);
    }

    /// Tab on "Tab to search in …": the selected item becomes the capsule, the field empties.
    fn enter_scope(&mut self, ctx: &egui::Context) {
        let Some(scope) = self.items.get(self.selected).and_then(|i| Scope::of(i, &self.browsers)) else { return };
        self.scope = Some(scope);
        self.scope_selected = false;
        self.scope_hint_shown = false;
        self.query.clear();
        self.set_search_cursor(ctx, 0);
    }

    /// Esc in an empty field inside a scope: back to its name, as before Tab.
    fn leave_scope(&mut self, ctx: &egui::Context) {
        if let Some(scope) = self.scope.take() {
            self.query = scope.name().to_string();
            self.scope_selected = false;
            self.set_search_cursor(ctx, usize::MAX);
        }
    }

    fn on_query_changed(&mut self) {
        if self.query == self.sent_query && self.scope == self.sent_scope {
            return;
        }
        self.sent_query = self.query.clone();
        self.sent_scope = self.scope.clone();
        self.user_moved = false;
        self.confirm = None;
        self.next_id += 1;
        let q = self.query.trim().to_string();
        let within = self.scope.as_ref().and_then(|s| s.folder()).map(str::to_string);
        // Inside a scope, plugins (calculator, commands, web …) stay out.
        self.local = if self.scope.is_some() { Local { exclusive: true, ..Default::default() } } else { plugins::local(&q, &self.cfg) };
        self.files = None;
        self.dict = Dict::Idle;

        // An empty field inside a folder still lists the folder.
        if q.is_empty() && within.is_none() {
            self.files_done = true;
            self.commit();
            return;
        }
        if !self.local.exclusive || within.is_some() {
            self.files_done = false;
            self.sent_at = Instant::now();
            crate::trace(&format!("send #{} {:?} in {:?}", self.next_id, q, within));
            let _ = self.search_tx.send(Request::Search {
                id: self.next_id,
                query: q.clone(),
                excludes: self.cfg.exclude.clone(),
                within,
            });
        } else {
            self.files_done = true;
        }
        if let Some(word) = self.local.dict_word.clone() {
            self.dict = Dict::Waiting(self.next_id);
            self.sent_at = Instant::now();
            let _ = self.online_tx.send(online::Request::Dict { id: self.next_id, word });
        }
        if self.cfg.currency && currency::parse(&q, currency::Context::current()).is_some() && online::rates_need_refresh() {
            let _ = self.online_tx.send(online::Request::Rates);
        }
        // Results come in stages; show them together, once the files are in or the wait is
        // over, so the list and the window change once per query. Until then the last results
        // stay. Each keystroke starts the wait again.
        if self.files_done {
            self.commit();
        } else {
            self.batch_until = Some(Instant::now() + BATCH_WAIT);
        }
    }

    /// Show what has arrived for the current query, then run the keys pressed while waiting.
    fn commit(&mut self) {
        self.batch_until = None;
        self.rebuild();
        for key in std::mem::take(&mut self.queued) {
            self.apply(key);
        }
    }

    /// A search could not use Everything: find out why and notify (once per kind per run).
    fn everything_failed(&mut self, unreachable: bool) {
        if self.fault_checked.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
            return;
        }
        self.fault_checked = Some(Instant::now());
        if unreachable {
            crate::faults::check_in_background();
        } else {
            crate::faults::report(crate::faults::Fault::QueryFailed);
        }
    }

    fn receive(&mut self) {
        let mut changed = false;
        let responses: Vec<_> = self.search_rx.try_iter().collect();
        for r in responses {
            if r.id == self.next_id {
                crate::trace(&format!(
                    "recv #{} {} hits after {} ms",
                    r.id,
                    r.hits.len(),
                    self.sent_at.elapsed().as_millis()
                ));
                if r.error.is_some() {
                    self.everything_failed(r.unreachable);
                }
                self.files_done = r.done;
                self.files = Some(r);
                changed = true;
            }
        }
        for r in self.online_rx.try_iter() {
            match r {
                online::Response::Dict { id, entries } => {
                    if matches!(self.dict, Dict::Waiting(w) if w == id) {
                        self.dict = Dict::Done(entries);
                        changed = true;
                    }
                }
                online::Response::RatesReady => changed = true,
            }
        }
        if changed {
            // While waiting for a batch, only the last file stage (or the deadline) shows it.
            match self.batch_until {
                Some(_) if !self.files_done => {}
                Some(_) => self.commit(),
                None => self.rebuild(),
            }
        }
    }

    /// Combine calculator, plugins, files and dictionary into the sectioned list.
    fn rebuild(&mut self) {
        if let Some(scope) = self.scope.clone() {
            self.rebuild_in(&scope);
            return;
        }
        let q = self.query.trim().to_string();
        let mut items: Vec<Item> = Vec::new();
        let mut rows: Vec<Row> = Vec::new();
        if q.is_empty() {
            self.items.clear();
            self.rows.clear();
            self.selected = 0;
            self.scroll = 0.0;
            return;
        }

        let local = &self.local;
        let mut hits: Vec<Hit> = self.files.as_ref().map(|r| r.hits.clone()).unwrap_or_default();
        let mut local_sections: Vec<(String, Vec<Item>)> = local.sections.clone();

        // Top hit: an answer, a forced plugin result, or the best of files and commands.
        let mut top: Option<Item> = None;
        if !local.exclusive {
            if let Some(a) = calc::evaluate(&q, calc::NumberFormat::current()) {
                top = Some(Item::new(
                    a.value,
                    tf("launcher.copy_hint", &[("detail", &a.detail)]),
                    Icon::Glyph(glyph::CALC, Tint::Orange),
                    Action::Copy(a.copy),
                ));
            } else if self.cfg.currency {
                let ctx = currency::Context::current();
                if let Some(cq) = currency::parse(&q, ctx) {
                    top = Some(match online::convert(&cq, ctx.format) {
                        Some(a) => Item::new(
                            a.value,
                            tf("launcher.copy_hint", &[("detail", &a.detail)]),
                            Icon::Glyph(glyph::MONEY, Tint::Green),
                            Action::Copy(a.copy),
                        ),
                        None => Item::new(
                            format!("{} {} → {}", cq.amount, cq.from, cq.to),
                            t("currency.fetching"),
                            Icon::Glyph(glyph::MONEY, Tint::Green),
                            Action::None,
                        ),
                    });
                }
            }
        }
        if top.is_none() {
            top = local.top.clone();
        }
        if top.is_none() {
            let best_file = hits.first().map(|h| h.score).unwrap_or(i64::MIN);
            let best_cmd = local_sections
                .iter()
                .enumerate()
                .flat_map(|(s, (_, items))| items.iter().enumerate().map(move |(i, it)| (s, i, it.score)))
                .max_by_key(|(_, _, score)| *score);
            match best_cmd {
                Some((s, i, score)) if score > best_file && score >= 2200 => {
                    top = Some(local_sections[s].1.remove(i));
                }
                _ if !hits.is_empty() => top = Some(Item::from_hit(&hits.remove(0))),
                _ => {}
            }
        }
        if let Some(top) = top {
            push_section(t("launcher.section.top"), vec![top], &mut items, &mut rows);
        }

        // `max_results` counts result rows. Commands and windows get a couple of rows first,
        // so files can't push them out; files and apps fill the rest.
        let budget = self.cfg.max_results.saturating_sub(items.len());
        let mut reserved = 0;
        for (_, section) in local_sections.iter_mut() {
            if !local.exclusive {
                section.truncate(2);
            }
            reserved += section.len();
        }
        let mut room = budget.saturating_sub(reserved.min(budget));
        let take = |kind: Kind, cap: usize, room: &mut usize, hits: &[Hit]| -> Vec<Item> {
            let v: Vec<Item> = hits.iter().filter(|h| h.kind == kind).take(cap.min(*room)).map(Item::from_hit).collect();
            *room -= v.len();
            v
        };
        let apps = take(Kind::App, self.cfg.max_apps, &mut room, &hits);
        let folders = take(Kind::Folder, 3, &mut room, &hits);
        let files = take(Kind::File, usize::MAX, &mut room, &hits);
        push_section(t("launcher.section.apps"), apps, &mut items, &mut rows);
        for (title, section) in local_sections {
            push_section(title, section, &mut items, &mut rows);
        }
        push_section(t("launcher.section.folders"), folders, &mut items, &mut rows);
        push_section(t("launcher.section.files"), files, &mut items, &mut rows);

        if let Some(err) = self.files.as_ref().and_then(|r| r.error.clone()) {
            let mut it = Item::new(err, t("launcher.everything_subtitle"), Icon::Glyph(glyph::WARNING, Tint::Orange), Action::StartEverything);
            it.score = 0;
            push_section(t("launcher.section.files"), vec![it], &mut items, &mut rows);
        } else if !self.cfg.use_everything && self.cfg.files_hint && !local.exclusive {
            // Fallback mode: where files would be, say how to get them.
            let mut it = Item::new(t("launcher.files_need_everything"), t("launcher.everything_subtitle"), Icon::Glyph(glyph::FOLDER, Tint::Gray), Action::Troubleshoot);
            it.score = 0;
            push_section(t("launcher.section.files"), vec![it], &mut items, &mut rows);
        }

        // Dictionary.
        let ascii_word = local.dict_word.as_deref().is_some_and(|w| w.is_ascii());
        match &self.dict {
            Dict::Done(Ok(entries)) if !entries.is_empty() => {
                let section = entries
                    .iter()
                    .map(|e| {
                        let copy = if ascii_word { e.meaning.clone() } else { e.word.clone() };
                        Item::new(e.word.clone(), e.meaning.clone(), Icon::Glyph(glyph::BOOK, Tint::Green), Action::Copy(copy))
                    })
                    .collect();
                push_section(t("launcher.section.dictionary"), section, &mut items, &mut rows);
            }
            Dict::Done(Ok(_)) => push_section(
                t("launcher.section.dictionary"),
                vec![Item::new(t("dictionary.no_results"), t("dictionary.try_other"), Icon::Glyph(glyph::BOOK, Tint::Gray), Action::None)],
                &mut items,
                &mut rows,
            ),
            Dict::Done(Err(e)) => push_section(
                t("launcher.section.dictionary"),
                vec![Item::new(tf("dictionary.failed", &[("error", e)]), t("dictionary.check_network"), Icon::Glyph(glyph::WARNING, Tint::Orange), Action::None)],
                &mut items,
                &mut rows,
            ),
            _ => {}
        }
        if let Some(web) = local.web.clone() {
            push_section(t("launcher.section.web"), vec![web], &mut items, &mut rows);
        }
        self.show_results(items, rows);
    }

    /// The list inside a scope (issue #54): a folder's files, or the browser's row.
    fn rebuild_in(&mut self, scope: &Scope) {
        let q = self.query.trim().to_string();
        let mut items: Vec<Item> = Vec::new();
        let mut rows: Vec<Row> = Vec::new();
        if scope.folder().is_some() {
            let hits: Vec<Hit> = self.files.as_ref().map(|r| r.hits.clone()).unwrap_or_default();
            let max = self.cfg.max_results;
            if q.is_empty() {
                let recent = hits.iter().take(max).map(Item::from_hit).collect();
                push_section(t("launcher.section.recent"), recent, &mut items, &mut rows);
            } else {
                let folders: Vec<Item> = hits.iter().filter(|h| h.kind == Kind::Folder).take(3).map(Item::from_hit).collect();
                let room = max.saturating_sub(folders.len());
                let files = hits.iter().filter(|h| h.kind != Kind::Folder).take(room).map(Item::from_hit).collect();
                push_section(t("launcher.section.folders"), folders, &mut items, &mut rows);
                push_section(t("launcher.section.files"), files, &mut items, &mut rows);
            }
            if let Some(err) = self.files.as_ref().and_then(|r| r.error.clone()) {
                let it = Item::new(err, t("launcher.everything_subtitle"), Icon::Glyph(glyph::WARNING, Tint::Orange), Action::StartEverything);
                push_section(t("launcher.section.files"), vec![it], &mut items, &mut rows);
            }
        } else {
            push_section(t("launcher.section.web"), scope.items(&q, &self.cfg), &mut items, &mut rows);
        }
        self.show_results(items, rows);
    }

    /// Put the new list up.
    fn show_results(&mut self, items: Vec<Item>, rows: Vec<Row>) {
        // Results arrive in stages; if the user already moved the selection, keep it on the same item.
        let keep = self.user_moved.then(|| self.items.get(self.selected).map(Item::key)).flatten();
        self.selected = keep.and_then(|k| items.iter().position(|i| i.key() == k)).unwrap_or(0);
        self.items = items;
        self.rows = rows;

        // New content: no row animates; the highlight jumps, and the selected row stays in view.
        self.snap_sel = true;
        self.scroll = self.scroll.min(self.max_scroll());
        self.reveal_selection();
    }

    /// Scroll as little as needed to show the selected row, with its section's header when it
    /// is the first in its section. True if the list moved.
    fn reveal_selection(&mut self) -> bool {
        let Some(span) = selection_span(&self.rows, self.selected) else { return false };
        let scroll = reveal(self.scroll, span, self.list_height().min(MAX_LIST_H));
        let moved = scroll != self.scroll;
        self.scroll = scroll;
        moved
    }

    fn max_scroll(&self) -> f32 {
        (self.list_height() - MAX_LIST_H).max(0.0)
    }

    fn activate(&mut self, index: usize, how: How) {
        let Some(item) = self.items.get(index).cloned() else { return };
        match item.action {
            Action::None => {}
            Action::Copy(text) => {
                if let Some(ctx) = win_ctx() {
                    ctx.copy_text(text);
                }
                win::hide();
            }
            Action::StartEverything => {
                if !win::start_everything() {
                    win::open_troubleshooter();
                }
                win::hide();
            }
            Action::Troubleshoot => {
                win::open_troubleshooter();
                win::hide();
            }
            Action::Open(path) => {
                win::hide();
                match how {
                    How::Reveal if item.remember && !path.starts_with("shell:") => win::reveal(&path),
                    How::Admin => {
                        win::open_as_admin(&path);
                    }
                    _ => {
                        win::open(&path);
                    }
                }
                if item.remember {
                    let _ = self.search_tx.send(Request::Opened(path));
                }
            }
            Action::Launch { exe, args } => {
                win::hide();
                win::launch(&exe, &args);
            }
            Action::OpenWith { progid, url } => {
                win::hide();
                crate::browsers::open(&progid, &url);
            }
            Action::Run(cmd) => {
                win::hide();
                win::run_command(&cmd, &self.cfg.shell, how == How::Admin);
            }
            Action::Switch(hwnd) => {
                winlist::switch_to(hwnd);
                win::hide();
            }
            Action::System(cmd) => {
                let key = item.key();
                if cmd.needs_confirm() && self.confirm.as_deref() != Some(key.as_str()) {
                    self.confirm = Some(key);
                    return;
                }
                self.confirm = None;
                win::hide();
                match cmd {
                    SysCmd::KitjeQuit => win::quit(),
                    SysCmd::KitjeReload => {
                        tray::reload();
                        self.cfg = config::get();
                    }
                    other => win::system(other),
                }
            }
        }
    }

    /// Select the item at `index`, as a click on its row does. Selecting another item drops a
    /// pending confirmation; clicking the one waiting for it keeps it.
    fn select(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        if index != self.selected {
            self.confirm = None;
        }
        self.selected = index;
        self.user_moved = true;
    }

    fn copy_path(&mut self) {
        if let (Some(item), Some(ctx)) = (self.items.get(self.selected), win_ctx())
            && !item.path.is_empty()
        {
            ctx.copy_text(item.path.clone());
        }
    }

    /// A key that acts on the list. Pressed while the results of a new query are still being
    /// collected, it waits for them, so it never acts on the last query's rows.
    fn key(&mut self, key: ListKey) {
        if self.batch_until.is_some() {
            self.queued.push(key);
        } else {
            self.apply(key);
        }
    }

    fn apply(&mut self, key: ListKey) {
        let n = self.items.len();
        match key {
            ListKey::Down | ListKey::Up if n > 0 => {
                self.selected = if key == ListKey::Down { (self.selected + 1) % n } else { (self.selected + n - 1) % n };
                self.user_moved = true;
                self.confirm = None;
                // The list jumps; the highlight stays where it is on screen, or slides when it wraps.
                if self.reveal_selection() {
                    self.scrolled_at = Some(Instant::now());
                }
            }
            ListKey::Down | ListKey::Up => {}
            ListKey::Enter(how) => self.activate(self.selected, how),
            ListKey::CopyPath => self.copy_path(),
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        self.capsule_keys(ctx);
        // Tab takes the completion, like Spotlight; on a whole name it enters that folder or
        // browser; otherwise it does nothing (Tab and Shift+Tab are always eaten, so focus
        // never leaves the search field). → takes the completion too, and with nothing to
        // complete moves the text cursor as usual.
        let tab = ctx.input_mut(|i| {
            let _ = i.consume_key(Modifiers::SHIFT, Key::Tab);
            i.consume_key(Modifiers::NONE, Key::Tab)
        });
        if self.completion_shown && (tab || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight))) {
            self.accept_completion(ctx);
        } else if tab && self.scope_hint_shown && !self.scope_selected {
            self.enter_scope(ctx);
        }
        let (down, up, enter_admin, enter_ctrl, enter, esc, copy) = ctx.input_mut(|i| {
            let down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
            let up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
            let enter_admin = i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Enter);
            let enter_ctrl = i.consume_key(Modifiers::CTRL, Key::Enter);
            let enter = i.consume_key(Modifiers::NONE, Key::Enter);
            let esc = i.consume_key(Modifiers::NONE, Key::Escape);
            let copy = i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::C);
            (down, up, enter_admin, enter_ctrl, enter, esc, copy)
        });
        if down {
            self.key(ListKey::Down);
        } else if up {
            self.key(ListKey::Up);
        }
        if enter_admin {
            self.key(ListKey::Enter(How::Admin));
        } else if enter_ctrl {
            self.key(ListKey::Enter(How::Reveal));
        } else if enter {
            self.key(ListKey::Enter(How::Open));
        }
        if copy {
            self.key(ListKey::CopyPath);
        }
        if esc {
            if self.confirm.is_some() {
                self.confirm = None;
            } else if self.query.is_empty() && self.scope.is_some() {
                self.leave_scope(ctx);
            } else if self.query.is_empty() {
                win::hide();
            } else {
                self.query.clear();
            }
        }
    }

    /// Keys on the capsule (issue #54). In an empty field, Backspace selects it and a second
    /// Backspace (or Delete) removes it. Selected, it goes when you type, as selected text
    /// would; Esc or → only unselect it.
    fn capsule_keys(&mut self, ctx: &egui::Context) {
        if self.scope.is_some() && self.query.is_empty() {
            let (back, del) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Backspace), i.consume_key(Modifiers::NONE, Key::Delete)));
            if self.scope_selected && (back || del) {
                self.scope = None;
                self.scope_selected = false;
                return;
            }
            if back {
                self.scope_selected = true;
                return;
            }
        }
        if !self.scope_selected {
            return;
        }
        let typing = ctx.input(|i| {
            i.events.iter().any(|e| match e {
                egui::Event::Text(text) | egui::Event::Paste(text) | egui::Event::Ime(egui::ImeEvent::Commit(text)) => !text.is_empty(),
                egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => !text.is_empty(),
                _ => false,
            })
        });
        if typing {
            // The text itself reaches the field as usual, now outside any scope.
            self.scope = None;
            self.scope_selected = false;
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
            self.scope_selected = false;
        }
    }

    /// Height of all rows, as if nothing were scrolled or cut off.
    fn list_height(&self) -> f32 {
        self.rows.iter().map(row_height).sum()
    }

    fn desired_height(&self) -> f32 {
        if self.rows.is_empty() {
            return BAR_H;
        }
        BAR_H + 1.0 + LIST_PAD * 2.0 + self.list_height().min(MAX_LIST_H) + FOOTER_H
    }

    fn searching(&self) -> bool {
        let waiting = !self.files_done || matches!(self.dict, Dict::Waiting(_));
        waiting && self.sent_at.elapsed() > Duration::from_millis(120)
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let anim = self.cfg.animations;
        let p = &self.palette;
        let full = ui.max_rect();
        let mut animating = false;

        // The backdrop tint is drawn at full strength at once (the acrylic underneath can't
        // fade); the content fades in over it. On composition glass the tint is in the
        // composition tree.
        crate::glass::paint_backdrop(ui.painter(), full, p.tint);
        // Inner corners follow the window's: the rows sit 8 points in.
        let row_radius = if win::glass() { (crate::glass::RADIUS - 8.0) as u8 } else { 9 };
        let fade = anim && !win::motion();
        let shown = if fade { ease_out(self.shown_at.elapsed().as_secs_f32() / FADE_S) } else { 1.0 };
        if shown < 1.0 {
            animating = true;
        }
        ui.multiply_opacity(shown);
        let painter = ui.painter().clone();

        // Search bar: magnifier, big text field, mode chip / spinner on the right.
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR_H));
        painter.text(
            pos2(bar.left() + 25.0, bar.center().y),
            Align2::CENTER_CENTER,
            glyph::SEARCH,
            icon_font(19.0),
            p.dim,
        );
        let mut right_edge = bar.right() - 18.0;
        // Rightmost: the program that opens the selected item (issue #52). Its own icon while
        // that loads, or when Windows names none.
        if let Some(item) = self.items.get(self.selected) {
            let center = pos2(right_edge - icons::ICON_PT / 2.0, bar.center().y);
            let px = icons::pixel_size(ctx.pixels_per_point());
            let tex = match opener(item) {
                Opener::Row => None,
                Opener::Assoc(assoc) => self.icons.opener(&assoc, px),
                Opener::Explorer => {
                    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
                    self.icons.get(&format!(r"{windir}\explorer.exe"), Kind::File, px)
                }
            };
            match tex {
                Some(tex) => draw_texture(&painter, tex, center),
                None => draw_icon(&painter, &mut self.icons, &item.icon, center, false, p),
            }
            right_edge = center.x - icons::ICON_PT / 2.0 - 12.0;
        }
        if self.demo.is_some() {
            // "This is what the shortcut opens", in the welcome wizard's demonstration.
            let galley = painter.layout_no_wrap(t("welcome.hotkey.launcher_tag"), FontId::proportional(12.0), p.on_accent);
            let w = galley.size().x + 20.0;
            let tag = Rect::from_center_size(pos2(right_edge - w / 2.0, bar.center().y), vec2(w, 24.0));
            painter.rect_filled(tag, CornerRadius::same(8), p.accent);
            painter.galley(tag.center() - galley.size() / 2.0, galley, p.on_accent);
            right_edge = tag.left() - 10.0;
        }
        if let Some(mode) = &self.local.mode {
            let font = FontId::proportional(12.5);
            let galley = painter.layout_no_wrap(mode.clone(), font, p.accent);
            let w = galley.size().x + 20.0;
            let chip = Rect::from_center_size(pos2(right_edge - w / 2.0, bar.center().y), vec2(w, 24.0));
            painter.rect_filled(chip, CornerRadius::same(12), p.accent.gamma_multiply(0.16));
            painter.galley(chip.center() - galley.size() / 2.0, galley, p.accent);
            right_edge = chip.left() - 10.0;
        }
        // Still loading: a light flows along the bar's bottom edge (drawn below, over the line).
        let flow = self.searching().then(|| (ctx.input(|i| i.time) as f32 / FLOW_S).fract());
        if flow.is_some() {
            animating = true;
        }
        // Inside a folder or browser (issue #54): the capsule, between the magnifier and the text.
        let mut text_left = bar.left() + 48.0;
        if let Some(scope) = &self.scope {
            let max_name_w = (full.width() * 0.4 - CAPSULE_ICON - 26.0).max(40.0);
            let fg = if self.scope_selected { p.on_accent } else { p.accent };
            let name = one_line(&painter, scope.name(), FontId::proportional(15.0), fg, max_name_w);
            let w = 8.0 + CAPSULE_ICON + 6.0 + name.size().x + 12.0;
            let capsule = Rect::from_min_size(pos2(text_left, bar.center().y - CAPSULE_H / 2.0), vec2(w, CAPSULE_H));
            let bg = if self.scope_selected { p.accent } else { p.accent.gamma_multiply(0.16) };
            painter.rect_filled(capsule, CornerRadius::same((CAPSULE_H / 2.0) as u8), bg);
            let icon_center = pos2(capsule.left() + 8.0 + CAPSULE_ICON / 2.0, capsule.center().y);
            if let Icon::Path(path, kind) = scope.icon() {
                let ppp = ctx.pixels_per_point();
                let px = icons::pixel_size_pt(CAPSULE_ICON, ppp);
                if let Some(tex) = self.icons.get(&path, kind, px) {
                    let r = icons::pixel_rect(icon_center, px, ppp);
                    painter.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
            }
            painter.galley(pos2(icon_center.x + CAPSULE_ICON / 2.0 + 6.0, capsule.center().y - name.size().y / 2.0), name, fg);
            // A click selects it, as Backspace would.
            if ui.interact(capsule, egui::Id::unique("kitje-capsule"), Sense::click()).clicked() {
                self.scope_selected = true;
            }
            text_left = capsule.right() + 8.0;
        }
        let field = Rect::from_min_max(pos2(text_left, bar.top()), pos2(right_edge, bar.bottom()));
        let placeholder = match &self.scope {
            Some(scope) => tf("scope.placeholder", &[("name", scope.name())]),
            None => t("launcher.hint"),
        };
        let edit = TextEdit::singleline(&mut self.query)
            .id(egui::Id::unique(SEARCH_ID))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            // Tab is ours (it takes the completion): egui must not move focus with it. A
            // single line never inserts a tab character.
            .lock_focus(true)
            .font(FontId::proportional(22.0))
            .text_color(p.text)
            .hint_text(egui::RichText::new(placeholder).color(p.dim).font(FontId::proportional(22.0)))
            .align(Align2::LEFT_CENTER)
            .desired_width(field.width())
            .min_size(field.size());
        let out = ui.scope_builder(egui::UiBuilder::new().max_rect(field), |ui| edit.show(ui)).inner;
        let resp = &out.response;
        if !resp.has_focus() && !ctx.memory(|m| m.focused().is_some()) {
            resp.request_focus();
        }
        if resp.clicked() {
            self.scope_selected = false;
        }

        // The completion: grey text after the typed text, for the selected item. Only with a
        // plain cursor at the end, and only for results of exactly this query (not while
        // collecting the next query's results, nor in the frame a key changed the text).
        // When the text already is a folder's or browser's whole name, the same place offers
        // Tab to search in it (issue #54), fainter.
        let end = egui::text::CharIndex(self.query.chars().count());
        let at_end = out.cursor_range.is_some_and(|r| r.primary.index == end && r.secondary.index == end);
        let current = self.query == self.sent_query && self.scope == self.sent_scope && self.batch_until.is_none();
        let item = (resp.has_focus() && at_end && current && !self.composition.is_composing() && !self.scope_selected)
            .then(|| self.items.get(self.selected))
            .flatten();
        // Inside a browser the one row only restates the text: nothing to complete.
        let in_browser = self.scope.as_ref().is_some_and(|s| s.folder().is_none());
        let ghost = item.filter(|item| item.completes() && !in_browser).and_then(|item| completion::ghost(&self.query, &item.title, item.is_answer()));
        let hint = match (item, &ghost) {
            (Some(item), None) if self.query.trim().to_lowercase() == item.title.to_lowercase() => {
                Scope::of(item, &self.browsers).map(|s| format!(" {}", tf("scope.hint", &[("name", s.name())])))
            }
            _ => None,
        };
        self.completion_shown = ghost.as_deref().is_some_and(|g| draw_trailing(&painter, g, &out, field, p.dim, p.completion));
        self.scope_hint_shown = hint.as_deref().is_some_and(|h| draw_trailing(&painter, h, &out, field, p.dim.gamma_multiply(0.7), p.completion.gamma_multiply(0.55)));

        if self.rows.is_empty() {
            // The bar is the whole window: keep the light off its rounded corners.
            if let Some(phase) = flow {
                let inset = crate::glass::RADIUS;
                draw_flow(&painter, bar.bottom() - 1.0, full.left() + inset, full.right() - inset, phase, p.accent);
            }
            if animating {
                ctx.request_repaint();
            }
            return;
        }
        painter.line_segment(
            [pos2(full.left(), bar.bottom() + 0.5), pos2(full.right(), bar.bottom() + 0.5)],
            Stroke::new(1.0, p.line),
        );
        if let Some(phase) = flow {
            draw_flow(&painter, bar.bottom() + 0.5, full.left(), full.right(), phase, p.accent);
        }

        // The list is clipped above the footer while the window grows or shrinks.
        let footer = Rect::from_min_max(pos2(full.left(), (full.bottom() - FOOTER_H).max(bar.bottom() + 1.0)), full.max);
        let list_clip = Rect::from_min_max(pos2(full.left(), bar.bottom() + 1.0), pos2(full.right(), footer.top()));
        let list_painter = painter.with_clip_rect(list_clip);

        let pointer = ctx.input(|i| i.pointer.hover_pos());

        // The wheel scrolls the list, never the selection; the highlight moves with its row.
        // Raw wheel events, not egui's smoothed delta: the list follows the wheel directly.
        let line = ctx.options(|o| o.input_options.line_scroll_speed);
        let wheel: f32 = ctx.input(|i| {
            i.events
                .iter()
                .map(|e| match e {
                    egui::Event::MouseWheel { unit, delta, .. } => match unit {
                        egui::MouseWheelUnit::Point => delta.y,
                        egui::MouseWheelUnit::Line => delta.y * line,
                        egui::MouseWheelUnit::Page => delta.y * MAX_LIST_H,
                    },
                    _ => 0.0,
                })
                .sum()
        });
        if wheel != 0.0 && pointer.is_some_and(|p| list_clip.contains(p)) {
            let scroll = (self.scroll - wheel).clamp(0.0, self.max_scroll());
            if scroll != self.scroll {
                if let Some(y) = self.sel_y.as_mut() {
                    *y -= scroll - self.scroll;
                }
                self.scroll = scroll;
                self.scrolled_at = Some(Instant::now());
            }
        }

        // Where the selected row is, for the sliding highlight.
        let left = full.left() + 8.0;
        let right = full.right() - 8.0;
        let top = bar.bottom() + 1.0 + LIST_PAD - self.scroll;
        let mut y = top;
        let mut target_sel = None;
        for row in &self.rows {
            match *row {
                Row::Header(_) => y += HEADER_H,
                Row::Item(i) => {
                    if i == self.selected {
                        target_sel = Some(y);
                    }
                    y += ROW_H;
                }
            }
        }
        if let Some(ty) = target_sel {
            let dt = self.last_frame.elapsed().as_secs_f32().min(0.05);
            let cur = match self.sel_y {
                Some(cur) if anim && !self.snap_sel && (cur - ty).abs() > 0.5 => {
                    animating = true;
                    cur + (ty - cur) * (1.0 - (-dt * 28.0).exp())
                }
                _ => ty,
            };
            self.sel_y = Some(cur);
            let rect = Rect::from_min_max(pos2(left, cur), pos2(right, cur + ROW_H));
            list_painter.rect_filled(rect, CornerRadius::same(row_radius), p.accent);
        }
        self.snap_sel = false;

        let mut y = top;
        let mut clicked = None;
        let mut opened = None;
        let confirm = self.confirm.clone();
        for row in &self.rows {
            match *row {
                Row::Header(ref title) => {
                    list_painter.text(
                        pos2(left + 12.0, y + HEADER_H / 2.0 + 3.0),
                        Align2::LEFT_CENTER,
                        title.as_str(),
                        FontId::proportional(12.0),
                        p.header,
                    );
                    y += HEADER_H;
                }
                Row::Item(i) => {
                    let item = &self.items[i];
                    let rect = Rect::from_min_max(pos2(left, y), pos2(right, y + ROW_H));
                    y += ROW_H;
                    if !list_clip.intersects(rect) {
                        continue;
                    }
                    let resp = ui.interact(rect.intersect(list_clip), egui::Id::unique(("row", i)), Sense::click());
                    // Hovering only shades the row; a click selects it, a double click opens it.
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                    if resp.double_clicked() {
                        opened = Some((i, ctx.input(|inp| inp.modifiers.ctrl)));
                    }

                    let rp = &list_painter;
                    let selected = i == self.selected;
                    if !selected && resp.hovered() {
                        rp.rect_filled(rect, CornerRadius::same(row_radius), p.hover);
                    }
                    let (title_c, sub_c) = if selected {
                        (p.on_accent, style::with_alpha(p.on_accent, 205))
                    } else {
                        (p.text, p.dim)
                    };

                    draw_icon(rp, &mut self.icons, &item.icon, pos2(rect.left() + 27.0, rect.center().y), selected, p);

                    // Title and subtitle, cut with an ellipsis when too long.
                    let text_left = rect.left() + 52.0;
                    let confirming = confirm.as_deref() == Some(item.key().as_str());
                    let hint = if selected { enter_hint(item, confirming) } else { String::new() };
                    let hint_w = if hint.is_empty() { 0.0 } else { keycap_width(rp, &hint) + 12.0 };
                    let max_w = rect.right() - 12.0 - hint_w - text_left;
                    let subtitle = if confirming {
                        tf("launcher.confirm", &[("title", &item.title)])
                    } else {
                        item.subtitle.clone()
                    };
                    let sub_color = if confirming && !selected { p.danger } else { sub_c };
                    // Answers (calculator, currency) are shown big, like Spotlight does.
                    let answer = item.is_answer();
                    let title_size = if answer { 18.0 } else { 14.5 };
                    let title = one_line(rp, &item.title, FontId::proportional(title_size), title_c, max_w);
                    if subtitle.is_empty() {
                        rp.galley(pos2(text_left, rect.center().y - title.size().y / 2.0), title, title_c);
                    } else {
                        let sub = one_line(rp, &subtitle, FontId::proportional(11.5), sub_color, max_w);
                        let (title_y, sub_y) = if answer { (1.5, 27.5) } else { (5.0, 25.5) };
                        rp.galley(pos2(text_left, rect.top() + title_y), title, title_c);
                        rp.galley(pos2(text_left, rect.top() + sub_y), sub, sub_color);
                    }
                    if !hint.is_empty() {
                        keycap(rp, pos2(rect.right() - 12.0, rect.center().y), &hint, true, p);
                    }
                }
            }
        }

        // Scroll bar: a thin pill right of the rows, only while the list scrolls.
        let max_scroll = self.max_scroll();
        if let Some(at) = self.scrolled_at.filter(|_| max_scroll > 0.0) {
            let age = at.elapsed().as_secs_f32();
            let alpha = if age < SCROLLBAR_HOLD_S {
                ctx.request_repaint_after(Duration::from_secs_f32(SCROLLBAR_HOLD_S - age));
                1.0
            } else if anim {
                1.0 - (age - SCROLLBAR_HOLD_S) / SCROLLBAR_FADE_S
            } else {
                0.0
            };
            if alpha > 0.0 {
                if age >= SCROLLBAR_HOLD_S {
                    animating = true;
                }
                let track = Rect::from_min_max(
                    pos2(full.right() - 7.0, list_clip.top() + LIST_PAD),
                    pos2(full.right() - 3.0, list_clip.bottom() - LIST_PAD),
                );
                let thumb_h = (track.height() * MAX_LIST_H / self.list_height()).clamp(24.0_f32.min(track.height()), track.height());
                let thumb_top = track.top() + (track.height() - thumb_h) * self.scroll / max_scroll;
                let thumb = Rect::from_min_size(pos2(track.left(), thumb_top), vec2(track.width(), thumb_h));
                list_painter.rect_filled(thumb, CornerRadius::same(2), p.dim.gamma_multiply(0.55 * alpha));
            } else {
                self.scrolled_at = None;
            }
        }

        // Footer: what Enter and its modifiers do for the selected row.
        painter.rect_filled(footer, CornerRadius::ZERO, p.footer);
        painter.line_segment([footer.left_top(), footer.right_top()], Stroke::new(1.0, p.line));
        painter.text(
            pos2(footer.left() + 16.0, footer.center().y),
            Align2::LEFT_CENTER,
            glyph::SEARCH,
            icon_font(12.0),
            p.dim,
        );
        painter.text(
            pos2(footer.left() + 34.0, footer.center().y),
            Align2::LEFT_CENTER,
            "kitje",
            FontId::proportional(12.0),
            p.dim,
        );
        if let Some(item) = self.items.get(self.selected) {
            let mut x = footer.right() - 12.0;
            // Right to left; an action that would run into the "kitje" label is left out.
            let limit = footer.left() + 80.0;
            for (label, keys) in footer_actions(item).into_iter().rev() {
                let g = painter.layout_no_wrap(t(label), FontId::proportional(12.0), p.dim);
                if x - keycap_width(&painter, keys) - 6.0 - g.size().x < limit {
                    break;
                }
                let w = keycap(&painter, pos2(x, footer.center().y), keys, false, p);
                x -= w + 6.0;
                x -= g.size().x;
                painter.galley(pos2(x, footer.center().y - g.size().y / 2.0), g, p.dim);
                x -= 16.0;
            }
        }

        if let Some(i) = clicked {
            self.select(i);
        }
        if let Some((i, reveal)) = opened {
            self.activate(i, if reveal { How::Reveal } else { How::Open });
        }
        if animating {
            ctx.request_repaint();
        }
    }
}

/// The loading light: a soft streak of `color` on the line at `y`, `phase` (0..1) of its way
/// from off the left of `left..right` to off the right.
fn draw_flow(painter: &egui::Painter, y: f32, left: f32, right: f32, phase: f32, color: Color32) {
    let width = right - left;
    let streak = width * 0.45;
    // Eased, so the light speeds through the middle and lingers less at the ends.
    let eased = 0.5 - 0.5 * (phase * std::f32::consts::PI).cos();
    let start = left - streak + eased * (width + streak);
    let clip = Rect::from_min_max(pos2(left, y - 2.0), pos2(right, y + 2.0));
    let mut mesh = egui::Mesh::default();
    const STEPS: u32 = 32;
    for k in 0..=STEPS {
        let u = k as f32 / STEPS as f32;
        let x = start + u * streak;
        // Brightest in the middle, nothing at the ends.
        let c = color.gamma_multiply((u * std::f32::consts::PI).sin().powi(2));
        mesh.colored_vertex(pos2(x, y - 1.0), c);
        mesh.colored_vertex(pos2(x, y + 1.0), c);
        if k > 0 {
            let i = 2 * k;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    painter.with_clip_rect(clip).add(mesh);
}

fn row_height(row: &Row) -> f32 {
    if matches!(row, Row::Header(_)) { HEADER_H } else { ROW_H }
}

/// Where to show the item at `index`, in points from the top of the list: its row, from its
/// section's header when it is the section's first.
fn selection_span(rows: &[Row], index: usize) -> Option<(f32, f32)> {
    let mut y = 0.0;
    let mut header_top = None;
    for row in rows {
        match *row {
            Row::Header(_) => header_top = Some(y),
            Row::Item(i) if i == index => return Some((header_top.unwrap_or(y), y + ROW_H)),
            Row::Item(_) => header_top = None,
        }
        y += row_height(row);
    }
    None
}

/// The scroll offset nearest `scroll` that shows all of `span` in a view `view_h` tall.
fn reveal(scroll: f32, (top, bottom): (f32, f32), view_h: f32) -> f32 {
    if top < scroll {
        top
    } else if bottom > scroll + view_h {
        (bottom - view_h).min(top)
    } else {
        scroll
    }
}

/// Draw `text` right after the search text, on a rounded tint like Spotlight (the completion,
/// or the hint to search inside). A leading space stays outside the tint; text that continues
/// the typed word starts right at the cursor, its tint square there. False when there is no
/// room for it.
fn draw_trailing(painter: &egui::Painter, text: &str, out: &egui::text_edit::TextEditOutput, field: Rect, fg: Color32, bg: Color32) -> bool {
    let font = FontId::proportional(22.0);
    let gap = if text.starts_with(' ') { painter.layout_no_wrap(" ".into(), font.clone(), fg).size().x } else { 0.0 };
    let pad_l = if gap > 0.0 { COMPLETION_PAD } else { 0.0 };
    let x = out.galley_pos.x + out.galley.size().x + gap;
    let max_w = field.right() - x - pad_l - COMPLETION_PAD;
    if max_w < 24.0 {
        return false;
    }
    let galley = one_line(painter, text.trim_start(), font, fg, max_w);
    let text_pos = pos2(x + pad_l, out.galley_pos.y);
    // The line's top has room for accents the text rarely has: start lower, so the tint sits
    // evenly around the letters, descenders included.
    let pill = Rect::from_min_size(text_pos, galley.size())
        .with_min_y(text_pos.y + 6.0)
        .with_min_x(x)
        .with_max_x(text_pos.x + galley.size().x + COMPLETION_PAD);
    let corners = if gap > 0.0 { CornerRadius::same(7) } else { CornerRadius { nw: 0, sw: 0, ne: 7, se: 7 } };
    let clip = painter.with_clip_rect(field);
    clip.rect_filled(pill, corners, bg);
    clip.galley(text_pos, galley, fg);
    true
}

fn push_section(title: String, section: Vec<Item>, items: &mut Vec<Item>, rows: &mut Vec<Row>) {
    if section.is_empty() {
        return;
    }
    rows.push(Row::Header(title));
    for it in section {
        rows.push(Row::Item(items.len()));
        items.push(it);
    }
}

/// Draw a result icon centred at `center`: the shell icon for a path, or a glyph on a tile.
/// `selected`: on the accent highlight, where the tile gets a light rim.
fn draw_icon(painter: &egui::Painter, icons: &mut Icons, icon: &Icon, center: Pos2, selected: bool, p: &Palette) {
    match icon {
        Icon::Path(path, kind) => {
            let ppp = painter.ctx().pixels_per_point();
            if let Some(tex) = icons.get(path, *kind, icons::pixel_size(ppp)) {
                draw_texture(painter, tex, center);
            }
        }
        Icon::Glyph(ch, tint) => {
            let [r, g, b] = tint.rgb([p.accent.r(), p.accent.g(), p.accent.b()]);
            let glyph_color = if *tint == Tint::Accent { p.on_accent } else { Color32::WHITE };
            let tile = Rect::from_center_size(center, vec2(icons::ICON_PT, icons::ICON_PT)).shrink(1.0);
            painter.rect_filled(tile, CornerRadius::same(8), Color32::from_rgb(r, g, b));
            // A soft top highlight gives the tile some depth.
            let hi = Rect::from_min_max(tile.min, pos2(tile.max.x, tile.center().y));
            painter.rect_filled(hi, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, Color32::from_rgba_unmultiplied(255, 255, 255, 28));
            if selected {
                painter.rect_stroke(tile, CornerRadius::same(8), Stroke::new(1.0, Color32::from_white_alpha(90)), egui::StrokeKind::Inside);
            }
            painter.text(tile.center(), Align2::CENTER_CENTER, *ch, icon_font(15.5), glyph_color);
        }
    }
}

/// An icon texture, exactly the physical pixels it has, on whole pixels.
fn draw_texture(painter: &egui::Painter, tex: egui::TextureId, center: Pos2) {
    let r = icons::icon_rect(center, painter.ctx().pixels_per_point());
    painter.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// What the search field's right-hand icon shows for an item (issue #52): the program that
/// opens it, where that is not simply the item's own icon.
#[derive(Debug, PartialEq)]
enum Opener {
    /// The item's own icon, as in its row.
    Row,
    /// The program Windows opens this file type (".pdf") or protocol ("http") with.
    Assoc(String),
    /// Explorer, for folders.
    Explorer,
}

fn opener(item: &Item) -> Opener {
    match (&item.icon, &item.action) {
        (Icon::Path(_, Kind::Folder), _) => Opener::Explorer,
        (Icon::Path(path, kind), _) if icons::has_own_icon(path, *kind) => Opener::Row,
        (Icon::Path(path, Kind::File), _) => {
            let ext = icons::extension(path);
            if ext.is_empty() { Opener::Row } else { Opener::Assoc(format!(".{ext}")) }
        }
        (Icon::Glyph(..), Action::Open(url)) if url.starts_with("http://") || url.starts_with("https://") => {
            Opener::Assoc("http".into())
        }
        _ => Opener::Row,
    }
}

/// Text of the key hint on the selected row.
fn enter_hint(item: &Item, confirming: bool) -> String {
    match &item.action {
        Action::None => String::new(),
        _ if confirming => t("launcher.enter_confirm"),
        _ => t("launcher.enter"),
    }
}

/// Footer hints: (text key of what, keys), left to right.
fn footer_actions(item: &Item) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    match (&item.action, item.kind()) {
        (Action::Open(_), Some(Kind::App)) => {
            out.push(("launcher.footer.run_as_admin", "Ctrl+Shift+Enter"));
            out.push(("launcher.footer.open", "Enter"));
        }
        (Action::Open(_), Some(_)) => {
            out.push(("launcher.footer.copy_path", "Ctrl+Shift+C"));
            out.push(("launcher.footer.reveal", "Ctrl+Enter"));
            out.push(("launcher.footer.open", "Enter"));
        }
        (Action::Open(u), None) if u.starts_with("http") => out.push(("launcher.footer.open_in_browser", "Enter")),
        (Action::Open(_), None) | (Action::Launch { .. } | Action::OpenWith { .. }, _) => out.push(("launcher.footer.open", "Enter")),
        (Action::Copy(_), _) => out.push(("launcher.footer.copy", "Enter")),
        (Action::Run(_), _) => {
            out.push(("launcher.footer.admin", "Ctrl+Shift+Enter"));
            out.push(("launcher.footer.run", "Enter"));
        }
        (Action::Switch(_), _) => out.push(("launcher.footer.switch", "Enter")),
        (Action::System(_), _) => out.push(("launcher.footer.execute", "Enter")),
        (Action::StartEverything, _) => out.push(("launcher.footer.start_everything", "Enter")),
        (Action::Troubleshoot, _) => out.push(("launcher.footer.install_everything", "Enter")),
        (Action::None, _) => {}
    }
    out
}

fn keycap_width(painter: &egui::Painter, keys: &str) -> f32 {
    painter.layout_no_wrap(keys.to_string(), FontId::proportional(11.0), Color32::WHITE).size().x + 12.0
}

/// Draw a key label right-aligned at `right_center`; returns its width.
fn keycap(painter: &egui::Painter, right_center: Pos2, keys: &str, on_accent: bool, p: &Palette) -> f32 {
    let (fg, bg, line) = if on_accent {
        (p.on_accent, style::with_alpha(p.on_accent, 40), style::with_alpha(p.on_accent, 60))
    } else {
        (p.dim, p.key_bg, p.key_line)
    };
    let g = painter.layout_no_wrap(keys.to_string(), FontId::proportional(11.0), fg);
    let w = g.size().x + 12.0;
    let r = Rect::from_min_max(pos2(right_center.x - w, right_center.y - 10.0), pos2(right_center.x, right_center.y + 10.0));
    painter.rect(r, CornerRadius::same(5), bg, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    painter.galley(r.center() - g.size() / 2.0, g, fg);
    w
}

fn one_line(painter: &egui::Painter, text: &str, font: FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat::simple(font, color));
    job.wrap.max_width = max_w.max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

impl eframe::App for Kitje {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        Kitje::frame(self, ui);
    }
}

impl crate::window_loop::GlassApp for Kitje {
    fn frame(&mut self, ui: &mut egui::Ui) {
        Kitje::frame(self, ui);
    }

    fn glass_colors(&self) -> (Color32, Color32) {
        (self.palette.glass, self.palette.rim)
    }

    fn take_motion(&mut self) -> Option<crate::glass::Motion> {
        self.motion.take()
    }
}

impl Kitje {
    /// One frame of the launcher, from either event loop (`window_loop`, or eframe's).
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();

        // We start in the tray, unless started with `--show [text]`. eframe (the fallback)
        // makes the window visible right after frame 1, so act on frame 2.
        if self.startup_frames < 1 {
            self.startup_frames += 1;
            ctx.request_repaint();
            return;
        }
        if !self.started {
            self.started = true;
            WIN_CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));
            match crate::SHOW_ON_START.get() {
                Some(text) => {
                    self.query = text.clone();
                    win::show();
                }
                None => win::hide(),
            }
            ctx.request_repaint();
            return;
        }

        if win::take_show_pending() {
            self.on_show(&ctx);
        } else if style::theme_changed(&mut self.theme_seen) {
            // Windows' colours changed while the launcher is open (issue #56).
            self.refresh_theme(&ctx);
        }
        if let Some(at) = self.demo {
            if at.elapsed() >= Duration::from_millis(2600) {
                self.demo = None;
                win::hide();
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        // Going away (#60): the glass plays it, then the window hides. The content stays drawn
        // (the glass's ghost shows it), but takes no more input.
        if win::is_closing() {
            let since = match self.closing {
                Some(at) => at,
                None => {
                    self.motion = Some(crate::glass::Motion::Out);
                    *self.closing.insert(Instant::now())
                }
            };
            let left = Duration::from_secs_f32(crate::glass::out_seconds()).saturating_sub(since.elapsed());
            if left.is_zero() {
                self.closing = None;
                win::hide_now();
                return;
            }
            ctx.request_repaint_after(left);
            ctx.input_mut(|i| i.events.clear());
            self.draw(ui);
            return;
        }
        self.closing = None;

        // Hide when another window takes focus.
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(false);
        if focused {
            self.was_focused = true;
        } else if self.was_focused && self.cfg.hide_on_blur && win::is_shown() {
            self.was_focused = false;
            win::hide();
            return;
        }

        ctx.input(|i| self.composition.observe(&i.events));

        let frame_start = Instant::now();
        self.icons.poll(&ctx);
        self.receive();
        if let Some(until) = self.batch_until {
            let now = Instant::now();
            if now >= until {
                self.commit();
            } else {
                ctx.request_repaint_after(until - now);
            }
        }
        self.handle_keys(&ctx);
        self.draw(ui);
        self.on_query_changed();
        self.receive();
        crate::trace(&format!("frame {:.1} ms", frame_start.elapsed().as_secs_f64() * 1000.0));

        // Grow and shrink on a spring towards the height the list needs, overshooting a little.
        // Under eframe the size stays put while the IME is composing (workaround for egui#9308,
        // see `ime`); the list is clipped above the footer until the text is committed. Without
        // animations the size changes in one step, which never triggers the bug. kitje's own
        // loop (`window_loop`) has no such bug, so there the window follows the pinyin.
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.05);
        self.last_frame = Instant::now();
        let desired = self.desired_height();
        let spring = &mut self.height_spring;
        if !self.cfg.animations {
            spring.snap(desired);
        } else if self.hold_height_while_composing && self.composition.is_composing() {
            spring.snap(self.height);
        } else {
            spring.set_target(desired);
            if spring.step(dt) {
                ctx.request_repaint();
            }
            // Never cut into the search bar, even on the bounce.
            if spring.value() < BAR_H {
                spring.snap(BAR_H);
            }
        }
        let next = spring.value().round();
        if (next - self.height).abs() >= 1.0 {
            self.height = next;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(self.cfg.width, next)));
        }
    }
}

fn win_ctx() -> Option<egui::Context> {
    WIN_CTX.with(|c| c.borrow().clone())
}

thread_local! {
    static WIN_CTX: std::cell::RefCell<Option<egui::Context>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sections: "Top" with item 0, "Files" with items 1..=n.
    fn rows(n: usize) -> Vec<Row> {
        let mut rows = vec![Row::Header("Top".into()), Row::Item(0), Row::Header("Files".into())];
        rows.extend((1..=n).map(Row::Item));
        rows
    }

    fn file(path: &str, kind: Kind) -> Item {
        let item = Item::new("x", "", Icon::Path(path.into(), kind), Action::Open(path.into()));
        Item { remember: true, path: path.into(), ..item }
    }

    #[test]
    fn files_show_the_program_that_opens_their_type() {
        assert_eq!(opener(&file(r"C:\a\Report.PDF", Kind::File)), Opener::Assoc(".pdf".into()));
        assert_eq!(opener(&file(r"C:\a\Makefile", Kind::File)), Opener::Row, "no type, no program");
    }

    #[test]
    fn programs_shortcuts_and_windows_show_their_own_icon() {
        assert_eq!(opener(&file(r"C:\x\git.exe", Kind::File)), Opener::Row);
        assert_eq!(opener(&file(r"C:\x\Chrome.lnk", Kind::App)), Opener::Row);
        assert_eq!(opener(&file("shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", Kind::App)), Opener::Row);
        let window = Item::new("Doc", "", Icon::Path(r"C:\x\WINWORD.EXE".into(), Kind::File), Action::Switch(1));
        assert_eq!(opener(&window), Opener::Row);
    }

    #[test]
    fn folders_show_explorer() {
        assert_eq!(opener(&file(r"C:\Users", Kind::Folder)), Opener::Explorer);
    }

    #[test]
    fn web_rows_show_the_browser_and_other_glyph_rows_their_tile() {
        let web = Item::new("rust", "", Icon::Glyph(glyph::GLOBE, Tint::Blue), Action::Open("https://example.com/?q=rust".into()));
        assert_eq!(opener(&web), Opener::Assoc("http".into()));
        let settings = Item::new("Display", "", Icon::Glyph(glyph::DISPLAY, Tint::Blue), Action::Open("ms-settings:display".into()));
        assert_eq!(opener(&settings), Opener::Row);
        let calc = Item::new("36", "", Icon::Glyph(glyph::CALC, Tint::Orange), Action::Copy("36".into()));
        assert_eq!(opener(&calc), Opener::Row);
    }

    #[test]
    fn names_and_answers_complete_but_rows_restating_the_search_do_not() {
        let glyph_row = |g, action| Item::new("t", "", Icon::Glyph(g, Tint::Blue), action);
        assert!(file(r"C:\a\b.txt", Kind::File).completes());
        assert!(Item::new("Doc", "", Icon::Path(r"C:\x\WINWORD.EXE".into(), Kind::File), Action::Switch(1)).completes());
        assert!(glyph_row(glyph::DISPLAY, Action::Open("ms-settings:display".into())).completes());
        assert!(glyph_row(glyph::CALC, Action::Copy("36".into())).completes());
        assert!(!glyph_row(glyph::GLOBE, Action::Open("https://example.com/?q=rust".into())).completes(), "web search");
        assert!(!glyph_row(glyph::LINK, Action::Open("https://example.com".into())).completes(), "address");
        assert!(!glyph_row(glyph::TERMINAL, Action::Run("dir".into())).completes(), "command line");
        assert!(!glyph_row(glyph::BOOK, Action::Copy("apple".into())).completes(), "dictionary");
        assert!(!glyph_row(glyph::WARNING, Action::StartEverything).completes(), "information");
    }

    #[test]
    fn the_first_item_of_a_section_brings_its_header() {
        let rows = rows(10);
        assert_eq!(selection_span(&rows, 0), Some((0.0, HEADER_H + ROW_H)));
        let files = HEADER_H + ROW_H;
        assert_eq!(selection_span(&rows, 1), Some((files, files + HEADER_H + ROW_H)));
        let second = files + HEADER_H + ROW_H;
        assert_eq!(selection_span(&rows, 2), Some((second, second + ROW_H)));
        assert_eq!(selection_span(&rows, 11), None);
    }

    #[test]
    fn reveal_scrolls_as_little_as_it_can() {
        // Already in view: stays.
        assert_eq!(reveal(10.0, (20.0, 60.0), 100.0), 10.0);
        // Below: its bottom lines up with the view's.
        assert_eq!(reveal(0.0, (150.0, 196.0), 100.0), 96.0);
        // Above: its top lines up with the view's.
        assert_eq!(reveal(96.0, (28.0, 74.0), 100.0), 28.0);
        // Taller than the view: its top wins.
        assert_eq!(reveal(0.0, (150.0, 300.0), 100.0), 150.0);
    }

    #[test]
    fn the_list_is_capped_at_six_and_a_half_rows() {
        let tall: f32 = rows(20).iter().map(row_height).sum();
        assert!(tall > MAX_LIST_H);
        let short: f32 = rows(2).iter().map(row_height).sum();
        assert!(short < MAX_LIST_H);
    }
}

