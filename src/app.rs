//! The launcher window: a search field over a sectioned result list, styled after Spotlight.

use std::collections::HashMap;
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
use crate::ime::Composition;
use crate::item::{Action, Icon, Item, SysCmd, Tint, glyph};
use crate::online::{self, DictEntry};
use crate::plugins::{self, Local};
use crate::style::{self, ease_out, icon_font};
use crate::{calc, currency, tray, win, winlist};

const BAR_H: f32 = 60.0;
const ROW_H: f32 = 46.0;
const HEADER_H: f32 = 28.0;
const LIST_PAD: f32 = 6.0;
const FOOTER_H: f32 = 34.0;
const SEARCH_ID: &str = "kitje-search";
/// How long the window takes to fade in, and new rows to appear.
const FADE_S: f32 = 0.14;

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

/// The launcher's colours; the welcome wizard uses them too.
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) tint: Color32,
    pub(crate) text: Color32,
    pub(crate) dim: Color32,
    pub(crate) header: Color32,
    pub(crate) line: Color32,
    pub(crate) accent: Color32,
    pub(crate) hover: Color32,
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
        let accent = style::accent();
        let a = if blur { 178 } else { 250 };
        if dark {
            Self {
                tint: Color32::from_rgba_unmultiplied(30, 30, 33, a),
                text: Color32::from_rgb(238, 238, 242),
                dim: Color32::from_rgb(150, 150, 158),
                header: Color32::from_rgb(132, 132, 140),
                line: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                accent,
                hover: Color32::from_rgba_unmultiplied(255, 255, 255, 12),
                footer: Color32::from_rgba_unmultiplied(255, 255, 255, 8),
                key_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                key_line: Color32::from_rgba_unmultiplied(255, 255, 255, 30),
                danger: Color32::from_rgb(255, 105, 97),
                ok: Color32::from_rgb(48, 209, 88),
                warn: Color32::from_rgb(255, 179, 64),
                glass: Color32::from_rgba_unmultiplied(62, 62, 65, 212),
                rim: Color32::from_rgba_unmultiplied(255, 255, 255, 60),
            }
        } else {
            Self {
                tint: Color32::from_rgba_unmultiplied(248, 248, 250, a),
                text: Color32::from_rgb(22, 22, 26),
                dim: Color32::from_rgb(104, 104, 112),
                header: Color32::from_rgb(120, 120, 128),
                line: Color32::from_rgba_unmultiplied(0, 0, 0, 20),
                accent,
                hover: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
                footer: Color32::from_rgba_unmultiplied(0, 0, 0, 6),
                key_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
                key_line: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                danger: Color32::from_rgb(215, 40, 40),
                ok: Color32::from_rgb(30, 158, 70),
                warn: Color32::from_rgb(199, 119, 0),
                glass: Color32::from_rgba_unmultiplied(240, 240, 242, 225),
                rim: Color32::from_rgba_unmultiplied(0, 0, 0, 64),
            }
        }
    }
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
    /// Key of a command waiting for its confirming second Enter.
    confirm: Option<String>,

    search_tx: Sender<Request>,
    search_rx: Receiver<Response>,
    online_tx: Sender<online::Request>,
    online_rx: Receiver<online::Response>,
    icons: Icons,
    palette: Palette,
    dark: bool,
    blur: bool,
    was_focused: bool,
    /// Pinyin being typed: the window height waits for it (see `ime`).
    composition: Composition,
    /// Hold the height still while composing: only needed under eframe (egui#9308, see `ime`).
    hold_height_while_composing: bool,
    started: bool,
    startup_frames: u8,
    sent_at: Instant,
    last_pointer: Option<Pos2>,

    // Animation.
    height: f32,
    shown_at: Instant,
    /// Shown as the welcome wizard's demonstration of the shortcut: labelled, hides by itself.
    demo: Option<Instant>,
    /// When each row (by key) first appeared.
    appeared: HashMap<String, Instant>,
    sel_y: Option<f32>,
    last_frame: Instant,
    /// The acrylic grain, on composition glass.
    grain: Option<egui::TextureHandle>,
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
        ctx.global_style_mut(|s| {
            s.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(10, 132, 255, 110);
            s.interaction.selectable_labels = false;
        });

        let cfg = config::get();
        let dark = style::is_dark(&cfg);
        let blur = win::style_window(dark);
        crate::apps::refresh_if_stale();
        let repaint = ctx.clone();
        let (search_tx, search_rx) = everything::spawn(move || repaint.request_repaint());
        let repaint = ctx.clone();
        let (online_tx, online_rx) = online::spawn(move || repaint.request_repaint());

        Self {
            icons: Icons::new(ctx.clone()),
            palette: Palette::new(dark, blur),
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
            confirm: None,
            search_tx,
            search_rx,
            online_tx,
            online_rx,
            dark,
            blur,
            was_focused: false,
            composition: Composition::default(),
            hold_height_while_composing: false,
            started: false,
            startup_frames: 0,
            sent_at: Instant::now(),
            last_pointer: None,
            height: BAR_H,
            shown_at: Instant::now(),
            demo: None,
            appeared: HashMap::new(),
            sel_y: None,
            last_frame: Instant::now(),
            grain: None,
        }
    }

    fn on_show(&mut self, ctx: &egui::Context) {
        self.cfg = config::get();
        let dark = style::is_dark(&self.cfg);
        if dark != self.dark || !self.started {
            self.dark = dark;
            self.blur = win::style_window(dark);
        }
        self.palette = Palette::new(self.dark, self.blur);
        crate::apps::refresh_if_stale();
        self.was_focused = false;
        self.composition.reset();
        self.selected = 0;
        self.confirm = None;
        self.shown_at = Instant::now();
        let (demo, query) = win::take_show_extras();
        self.demo = demo.then(Instant::now);
        if let Some(query) = query {
            self.query = query;
        }
        self.sel_y = None;
        self.last_pointer = None;
        // Rows already listed don't fade in again; the whole window fades instead.
        let now = Instant::now() - Duration::from_secs(1);
        for t in self.appeared.values_mut() {
            *t = now;
        }
        // Windows may have opened or closed since: refresh plugin results.
        if !self.query.trim().is_empty() {
            self.local = plugins::local(&self.query, &self.cfg);
            self.rebuild();
        }
        // Like Spotlight: keep the last search, selected, so typing replaces it.
        let id = egui::Id::unique(SEARCH_ID);
        if let Some(mut state) = TextEdit::load_state(ctx, id) {
            let len = self.query.chars().count();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(len),
            )));
            TextEdit::store_state(ctx, id, state);
        }
        ctx.memory_mut(|m| m.request_focus(id));
    }

    fn on_query_changed(&mut self) {
        if self.query == self.sent_query {
            return;
        }
        self.sent_query = self.query.clone();
        self.user_moved = false;
        self.confirm = None;
        self.next_id += 1;
        let q = self.query.trim().to_string();
        self.local = plugins::local(&q, &self.cfg);
        self.files = None;
        self.dict = Dict::Idle;

        if q.is_empty() {
            self.files_done = true;
            self.rebuild();
            return;
        }
        if !self.local.exclusive {
            self.files_done = false;
            self.sent_at = Instant::now();
            crate::trace(&format!("send #{} {:?}", self.next_id, q));
            let _ = self.search_tx.send(Request::Search {
                id: self.next_id,
                query: q.clone(),
                excludes: self.cfg.exclude.clone(),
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
        self.rebuild();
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
            self.rebuild();
        }
    }

    /// Combine calculator, plugins, files and dictionary into the sectioned list.
    fn rebuild(&mut self) {
        let q = self.query.trim().to_string();
        let mut items: Vec<Item> = Vec::new();
        let mut rows: Vec<Row> = Vec::new();
        if q.is_empty() {
            self.items.clear();
            self.rows.clear();
            self.selected = 0;
            return;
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

        // Results arrive in stages; if the user already moved the selection, keep it on the same item.
        let keep = self.user_moved.then(|| self.items.get(self.selected).map(Item::key)).flatten();
        self.selected = keep.and_then(|k| items.iter().position(|i| i.key() == k)).unwrap_or(0);

        let now = Instant::now();
        let mut appeared = HashMap::with_capacity(items.len());
        for it in &items {
            let k = it.key();
            let t = self.appeared.get(&k).copied().unwrap_or(now);
            appeared.insert(k, t);
        }
        self.appeared = appeared;
        self.items = items;
        self.rows = rows;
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
                    SysCmd::KitjeQuit => std::process::exit(0),
                    SysCmd::KitjeReload => {
                        tray::reload();
                        self.cfg = config::get();
                    }
                    other => win::system(other),
                }
            }
        }
    }

    fn copy_path(&mut self, ctx: &egui::Context) {
        if let Some(item) = self.items.get(self.selected) {
            if !item.path.is_empty() {
                ctx.copy_text(item.path.clone());
            }
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let n = self.items.len();
        let (down, up, enter_admin, enter_ctrl, enter, esc, copy) = ctx.input_mut(|i| {
            let down = i.consume_key(Modifiers::NONE, Key::ArrowDown) || i.consume_key(Modifiers::NONE, Key::Tab);
            let up = i.consume_key(Modifiers::NONE, Key::ArrowUp) || i.consume_key(Modifiers::SHIFT, Key::Tab);
            let enter_admin = i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Enter);
            let enter_ctrl = i.consume_key(Modifiers::CTRL, Key::Enter);
            let enter = i.consume_key(Modifiers::NONE, Key::Enter);
            let esc = i.consume_key(Modifiers::NONE, Key::Escape);
            let copy = i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::C);
            (down, up, enter_admin, enter_ctrl, enter, esc, copy)
        });
        if n > 0 && (down || up) {
            self.selected = if down { (self.selected + 1) % n } else { (self.selected + n - 1) % n };
            self.user_moved = true;
            self.confirm = None;
        }
        if enter_admin {
            self.activate(self.selected, How::Admin);
        } else if enter_ctrl {
            self.activate(self.selected, How::Reveal);
        } else if enter {
            self.activate(self.selected, How::Open);
        }
        if copy {
            self.copy_path(ctx);
        }
        if esc {
            if self.confirm.is_some() {
                self.confirm = None;
            } else if self.query.is_empty() {
                win::hide();
            } else {
                self.query.clear();
            }
        }
    }

    fn list_height(&self) -> f32 {
        self.rows.iter().map(|r| if matches!(r, Row::Header(_)) { HEADER_H } else { ROW_H }).sum()
    }

    fn desired_height(&self) -> f32 {
        if self.rows.is_empty() {
            return BAR_H;
        }
        BAR_H + 1.0 + LIST_PAD * 2.0 + self.list_height() + FOOTER_H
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
        // composition tree, and egui adds the acrylic grain.
        if win::glass() {
            let grain = self.grain.get_or_insert_with(|| crate::glass::grain(&ctx));
            let mut mesh = egui::Mesh::with_texture(grain.id());
            let tiles = full.size() / crate::glass::GRAIN_SIDE as f32;
            mesh.add_rect_with_uv(full, Rect::from_min_size(Pos2::ZERO, tiles), crate::glass::GRAIN_COLOR);
            ui.painter().add(mesh);
        } else {
            ui.painter().rect_filled(full, CornerRadius::ZERO, p.tint);
        }
        // Inner corners follow the window's: the rows sit 8 points in.
        let row_radius = if win::glass() { (crate::glass::RADIUS - 8.0) as u8 } else { 9 };
        let shown = if anim { ease_out(self.shown_at.elapsed().as_secs_f32() / FADE_S) } else { 1.0 };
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
        if self.demo.is_some() {
            // "This is what the shortcut opens", in the welcome wizard's demonstration.
            let galley = painter.layout_no_wrap(t("welcome.hotkey.launcher_tag"), FontId::proportional(12.0), Color32::WHITE);
            let w = galley.size().x + 20.0;
            let tag = Rect::from_center_size(pos2(right_edge - w / 2.0, bar.center().y), vec2(w, 24.0));
            painter.rect_filled(tag, CornerRadius::same(8), p.accent);
            painter.galley(tag.center() - galley.size() / 2.0, galley, Color32::WHITE);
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
        if self.searching() {
            let c = pos2(right_edge - 9.0, bar.center().y);
            let t = ctx.input(|i| i.time) as f32;
            let start = t * 5.5;
            let pts: Vec<Pos2> = (0..=20)
                .map(|k| {
                    let a = start + k as f32 / 20.0 * 4.4;
                    c + vec2(a.cos(), a.sin()) * 7.0
                })
                .collect();
            painter.add(egui::Shape::line(pts, Stroke::new(1.8, p.dim)));
            right_edge -= 26.0;
            animating = true;
        }
        let field = Rect::from_min_max(pos2(bar.left() + 48.0, bar.top()), pos2(right_edge, bar.bottom()));
        let edit = TextEdit::singleline(&mut self.query)
            .id(egui::Id::unique(SEARCH_ID))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(FontId::proportional(22.0))
            .text_color(p.text)
            .hint_text(egui::RichText::new(t("launcher.hint")).color(p.dim).font(FontId::proportional(22.0)))
            .align(Align2::LEFT_CENTER)
            .desired_width(field.width())
            .min_size(field.size());
        let resp = ui.put(field, edit);
        if !resp.has_focus() && !ctx.memory(|m| m.focused().is_some()) {
            resp.request_focus();
        }

        if self.rows.is_empty() {
            if animating {
                ctx.request_repaint();
            }
            return;
        }
        painter.line_segment(
            [pos2(full.left(), bar.bottom() + 0.5), pos2(full.right(), bar.bottom() + 0.5)],
            Stroke::new(1.0, p.line),
        );

        // The list is clipped above the footer while the window grows or shrinks.
        let footer = Rect::from_min_max(pos2(full.left(), (full.bottom() - FOOTER_H).max(bar.bottom() + 1.0)), full.max);
        let list_clip = Rect::from_min_max(pos2(full.left(), bar.bottom() + 1.0), pos2(full.right(), footer.top()));
        let list_painter = painter.with_clip_rect(list_clip);

        let pointer = ctx.input(|i| i.pointer.hover_pos());
        // Only a real mouse move selects: not a pointer that happens to rest where the window opens.
        let pointer_moved = self.last_pointer.is_some() && pointer != self.last_pointer;
        self.last_pointer = pointer;

        // Where the selected row is, for the sliding highlight.
        let left = full.left() + 8.0;
        let right = full.right() - 8.0;
        let top = bar.bottom() + 1.0 + LIST_PAD;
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
                Some(cur) if anim && (cur - ty).abs() > 0.5 => {
                    animating = true;
                    cur + (ty - cur) * (1.0 - (-dt * 28.0).exp())
                }
                _ => ty,
            };
            self.sel_y = Some(cur);
            let rect = Rect::from_min_max(pos2(left, cur), pos2(right, cur + ROW_H));
            list_painter.rect_filled(rect, CornerRadius::same(row_radius), p.accent);
        }

        let now = Instant::now();
        let mut y = top;
        let mut clicked = None;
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
                    if resp.hovered() && pointer_moved && self.selected != i {
                        self.selected = i;
                        self.user_moved = true;
                        self.confirm = None;
                    }
                    if resp.clicked() {
                        clicked = Some((i, ctx.input(|inp| inp.modifiers.ctrl)));
                    }

                    // New rows fade in and slide up a little.
                    let age = self.appeared.get(&item.key()).map(|t| now - *t).unwrap_or_default();
                    let t = if anim { ease_out(age.as_secs_f32() / FADE_S) } else { 1.0 };
                    if t < 1.0 {
                        animating = true;
                    }
                    let mut rp = list_painter.clone();
                    rp.multiply_opacity(t);
                    let dy = (1.0 - t) * 6.0;

                    let selected = i == self.selected;
                    if !selected && resp.hovered() {
                        rp.rect_filled(rect, CornerRadius::same(row_radius), p.hover);
                    }
                    let (title_c, sub_c) = if selected {
                        (Color32::WHITE, Color32::from_rgba_unmultiplied(255, 255, 255, 205))
                    } else {
                        (p.text, p.dim)
                    };

                    // Icon.
                    let icon_center = pos2(rect.left() + 27.0, rect.center().y + dy);
                    let icon_rect = Rect::from_center_size(icon_center, vec2(30.0, 30.0));
                    match &item.icon {
                        Icon::Path(path, kind) => {
                            // Exactly the physical pixels the texture has, on whole pixels.
                            let ppp = ctx.pixels_per_point();
                            if let Some(tex) = self.icons.get(path, *kind, icons::pixel_size(ppp)) {
                                let r = icons::icon_rect(icon_center, ppp);
                                rp.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            }
                        }
                        Icon::Glyph(ch, tint) => {
                            let [r, g, b] = if *tint == Tint::Accent {
                                [p.accent.r(), p.accent.g(), p.accent.b()]
                            } else {
                                tint.rgb()
                            };
                            let base = Color32::from_rgb(r, g, b);
                            let tile = icon_rect.shrink(1.0);
                            rp.rect_filled(tile, CornerRadius::same(8), base);
                            // A soft top highlight gives the tile some depth.
                            let hi = Rect::from_min_max(tile.min, pos2(tile.max.x, tile.center().y));
                            rp.rect_filled(
                                hi,
                                CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 },
                                Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                            );
                            if selected {
                                rp.rect_stroke(tile, CornerRadius::same(8), Stroke::new(1.0, Color32::from_white_alpha(90)), egui::StrokeKind::Inside);
                            }
                            rp.text(tile.center(), Align2::CENTER_CENTER, *ch, icon_font(15.5), Color32::WHITE);
                        }
                    }

                    // Title and subtitle, cut with an ellipsis when too long.
                    let text_left = rect.left() + 52.0;
                    let confirming = confirm.as_deref() == Some(item.key().as_str());
                    let hint = if selected { enter_hint(item, confirming) } else { String::new() };
                    let hint_w = if hint.is_empty() { 0.0 } else { keycap_width(&rp, &hint) + 12.0 };
                    let max_w = rect.right() - 12.0 - hint_w - text_left;
                    let subtitle = if confirming {
                        tf("launcher.confirm", &[("title", &item.title)])
                    } else {
                        item.subtitle.clone()
                    };
                    let sub_color = if confirming && !selected { p.danger } else { sub_c };
                    // Answers (calculator, currency) are shown big, like Spotlight does.
                    let answer = matches!(item.icon, Icon::Glyph(glyph::CALC | glyph::MONEY, _)) && matches!(item.action, Action::Copy(_));
                    let title_size = if answer { 18.0 } else { 14.5 };
                    let title = one_line(&rp, &item.title, FontId::proportional(title_size), title_c, max_w);
                    if subtitle.is_empty() {
                        rp.galley(pos2(text_left, rect.center().y - title.size().y / 2.0 + dy), title, title_c);
                    } else {
                        let sub = one_line(&rp, &subtitle, FontId::proportional(11.5), sub_color, max_w);
                        let (title_y, sub_y) = if answer { (1.5, 27.5) } else { (5.0, 25.5) };
                        rp.galley(pos2(text_left, rect.top() + title_y + dy), title, title_c);
                        rp.galley(pos2(text_left, rect.top() + sub_y + dy), sub, sub_color);
                    }
                    if !hint.is_empty() {
                        keycap(&rp, pos2(rect.right() - 12.0, rect.center().y), &hint, true, p);
                    }
                }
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

        if let Some((i, reveal)) = clicked {
            self.activate(i, if reveal { How::Reveal } else { How::Open });
        }
        if animating {
            ctx.request_repaint();
        }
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
        (Action::Open(_), None) | (Action::Launch { .. }, _) => out.push(("launcher.footer.open", "Enter")),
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
        (Color32::WHITE, Color32::from_white_alpha(40), Color32::from_white_alpha(60))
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
        self.frame(ui);
    }
}

impl Kitje {
    /// The glass's tint and border for the current theme (see `glass`).
    pub fn glass_colors(&self) -> (Color32, Color32) {
        (self.palette.glass, self.palette.rim)
    }

    /// One frame of the launcher, from either event loop (`launcher_loop`, or eframe's).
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
        }
        if let Some(at) = self.demo {
            if at.elapsed() >= Duration::from_millis(2600) {
                self.demo = None;
                win::hide();
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }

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
        self.handle_keys(&ctx);
        self.draw(ui);
        self.on_query_changed();
        self.receive();
        crate::trace(&format!("frame {:.1} ms", frame_start.elapsed().as_secs_f64() * 1000.0));

        // Grow and shrink smoothly towards the height the list needs. Under eframe the size
        // stays put while the IME is composing (workaround for egui#9308, see `ime`); the list
        // is clipped above the footer until the text is committed. Without animations the size
        // changes in one step, which never triggers the bug. kitje's own loop
        // (`launcher_loop`) has no such bug, so there the window follows the pinyin.
        let target = if self.cfg.animations && self.hold_height_while_composing && self.composition.is_composing() {
            self.height
        } else {
            self.desired_height()
        };
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.05);
        self.last_frame = Instant::now();
        let next = if self.cfg.animations && (target - self.height).abs() > 1.0 {
            ctx.request_repaint();
            self.height + (target - self.height) * (1.0 - (-dt * 22.0).exp())
        } else {
            target
        };
        let next = next.round();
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

