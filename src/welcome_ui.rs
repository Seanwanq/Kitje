//! The welcome wizard (GLOSSARY: **welcome wizard**): `kitje --welcome`, a window of its own,
//! 560×460, without a title bar. Six pages: greeting and language, shortcut, Everything,
//! preferences, try it, done.
//!
//! On a **first run** the launcher writes the settings for the system language before it opens
//! this window (`--welcome --first-run`), and every choice here is saved at once. So closing the
//! wizard half-way (Alt+F4, quitting, ending the process) leaves complete settings behind, and
//! it does not open again. Opened again from the tray it shows the current settings and changes
//! nothing by itself.

use std::time::Instant;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, Sense, Shape, Stroke, Ui, UiBuilder,
    ViewportCommand, pos2, vec2,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::app::Palette;
use crate::config::{self, Config};
use crate::everything::Kind;
use crate::i18n::{self, Lang, t};
use crate::icons::{self, Icons};
use crate::item::glyph;
use crate::style::{self, bold_font, ease_out, icon_font};
use crate::welcome_pages::{EverythingPage, Flow, HotkeyPage, PrefsPage};
use crate::{ipc, welcome, welcome_pages, win};

pub fn title() -> String {
    t("welcome.title")
}

const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 460.0;
const FOOT_H: f32 = 68.0;
const ARROW_RIGHT: char = '\u{E72A}';
const ARROW_LEFT: char = '\u{E72B}';

// Turning a page: the old one slides 36 px away and fades out, the new one slides in from the
// other side, in the direction of travel (seconds).
const SLIDE_DX: f32 = 36.0;
const SLIDE_OUT: f32 = 0.18;
const SLIDE_IN: f32 = 0.26;
const SLIDE_DELAY: f32 = 0.04;
// Page 1: kitje's icon (points square), the space under it, and the greeting's line.
const ICON: f32 = 72.0;
const ICON_GAP: f32 = 12.0;
const GREETING_H: f32 = 48.0;
/// The window fades out after "Start using kitje".
const CLOSE: f32 = 0.25;

/// kitje's icon on page 1, in physical pixels, so the shell gives it at the size it is drawn.
fn icon_px(pixels_per_point: f32) -> u32 {
    (ICON * pixels_per_point).round() as u32
}

/// The greeting on page 1: the old word slides up and out, the new one comes in from below.
struct Greeting {
    shown: &'static str,
    prev: &'static str,
    since: Instant,
}

impl Greeting {
    fn new() -> Self {
        Self { shown: "", prev: "", since: Instant::now() }
    }

    fn set(&mut self, lang: &str) {
        let word = welcome::hello(lang);
        if word != self.shown {
            self.prev = self.shown;
            self.shown = word;
            self.since = Instant::now();
        }
    }

    /// Draws the greeting centred on `center`. True while it is still moving.
    fn draw(&self, painter: &egui::Painter, center: Pos2, size: f32, color: Color32) -> bool {
        let e = self.since.elapsed().as_secs_f32();
        let out = if self.prev.is_empty() { 0.0 } else { 0.16 };
        if e < out {
            let k = ease_out(e / out);
            painter.text(center - vec2(0.0, 12.0 * k), Align2::CENTER_CENTER, self.prev, bold_font(size), color.gamma_multiply(1.0 - k));
            return true;
        }
        let k = ease_out((e - out) / 0.30);
        painter.text(center + vec2(0.0, 12.0 * (1.0 - k)), Align2::CENTER_CENTER, self.shown, bold_font(size), color.gamma_multiply(k));
        k < 1.0
    }
}

/// What the user did this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Act {
    Language(Lang),
    Primary,
    Back,
    /// "Without Everything" on the Everything page: fallback mode.
    WithoutEverything,
}

const HOTKEY: usize = crate::welcome_watch::HOTKEY_PAGE;
const EVERYTHING: usize = crate::welcome_watch::EVERYTHING_PAGE;
const PREFS: usize = 3;
const TRY: usize = 4;

struct Wizard {
    cfg: Config,
    first_run: bool,
    lang: Lang,
    system_lang: Lang,
    palette: Palette,
    dark: bool,
    blur: bool,
    /// `style::theme_generation` when the palette was made.
    theme_seen: u64,
    page: usize,
    page_at: Instant,
    /// The page being left, the direction (+1 forward, −1 back) and when it started.
    slide: Option<(usize, f32, Instant)>,
    greeting: Greeting,
    /// The first frame, and how long after it kitje's icon was first there: page 1's entrance
    /// waits for the icon, a little (`welcome::intro_time`).
    opened: Option<Instant>,
    icon_at: Option<f32>,
    /// kitje's own icon, from the shell, for the entrance.
    icons: Icons,
    exe: String,
    closing: Option<Instant>,
    hotkey: HotkeyPage,
    everything: EverythingPage,
    prefs: PrefsPage,
    /// The acrylic grain, on composition glass.
    grain: Option<egui::TextureHandle>,
}

impl Wizard {
    /// With eframe's renderer (the fallback, `KITJE_RENDERER=glow`).
    fn from_eframe(cc: &eframe::CreationContext<'_>, first_run: bool) -> Self {
        let hwnd = cc.window_handle().ok().and_then(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        });
        Self::new(&cc.egui_ctx, hwnd, first_run)
    }

    fn new(ctx: &egui::Context, hwnd: Option<isize>, first_run: bool) -> Self {
        let ctx = ctx.clone();
        style::install_fonts(&ctx);
        if let Some(hwnd) = hwnd {
            win::init(hwnd, ctx.clone());
        }
        style::follow_system(&ctx);
        let theme_seen = style::theme_generation();
        let cfg = config::reload();
        let dark = style::is_dark(&cfg);
        let blur = win::style_window(dark);
        style::set_visuals(&ctx, if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
        let system_lang = i18n::resolve("auto", &i18n::system_language());
        ipc::send(ipc::Msg::WelcomePage(0));
        let lang = i18n::current();
        let mut greeting = Greeting::new();
        greeting.set(lang.code());
        let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        Self {
            first_run,
            lang,
            system_lang,
            palette: Palette::new(dark, blur),
            dark,
            blur,
            theme_seen,
            cfg,
            page: 0,
            page_at: Instant::now(),
            slide: None,
            greeting,
            opened: None,
            icon_at: None,
            icons: Icons::new(ctx.clone()),
            exe,
            closing: None,
            hotkey: HotkeyPage::new(),
            everything: EverythingPage::new(),
            prefs: PrefsPage::new(),
            grain: None,
        }
    }

    /// Save the settings now, and have the running launcher pick them up.
    fn save_settings(&self) {
        welcome_pages::save(&self.cfg);
    }

    fn choose_language(&mut self, ctx: &egui::Context, lang: Lang) {
        if lang == self.lang {
            return;
        }
        self.lang = lang;
        self.cfg.language = if lang == self.system_lang { "auto".into() } else { lang.code().into() };
        if self.first_run {
            welcome::apply_language_defaults(&mut self.cfg, lang.code());
        }
        self.save_settings();
        i18n::set(lang);
        ctx.send_viewport_cmd(ViewportCommand::Title(title()));
        // Only a choice (click or arrow key) changes the greeting, not hovering.
        self.greeting.set(lang.code());
    }

    /// How far into page 1's entrance it is, in seconds (`welcome::intro_time`).
    fn intro_elapsed(&self) -> f32 {
        self.opened.map_or(0.0, |at| welcome::intro_time(at.elapsed().as_secs_f32(), self.icon_at))
    }

    /// Page 1's entrance now (all done about a second after the icon is there).
    fn intro(&self) -> welcome::Intro {
        welcome::intro(self.intro_elapsed())
    }

    /// kitje's icon at ICON points, or None while the shell is still loading it (or has none).
    fn icon(&mut self, pixels_per_point: f32) -> Option<egui::TextureId> {
        self.icons.get(&self.exe, Kind::File, icon_px(pixels_per_point))
    }

    /// How far kitje's icon has faded in: from when it came, so a late one fades in too
    /// (`welcome::icon_shown`).
    fn icon_shown(&self) -> f32 {
        self.opened.map_or(0.0, |at| welcome::icon_shown(at.elapsed().as_secs_f32(), self.icon_at))
    }

    /// The language list can be used once it has mostly faded in.
    fn list_ready(&self) -> bool {
        self.intro().list > 0.5
    }

    fn go(&mut self, ctx: &egui::Context, by: isize) {
        let next = self.page as isize + by;
        if !(0..welcome::PAGES as isize).contains(&next) {
            return;
        }
        match self.page {
            HOTKEY => self.hotkey.leave(),
            EVERYTHING => self.everything.leave(),
            _ => {}
        }
        self.slide = Some((self.page, by.signum() as f32, Instant::now()));
        self.page = next as usize;
        self.page_at = Instant::now();
        match self.page {
            HOTKEY => self.hotkey.enter(ctx, &self.cfg),
            EVERYTHING => self.everything.enter(ctx),
            PREFS => self.prefs.enter(),
            _ => {}
        }
        // The launcher demonstrates the shortcut on its page, and knows how far the user got.
        ipc::send(ipc::Msg::WelcomePage(self.page));
    }

    fn primary(&mut self, ctx: &egui::Context) {
        match self.page {
            EVERYTHING => {
                if self.everything.on_primary(&mut self.cfg) == Flow::Next {
                    self.go(ctx, 1);
                }
            }
            p if p == welcome::PAGES - 1 => {
                ipc::send(ipc::Msg::WelcomePage(welcome::PAGES));
                self.closing = Some(Instant::now());
            }
            _ => self.go(ctx, 1),
        }
    }

    fn primary_label(&self) -> (String, bool, bool) {
        // (text, enabled, arrow)
        if self.page == EVERYTHING
            && let Some(primary) = self.everything.primary()
        {
            return (primary.label, primary.enabled, primary.arrow);
        }
        match self.page {
            0 => (t("welcome.continue"), true, true),
            p if p == welcome::PAGES - 1 => (t("welcome.start"), true, false),
            _ => (t("welcome.next"), true, true),
        }
    }

    /// One page, inside `rect`. `live` is false for the page sliding away: it is drawn, not used.
    fn draw_page(&mut self, ui: &mut Ui, page: usize, rect: Rect, live: bool, acts: &mut Vec<Act>) -> bool {
        let p = self.palette;
        match page {
            0 => self.page_language(ui, rect, live, acts),
            HOTKEY => self.hotkey.draw(ui, rect, live, &p, &mut self.cfg),
            EVERYTHING => {
                let (animating, skip) = self.everything.draw(ui, rect, live, &p);
                if skip {
                    acts.push(Act::WithoutEverything);
                }
                animating
            }
            PREFS => self.prefs.draw(ui, rect, live, &p, &mut self.cfg),
            TRY => {
                welcome_pages::draw_try(ui, rect, live, &p, self.lang.code(), &self.cfg);
                false
            }
            _ => self.page_done(ui, rect),
        }
    }

    fn page_language(&mut self, ui: &mut Ui, rect: Rect, live: bool, acts: &mut Vec<Act>) -> bool {
        let p = self.palette;
        let painter = ui.painter().clone();
        let intro = self.intro();
        let ready = self.list_ready();
        let icon = self.icon_shown();
        // Until the entrance is over, and while an icon that came late is still fading in.
        let mut animating = self.intro_elapsed() < welcome::INTRO_END || (self.icon_at.is_some() && icon < 1.0);

        // Icon + greeting + title + the rows + hint, centred; the icon starts in the middle.
        const ROW_H: f32 = 46.0;
        const GAP: f32 = 3.0;
        let rows = Lang::ALL.len() as f32;
        let list_h = rows * ROW_H + (rows - 1.0) * GAP;
        // From the top of the icon to the bottom of the greeting's line.
        let head = ICON + ICON_GAP + GREETING_H;
        let block = head + 18.0 + 14.0 + list_h + 12.0 + 16.0;
        let middle = rect.top() + 24.0 + (rect.height() - 24.0) / 2.0;
        let top = middle - block / 2.0;
        let cx = rect.center().x;
        let icon_y = middle + (top + ICON / 2.0 - middle) * intro.rise;
        self.draw_icon(ui, pos2(cx, icon_y), icon);

        let mut gp = painter.clone();
        gp.multiply_opacity(intro.greeting);
        let greeting_y = top + head - GREETING_H / 2.0 + 10.0 * (1.0 - intro.greeting);
        animating |= self.greeting.draw(&gp, pos2(cx, greeting_y), 34.0, p.text);

        let mut pp = painter.clone();
        pp.multiply_opacity(intro.list);
        let y = top + head + 10.0 * (1.0 - intro.list);
        pp.text(pos2(cx, y + 9.0), Align2::CENTER_CENTER, t("welcome.language.title"), FontId::proportional(13.0), p.dim);
        let list_top = y + 18.0 + 14.0;
        for (i, lang) in welcome::language_order(self.system_lang).into_iter().enumerate() {
            let row = Rect::from_min_size(pos2(cx - 190.0, list_top + i as f32 * (ROW_H + GAP)), vec2(380.0, ROW_H));
            let selected = lang == self.lang;
            let mut hover = false;
            if live && ready {
                let resp = ui.interact(row, egui::Id::unique("kitje-welcome").with(("lang", i)), Sense::click());
                hover = resp.hovered();
                if resp.clicked() {
                    acts.push(Act::Language(lang));
                }
            }
            let fill = if selected { p.accent } else if hover { p.hover } else { Color32::TRANSPARENT };
            pp.rect_filled(row, CornerRadius::same(10), fill);
            let fg = if selected { p.on_accent } else { p.text };
            if selected {
                pp.text(pos2(row.left() + 22.0, row.center().y), Align2::CENTER_CENTER, glyph::CHECK, icon_font(13.0), fg);
            }
            let x = row.left() + 42.0;
            let native = native_name(lang);
            if selected {
                pp.text(pos2(x, row.center().y), Align2::LEFT_CENTER, native, bold_font(15.0), fg);
            } else {
                pp.text(pos2(x, row.top() + 15.0), Align2::LEFT_CENTER, native, bold_font(15.0), fg);
                let local = t(&format!("welcome.language.{}", lang.code()));
                pp.text(pos2(x, row.top() + 32.0), Align2::LEFT_CENTER, local, FontId::proportional(12.0), p.dim);
            }
            if lang == self.system_lang {
                let (bg, line, text) = if selected {
                    (style::with_alpha(p.on_accent, 51), style::with_alpha(p.on_accent, 77), p.on_accent)
                } else {
                    (p.key_bg, p.key_line, p.dim)
                };
                chip(&pp, pos2(row.right() - 14.0, row.center().y), &t("welcome.language.system"), bg, line, text);
            }
        }
        let hint_y = list_top + list_h + 12.0 + 8.0;
        pp.text(pos2(cx, hint_y), Align2::CENTER_CENTER, t("welcome.language.hint"), FontId::proportional(12.0), p.dim);
        animating
    }

    /// kitje's icon, ICON points square, centred on `center`; it fades and grows in with `k`.
    /// Nothing while the shell is still loading it. Once grown it sits on whole physical pixels,
    /// so it is not scaled on the GPU (issue #8).
    fn draw_icon(&mut self, ui: &Ui, center: Pos2, k: f32) {
        let ppp = ui.ctx().pixels_per_point();
        let Some(tex) = self.icon(ppp) else { return };
        let mut r = icons::pixel_rect(center, icon_px(ppp), ppp);
        if k < 1.0 {
            r = Rect::from_center_size(r.center(), r.size() * (0.9 + 0.1 * k));
        }
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(tex, r, uv, Color32::WHITE.gamma_multiply(k));
    }

    fn page_done(&mut self, ui: &mut Ui, rect: Rect) -> bool {
        let p = &self.palette;
        let painter = ui.painter();
        let cx = rect.center().x;
        let block = 76.0 + 18.0 + 30.0 + 8.0 + 18.0 + 18.0 + 34.0 + 26.0 + 16.0;
        let top = rect.top() + 24.0 + ((rect.height() - 24.0) - block) / 2.0;
        // A green circle, and a check mark drawn into it.
        let center = pos2(cx, top + 38.0);
        painter.circle(center, 35.0, p.ok.gamma_multiply(0.12), Stroke::new(4.0, p.ok));
        let e = self.page_at.elapsed().as_secs_f32();
        let drawn = ease_out((e - 0.2) / 0.5);
        let o = center - vec2(38.0, 38.0);
        check_mark(painter, [o + vec2(24.0, 39.0), o + vec2(33.0, 48.0), o + vec2(52.0, 28.0)], drawn, Stroke::new(5.0, p.ok));
        let mut y = top + 76.0 + 18.0;
        painter.text(pos2(cx, y + 15.0), Align2::CENTER_CENTER, t("welcome.done.title"), bold_font(22.0), p.text);
        y += 30.0 + 8.0;
        painter.text(pos2(cx, y + 9.0), Align2::CENTER_CENTER, t("welcome.done.intro"), FontId::proportional(13.5), p.dim);
        y += 18.0 + 18.0;
        keycaps(painter, pos2(cx, y + 17.0), &self.cfg.hotkey, &Cap::SMALL, p, CapState::Idle);
        y += 34.0 + 26.0;
        painter.text(pos2(cx, y + 8.0), Align2::CENTER_CENTER, t("welcome.done.tray"), FontId::proportional(12.0), p.dim);
        e < 0.75
    }

    fn footer(&mut self, ui: &mut Ui, rect: Rect, acts: &mut Vec<Act>) -> bool {
        let p = &self.palette;
        let ctx = ui.ctx().clone();
        let mut animating = false;
        // Back (not on the first page).
        if self.page > 0 {
            let r = Rect::from_min_size(pos2(rect.left() + 20.0, rect.center().y - 17.0), vec2(0.0, 34.0));
            if button(ui, r, &t("welcome.back"), Some(ARROW_LEFT), None, Style::Ghost, true, p).clicked() {
                acts.push(Act::Back);
            }
        }
        // Dots: the current page is a long accent capsule, pages done are a paler accent.
        let mut widths = [0.0; welcome::PAGES];
        for (i, w) in widths.iter_mut().enumerate() {
            let target = if i == self.page { 20.0 } else { 6.0 };
            *w = ctx.animate_value_with_time(egui::Id::unique("kitje-welcome").with(("dot", i)), target, 0.25);
            animating |= (*w - target).abs() > 0.1;
        }
        let total: f32 = widths.iter().sum::<f32>() + 6.0 * (welcome::PAGES - 1) as f32;
        let mut x = rect.center().x - total / 2.0;
        for (i, w) in widths.iter().enumerate() {
            let color = if i == self.page {
                p.accent
            } else if i < self.page {
                p.accent.gamma_multiply(0.45)
            } else {
                p.key_line
            };
            let dot = Rect::from_min_size(pos2(x, rect.center().y - 3.0), vec2(*w, 6.0));
            ui.painter().rect_filled(dot, CornerRadius::same(3), color);
            x += w + 6.0;
        }
        // The primary button, right-aligned.
        let (label, enabled, arrow) = self.primary_label();
        let right = pos2(rect.right() - 20.0, rect.center().y);
        if button(ui, Rect::from_min_size(right - vec2(0.0, 17.0), vec2(0.0, 34.0)), &label, None, arrow.then_some(ARROW_RIGHT), Style::Primary, enabled, p)
            .clicked()
        {
            acts.push(Act::Primary);
        }
        animating
    }
}

impl eframe::App for Wizard {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}

impl crate::window_loop::GlassApp for Wizard {
    fn frame(&mut self, ui: &mut Ui) {
        Wizard::frame(self, ui);
    }

    fn glass_colors(&self) -> (Color32, Color32) {
        (self.palette.glass, self.palette.rim)
    }
}

impl Wizard {
    /// One frame, from either event loop (`window_loop`, or eframe's).
    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if style::theme_changed(&mut self.theme_seen) {
            // Windows' colours changed while the wizard is open (issue #56).
            let dark = style::is_dark(&self.cfg);
            if dark != self.dark {
                self.dark = dark;
                self.blur = win::style_window(dark);
                style::set_visuals(&ctx, if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
            }
            self.palette = Palette::new(self.dark, self.blur);
        }
        let full = ui.max_rect();
        crate::glass::paint_backdrop(ui.painter(), full, self.palette.tint, &mut self.grain);
        // No title bar: drag the window by its background.
        let drag = ui.interact(full, egui::Id::unique("kitje-welcome").with("drag"), Sense::drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let mut animating = false;
        if let Some(at) = self.closing {
            let k = at.elapsed().as_secs_f32() / CLOSE;
            if k >= 1.0 {
                ipc::send(ipc::Msg::Show);
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            ui.multiply_opacity(1.0 - ease_out(k));
            animating = true;
        }

        // Page 1's entrance starts once kitje's icon is there (or has taken too long).
        let opened = *self.opened.get_or_insert_with(Instant::now);
        self.icons.poll(&ctx);
        if self.icon_at.is_none() && self.icon(ctx.pixels_per_point()).is_some() {
            self.icon_at = Some(opened.elapsed().as_secs_f32());
        }
        let mut acts = Vec::new();
        if self.closing.is_none() {
            let list_ready = self.list_ready();
            ctx.input_mut(|i| {
                if !self.hotkey.captures_keys() && i.consume_key(Modifiers::NONE, Key::Enter) {
                    acts.push(Act::Primary);
                }
                if self.page == 0 && list_ready {
                    // In the order the list shows them.
                    let order = welcome::language_order(self.system_lang);
                    let at = order.iter().position(|&l| l == self.lang).unwrap_or(0);
                    if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                        acts.push(Act::Language(order[(at + 1).min(order.len() - 1)]));
                    }
                    if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                        acts.push(Act::Language(order[at.saturating_sub(1)]));
                    }
                }
            });
        }

        let content = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - FOOT_H));
        let draw = |me: &mut Self, ui: &mut Ui, page: usize, dx: f32, alpha: f32, live: bool, acts: &mut Vec<Act>| {
            ui.scope_builder(UiBuilder::new().max_rect(content.translate(vec2(dx, 0.0))), |ui| {
                ui.set_clip_rect(content);
                ui.multiply_opacity(alpha);
                let rect = ui.max_rect();
                me.draw_page(ui, page, rect, live, acts)
            })
            .inner
        };
        match self.slide {
            Some((from, dir, at)) => {
                let e = at.elapsed().as_secs_f32();
                if e < SLIDE_OUT {
                    let k = ease_out(e / SLIDE_OUT);
                    let mut ignored = Vec::new();
                    draw(self, ui, from, -SLIDE_DX * dir * k, 1.0 - k, false, &mut ignored);
                }
                let k = ease_out((e - SLIDE_DELAY) / SLIDE_IN);
                draw(self, ui, self.page, SLIDE_DX * dir * (1.0 - k), k, true, &mut acts);
                if e >= SLIDE_DELAY + SLIDE_IN {
                    self.slide = None;
                }
                animating = true;
            }
            None => animating |= draw(self, ui, self.page, 0.0, 1.0, true, &mut acts),
        }
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOT_H), full.max);
        if self.closing.is_none() {
            animating |= self.footer(ui, foot, &mut acts);
        }

        for act in acts {
            match act {
                Act::Language(lang) => self.choose_language(&ctx, lang),
                Act::Primary => {
                    if self.primary_label().1 {
                        self.primary(&ctx);
                    }
                }
                Act::Back => self.go(&ctx, -1),
                Act::WithoutEverything => {
                    self.cfg.use_everything = false;
                    self.save_settings();
                    self.go(&ctx, 1);
                }
            }
        }
        if animating || self.slide.is_some() {
            ctx.request_repaint();
        }
    }
}

/// The language's name in itself.
fn native_name(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "中文（简体）",
        Lang::En => "English",
        Lang::Nl => "Nederlands",
    }
}

/// A small rounded label, right edge at `right_center`.
fn chip(painter: &egui::Painter, right_center: Pos2, text: &str, bg: Color32, line: Color32, fg: Color32) {
    let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(11.0), fg);
    let r = Rect::from_min_size(right_center - vec2(g.size().x + 12.0, 10.0), vec2(g.size().x + 12.0, 20.0));
    painter.rect(r, CornerRadius::same(5), bg, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    painter.galley(r.center() - g.size() / 2.0, g, fg);
}

/// Draws the first `drawn` (0–1) of a polyline with round ends, like a pen stroke.
fn check_mark(painter: &egui::Painter, points: [Pos2; 3], drawn: f32, stroke: Stroke) {
    if drawn <= 0.0 {
        return;
    }
    let lengths = [points[0].distance(points[1]), points[1].distance(points[2])];
    let mut left = drawn.min(1.0) * (lengths[0] + lengths[1]);
    let mut line = vec![points[0]];
    for (i, len) in lengths.iter().enumerate() {
        let step = left.min(*len);
        line.push(points[i] + (points[i + 1] - points[i]) * (step / len));
        left -= step;
        if left <= 0.0 {
            break;
        }
    }
    let r = stroke.width / 2.0;
    for pt in &line {
        painter.circle_filled(*pt, r, stroke.color);
    }
    painter.add(Shape::line(line, stroke));
}

/// Key caps, as in the prototype: a raised key with a thicker bottom edge.
pub(crate) struct Cap {
    height: f32,
    font: f32,
    radius: u8,
    bottom: f32,
    min_width: f32,
    pad: f32,
}

impl Cap {
    pub(crate) const LARGE: Cap = Cap { height: 56.0, font: 22.0, radius: 12, bottom: 4.0, min_width: 60.0, pad: 18.0 };
    pub(crate) const SMALL: Cap = Cap { height: 34.0, font: 14.0, radius: 8, bottom: 3.0, min_width: 40.0, pad: 10.0 };
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CapState {
    Idle,
    /// Held down: sunk 3 px, accent border.
    Down,
    /// Pressed successfully: green border and a soft green glow.
    Ok,
}

/// The keys of `hotkey` ("Alt+Space") as caps with "+" between, centred on `center`.
/// Returns the caps' outline.
pub(crate) fn keycaps(painter: &egui::Painter, center: Pos2, hotkey: &str, cap: &Cap, p: &Palette, state: CapState) -> Rect {
    let keys: Vec<&str> = hotkey.split('+').map(str::trim).filter(|k| !k.is_empty()).collect();
    let galleys: Vec<_> = keys.iter().map(|k| painter.layout_no_wrap(k.to_string(), bold_font(cap.font), p.text)).collect();
    let plus = painter.layout_no_wrap("+".into(), FontId::proportional(cap.font * 0.72), p.dim);
    let widths: Vec<f32> = galleys.iter().map(|g| (g.size().x + 2.0 * cap.pad).max(cap.min_width)).collect();
    let gap = 10.0;
    let total = widths.iter().sum::<f32>() + (keys.len().saturating_sub(1)) as f32 * (plus.size().x + 2.0 * gap);
    let mut x = center.x - total / 2.0;
    let top = center.y - cap.height / 2.0;
    let sink = if state == CapState::Down { 3.0 } else { 0.0 };
    let (line, glow) = match state {
        CapState::Idle => (p.key_line, None),
        CapState::Down => (p.accent, None),
        CapState::Ok => (p.ok, Some(p.ok.gamma_multiply(0.2))),
    };
    let fill = if state == CapState::Down { p.accent.gamma_multiply(0.28) } else { p.key_bg };
    let outline = Rect::from_min_size(pos2(x, top), vec2(total, cap.height));
    for (i, g) in galleys.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, top + sink), vec2(widths[i], cap.height - sink));
        let radius = CornerRadius::same(cap.radius);
        if let Some(glow) = glow {
            painter.rect_stroke(r.expand(2.0), CornerRadius::same(cap.radius + 2), Stroke::new(4.0, glow), egui::StrokeKind::Outside);
        }
        painter.rect(r, radius, fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
        // The thicker bottom edge (1 px when pressed down).
        let bottom = if state == CapState::Down { 1.0 } else { cap.bottom };
        let edge = Rect::from_min_max(pos2(r.left(), r.bottom() - bottom), r.max);
        let mut edge_radius = radius;
        edge_radius.nw = 0;
        edge_radius.ne = 0;
        painter.rect_filled(edge, edge_radius, line);
        painter.galley(r.center() - g.size() / 2.0 - vec2(0.0, bottom / 2.0), g, p.text);
        x += widths[i];
        if i + 1 < keys.len() {
            x += gap;
            painter.galley(pos2(x, center.y - plus.size().y / 2.0), plus.clone(), p.dim);
            x += plus.size().x + gap;
        }
    }
    outline
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Style {
    /// Accent fill, semibold text (white or black, `style::on_accent`).
    Primary,
    /// A normal button.
    Plain,
    /// Only text, until hovered.
    Ghost,
}

fn button_font(style: Style) -> FontId {
    if style == Style::Primary { bold_font(14.0) } else { FontId::proportional(14.0) }
}

/// How wide `button` draws a button with this label and number of icons.
pub(crate) fn button_width(ui: &Ui, label: &str, icons: usize, style: Style) -> f32 {
    let g = ui.painter().layout_no_wrap(label.to_string(), button_font(style), Color32::WHITE);
    g.size().x + 32.0 + 22.0 * icons as f32
}

/// A button 34 px high. `at` gives the height and either the left edge (`at.width()` 0 and a
/// Ghost or Plain button) or, for a Primary button, the right edge (`at.left()`).
pub(crate) fn button(
    ui: &mut Ui,
    at: Rect,
    label: &str,
    before: Option<char>,
    after: Option<char>,
    style: Style,
    enabled: bool,
    p: &Palette,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(label.to_string(), button_font(style), Color32::WHITE);
    let w = button_width(ui, label, before.is_some() as usize + after.is_some() as usize, style);
    let r = if style == Style::Primary {
        Rect::from_min_size(pos2(at.left() - w, at.top()), vec2(w, at.height()))
    } else {
        Rect::from_min_size(at.min, vec2(w, at.height()))
    };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(r, egui::Id::unique("kitje-welcome").with(("button", label)), sense);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let (fill, line, fg) = match style {
        Style::Primary => (
            if hovered { style::mix(p.accent, Color32::WHITE, 0.08) } else { p.accent },
            Color32::TRANSPARENT,
            p.on_accent,
        ),
        Style::Plain => (if hovered { p.hover } else { p.key_bg }, p.key_line, p.text),
        Style::Ghost => (if hovered { p.hover } else { Color32::TRANSPARENT }, Color32::TRANSPARENT, if hovered { p.text } else { p.dim }),
    };
    let mut painter = ui.painter().clone();
    if !enabled {
        painter.multiply_opacity(0.5);
    }
    let r = r.translate(vec2(0.0, if pressed { 1.0 } else { 0.0 }));
    painter.rect(r, CornerRadius::same(10), fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    let mut x = r.left() + 16.0;
    if let Some(c) = before {
        painter.text(pos2(x + 7.0, r.center().y), Align2::CENTER_CENTER, c, icon_font(12.0), fg);
        x += 22.0;
    }
    let text_w = g.size().x;
    painter.galley_with_override_text_color(pos2(x, r.center().y - g.size().y / 2.0), g, fg);
    x += text_w + 8.0;
    if let Some(c) = after {
        painter.text(pos2(x + 7.0, r.center().y), Align2::CENTER_CENTER, c, icon_font(12.0), fg);
    }
    resp
}

/// Start the wizard as its own process.
pub fn open(first_run: bool) {
    crate::welcome_watch::start(if first_run { &["--welcome", "--first-run"] } else { &["--welcome"] });
}

/// `kitje --welcome [--first-run]`
pub fn run_window(first_run: bool) {
    // The interface language from the settings, before the title is used to find or name the window.
    let _ = config::get();
    if !win::acquire_mutex("welcome") {
        win::focus_window_titled(&title());
        return;
    }
    let viewport = egui::ViewportBuilder::default()
        .with_title(title())
        .with_app_id("kitje-welcome")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_inner_size([WIDTH, HEIGHT]);
    // The launcher's renderer and glass (#35), with the same fallback to eframe's OpenGL.
    if crate::window_loop::wanted() {
        use crate::window_loop::{self, Error, Show};
        match window_loop::run("welcome window", viewport.clone(), Show::CentredAfterFirstFrame, move |ctx, hwnd| Wizard::new(ctx, Some(hwnd), first_run)) {
            Ok(()) => return,
            Err(Error::Fatal(e)) => {
                crate::trace(&format!("welcome window: {e}"));
                return;
            }
            Err(Error::Unavailable(e)) => crate::trace(&format!("Direct3D composition unavailable ({e}); using OpenGL")),
        }
    }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, centered: true, ..Default::default() };
    let _ = eframe::run_native("kitje-welcome", options, Box::new(move |cc| Ok(Box::new(Wizard::from_eframe(cc, first_run)))));
}
