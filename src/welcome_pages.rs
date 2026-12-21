//! Pages 2–5 of the welcome wizard: the shortcut, Everything, preferences and "try it". Each
//! page keeps its own state; `welcome_ui` owns the window, the footer and turning pages.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, Event, FontId, Key, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::app::Palette;
use crate::config::{self, Config};
use crate::i18n::{t, tf};
use crate::install::{self, Stage};
use crate::item::glyph;
use crate::style::{bold_font, code_font, ease_out, icon_font};
use crate::troubleshoot::{self, Fix, Line, Status};
use crate::welcome_ui::{Cap, CapState, Style, button, button_width, keycaps};
use crate::{ipc, settings_ui, tray, welcome, win};

const DANGER: Color32 = Color32::from_rgb(230, 80, 70);
/// Everything's own colour, behind the magnifier.
const EVERYTHING_ORANGE: Color32 = Color32::from_rgb(255, 140, 26);

/// The footer's main button when a page wants something other than "Next".
pub(crate) struct Primary {
    pub label: String,
    pub enabled: bool,
    pub arrow: bool,
}

/// What the main button did on a page.
#[derive(PartialEq)]
pub(crate) enum Flow {
    Stay,
    Next,
}

/// Save the settings now, and have the running launcher pick them up.
pub(crate) fn save(cfg: &Config) {
    let _ = config::save(cfg);
    ipc::send(ipc::Msg::Reload);
}

// ---------------------------------------------------------------------------------------------
// Small drawing helpers

fn title(painter: &Painter, center_top: Pos2, text: &str, p: &Palette) -> f32 {
    painter.text(center_top + vec2(0.0, 14.0), Align2::CENTER_CENTER, text, bold_font(22.0), p.text);
    28.0
}

/// Centred, wrapped text. Returns its height.
fn paragraph(painter: &Painter, center_top: Pos2, text: &str, width: f32, size: f32, color: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), FontId::proportional(size), color, width);
    job.halign = Align::Center;
    job.wrap.max_width = width;
    let galley = painter.layout_job(job);
    let h = galley.size().y;
    painter.galley(center_top, galley, color);
    h
}

/// A rounded label in `color` on a pale `color`, with an optional icon in front.
fn status_chip(painter: &Painter, center: Pos2, icon: Option<char>, text: &str, color: Color32) -> Rect {
    let g = painter.layout_no_wrap(text.to_string(), bold_font(12.5), color);
    let icon_w = if icon.is_some() { 18.0 } else { 0.0 };
    let r = Rect::from_center_size(center, vec2(g.size().x + 20.0 + icon_w, 24.0));
    painter.rect_filled(r, CornerRadius::same(12), color.gamma_multiply(0.15));
    if let Some(c) = icon {
        painter.text(pos2(r.left() + 16.0, center.y), Align2::CENTER_CENTER, c, icon_font(11.0), color);
    }
    painter.galley(pos2(r.left() + 10.0 + icon_w, center.y - g.size().y / 2.0), g, color);
    r
}

/// Buttons side by side, centred on `center`. Returns the index of the one clicked.
fn button_row(ui: &mut Ui, center: Pos2, buttons: &[(String, Option<char>, Style)], p: &Palette) -> Option<usize> {
    const GAP: f32 = 8.0;
    let widths: Vec<f32> = buttons.iter().map(|(l, icon, style)| button_width(ui, l, icon.is_some() as usize, *style)).collect();
    let total = widths.iter().sum::<f32>() + GAP * (buttons.len().saturating_sub(1)) as f32;
    let mut x = center.x - total / 2.0;
    let mut clicked = None;
    for (i, (label, icon, style)) in buttons.iter().enumerate() {
        let at = Rect::from_min_size(pos2(x, center.y - 17.0), vec2(0.0, 34.0));
        if button(ui, at, label, *icon, None, *style, true, p).clicked() {
            clicked = Some(i);
        }
        x += widths[i] + GAP;
    }
    clicked
}

/// An on/off switch, 40×22, right edge at `right_center`. `on` animates from 0 to 1.
fn switch(painter: &Painter, right_center: Pos2, on: f32, p: &Palette) {
    let track = Rect::from_min_size(right_center - vec2(40.0, 11.0), vec2(40.0, 22.0));
    let fill = crate::style::mix(p.key_line, p.accent, on);
    painter.rect_filled(track, CornerRadius::same(11), fill);
    let knob = crate::style::mix(Color32::WHITE, p.on_accent, on);
    painter.circle_filled(pos2(track.left() + 11.0 + 18.0 * on, track.center().y), 8.0, knob);
}

/// An arc of the 104 px ring, from `start` turns, `length` turns long (0–1), clockwise from the top.
fn arc(painter: &Painter, center: Pos2, radius: f32, start: f32, length: f32, stroke: Stroke) {
    let steps = (length * 64.0).ceil().max(2.0) as usize;
    let points: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = (start + length * i as f32 / steps as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            center + vec2(a.cos(), a.sin()) * radius
        })
        .collect();
    painter.add(egui::Shape::line(points, stroke));
}

// ---------------------------------------------------------------------------------------------
// Page 2: the shortcut

#[derive(Debug, Clone, Copy, PartialEq)]
enum HotkeyState {
    Checking,
    Free,
    /// Another program has it; `powertoys`: PowerToys Run, by the look of it.
    Taken { powertoys: bool },
    /// The settings hold something that is not a shortcut.
    Invalid,
}

pub(crate) struct HotkeyPage {
    state: HotkeyState,
    answer: Option<Receiver<HotkeyState>>,
    recording: bool,
    record_error: Option<String>,
    /// The shortcut is held down right now.
    held: bool,
    /// When the user last pressed it successfully.
    tried_at: Option<Instant>,
}

impl HotkeyPage {
    pub fn new() -> Self {
        Self { state: HotkeyState::Checking, answer: None, recording: false, record_error: None, held: false, tried_at: None }
    }

    /// The page comes into view: look at the shortcut again.
    pub fn enter(&mut self, ctx: &egui::Context, cfg: &Config) {
        self.check(ctx, &cfg.hotkey);
    }

    pub fn leave(&mut self) {
        self.recording = false;
        self.held = false;
    }

    /// Typing a new shortcut: the window's own keys (Enter) wait.
    pub fn captures_keys(&self) -> bool {
        self.recording
    }

    /// Ask the launcher, which owns the shortcut, whether it could register it.
    fn check(&mut self, ctx: &egui::Context, hotkey: &str) {
        if tray::parse_hotkey(hotkey).is_none() {
            self.state = HotkeyState::Invalid;
            return;
        }
        self.state = HotkeyState::Checking;
        let (tx, rx) = channel();
        self.answer = Some(rx);
        let (ctx, hotkey) = (ctx.clone(), hotkey.to_string());
        std::thread::spawn(move || {
            let state = match ipc::hotkey_works() {
                Some(false) => {
                    let alt_space = hotkey.replace(' ', "").eq_ignore_ascii_case("alt+space");
                    HotkeyState::Taken { powertoys: alt_space && welcome::powertoys_run_active() }
                }
                _ => HotkeyState::Free,
            };
            let _ = tx.send(state);
            ctx.request_repaint();
        });
    }

    fn record(&mut self, ui: &Ui, cfg: &mut Config) {
        let captured = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key { key, pressed: true, modifiers, .. } if !settings_ui::is_modifier_key(*key) => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = captured else { return };
        if key == Key::Escape && !mods.any() {
            self.recording = false;
        } else if let Some(text) = settings_ui::hotkey_text(key, mods) {
            let modifier = mods.ctrl || mods.alt || settings_ui::win_key_down() || settings_ui::is_function_key(key);
            if tray::parse_hotkey(&text).is_some() && modifier {
                cfg.hotkey = text;
                let _ = config::save(cfg);
                self.recording = false;
                self.record_error = None;
                self.tried_at = None;
                // The launcher applies the settings before it answers.
                self.check(ui.ctx(), &cfg.hotkey.clone());
            } else {
                self.record_error = Some(t("settings.general.hotkey_needs_modifier"));
            }
        }
    }

    /// While the page shows: notice the shortcut being pressed. The launcher, which receives
    /// it, shows itself as a demonstration (`welcome_watch`).
    fn watch_keys(&mut self, ui: &Ui, hotkey: &str) {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let Some(groups) = welcome::hotkey_keys(hotkey) else { return };
        let down = groups.iter().all(|g| g.iter().any(|&vk| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0));
        if down && !self.held {
            self.tried_at = Some(Instant::now());
        }
        self.held = down;
        ui.ctx().request_repaint_after(Duration::from_millis(30));
    }

    pub fn draw(&mut self, ui: &mut Ui, rect: Rect, live: bool, p: &Palette, cfg: &mut Config) -> bool {
        if let Some(state) = self.answer.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.state = state;
            self.answer = None;
        }
        if live && self.recording {
            self.record(ui, cfg);
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else if live && self.state == HotkeyState::Free {
            self.watch_keys(ui, &cfg.hotkey);
        }
        let painter = ui.painter().clone();
        let cx = rect.center().x;
        let mut animating = false;
        // Title 18, 22, caps 56, 26, status 104.
        let top = rect.top() + 12.0 + (rect.height() - 226.0) / 2.0;
        painter.text(pos2(cx, top + 9.0), Align2::CENTER_CENTER, t("welcome.hotkey.title"), FontId::proportional(13.0), p.dim);
        let caps_center = pos2(cx, top + 18.0 + 22.0 + 28.0);
        let cap_state = if self.recording {
            CapState::Idle
        } else if self.held {
            CapState::Down
        } else if self.tried_at.is_some() && self.state == HotkeyState::Free {
            CapState::Ok
        } else {
            CapState::Idle
        };
        let outline = keycaps(&painter, caps_center, &cfg.hotkey, &Cap::LARGE, p, cap_state);
        // A green ring spreads out from the caps after a successful press.
        if let Some(at) = self.tried_at {
            let k = at.elapsed().as_secs_f32() / 0.65;
            if k < 1.0 {
                let r = outline.expand(4.0 + 22.0 * ease_out(k));
                painter.rect_stroke(r, CornerRadius::same(16), Stroke::new(2.0, p.ok.gamma_multiply(1.0 - k)), egui::StrokeKind::Outside);
                animating = true;
            }
        }

        let mut y = outline.bottom() + 26.0;
        if self.recording {
            status_chip(&painter, pos2(cx, y + 12.0), None, &t("welcome.hotkey.recording"), p.accent);
            y += 24.0 + 10.0;
            painter.text(pos2(cx, y + 8.0), Align2::CENTER_CENTER, t("welcome.hotkey.recording_esc"), FontId::proportional(12.0), p.dim);
            if let Some(err) = &self.record_error {
                painter.text(pos2(cx, y + 30.0), Align2::CENTER_CENTER, err, FontId::proportional(12.5), p.warn);
            }
            return animating;
        }
        let change = (t("welcome.hotkey.change"), None, Style::Ghost);
        match self.state {
            HotkeyState::Checking => {
                painter.text(pos2(cx, y + 12.0), Align2::CENTER_CENTER, t("welcome.checking"), FontId::proportional(13.0), p.dim);
            }
            HotkeyState::Invalid => {
                status_chip(&painter, pos2(cx, y + 12.0), Some(glyph::WARNING), &t("welcome.hotkey.invalid"), DANGER);
                if live && button_row(ui, pos2(cx, y + 24.0 + 14.0 + 17.0), &[change], p).is_some() {
                    self.recording = true;
                }
            }
            HotkeyState::Taken { powertoys } => {
                let label = if powertoys { tf("welcome.hotkey.taken_by", &[("app", "PowerToys Run")]) } else { t("welcome.hotkey.taken") };
                status_chip(&painter, pos2(cx, y + 12.0), Some(glyph::WARNING), &label, p.warn);
                y += 24.0 + 10.0;
                let help = if powertoys { t("welcome.hotkey.taken_help_powertoys") } else { t("welcome.hotkey.taken_help") };
                y += paragraph(&painter, pos2(cx, y), &help, 420.0, 13.0, p.dim) + 12.0;
                let retry = (t("welcome.hotkey.retry"), Some(glyph::RELOAD), Style::Plain);
                if live {
                    match button_row(ui, pos2(cx, y + 17.0), &[retry, change], p) {
                        Some(0) => self.check(&ui.ctx().clone(), &cfg.hotkey.clone()),
                        Some(_) => self.recording = true,
                        None => {}
                    }
                }
            }
            HotkeyState::Free => {
                if self.tried_at.is_some() {
                    status_chip(&painter, pos2(cx, y + 12.0), Some(glyph::CHECK), &t("welcome.hotkey.tried"), p.ok);
                    if live && button_row(ui, pos2(cx, y + 24.0 + 10.0 + 17.0), &[change], p).is_some() {
                        self.recording = true;
                    }
                } else {
                    status_chip(&painter, pos2(cx, y + 12.0), Some(glyph::CHECK), &t("welcome.hotkey.free"), p.ok);
                    let hint = format!("{} ↑", t("welcome.hotkey.try"));
                    painter.text(pos2(cx, y + 24.0 + 18.0), Align2::CENTER_CENTER, hint, FontId::proportional(13.5), p.dim);
                    if live && button_row(ui, pos2(cx, y + 24.0 + 36.0 + 17.0), &[change], p).is_some() {
                        self.recording = true;
                    }
                }
            }
        }
        if self.recording {
            self.record_error = None;
        }
        animating || self.answer.is_some()
    }
}

// ---------------------------------------------------------------------------------------------
// Page 3: Everything

enum Job {
    Install,
    Fix(Fix),
}

enum Report {
    Lines(Vec<Line>),
    Winget(bool),
    Stage(Stage),
    Idle,
}

/// What the page shows, from the troubleshooter's checks.
#[derive(Debug, Clone, Copy, PartialEq)]
enum EverythingState {
    Checking,
    Ready,
    /// Works, still building its index.
    Indexing,
    Missing,
    /// 1.5 alpha or Lite: kitje needs 1.4. The note says which.
    WrongEdition(&'static str),
    /// Installed but not running or not answering; the fix says what to do.
    Problem(Fix, &'static str),
}

pub(crate) struct EverythingPage {
    lines: Option<Vec<Line>>,
    winget: bool,
    stage: Option<Stage>,
    busy: bool,
    jobs: Option<Sender<Job>>,
    reports: Option<Receiver<Report>>,
    /// The page is in view: the worker looks again every second and a half.
    active: Arc<AtomicBool>,
    ready_at: Option<Instant>,
}

impl EverythingPage {
    pub fn new() -> Self {
        Self {
            lines: None,
            winget: false,
            stage: None,
            busy: false,
            jobs: None,
            reports: None,
            active: Arc::new(AtomicBool::new(false)),
            ready_at: None,
        }
    }

    /// The same checks and fixes as the Everything troubleshooter, on a thread of their own.
    pub fn enter(&mut self, ctx: &egui::Context) {
        self.active.store(true, Ordering::Relaxed);
        if self.jobs.is_some() {
            return;
        }
        let (job_tx, job_rx) = channel::<Job>();
        let (tx, rx) = channel::<Report>();
        self.jobs = Some(job_tx);
        self.reports = Some(rx);
        let (ctx, active) = (ctx.clone(), self.active.clone());
        std::thread::spawn(move || {
            let send = |r: Report| {
                let ok = tx.send(r).is_ok();
                ctx.request_repaint();
                ok
            };
            send(Report::Lines(troubleshoot::diagnose(&troubleshoot::gather())));
            send(Report::Winget(install::winget_available()));
            loop {
                match job_rx.recv_timeout(Duration::from_millis(1500)) {
                    Ok(Job::Install) => {
                        let _ = install::install_everything(|stage| {
                            send(Report::Stage(stage));
                        });
                        std::thread::sleep(Duration::from_millis(1200));
                        send(Report::Idle);
                    }
                    Ok(Job::Fix(fix)) => {
                        match fix {
                            Fix::Restart => {
                                troubleshoot::restart();
                            }
                            _ => {
                                troubleshoot::start();
                            }
                        }
                        std::thread::sleep(Duration::from_millis(1200));
                        send(Report::Idle);
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !active.load(Ordering::Relaxed) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
                if !send(Report::Lines(troubleshoot::diagnose(&troubleshoot::gather()))) {
                    return;
                }
            }
        });
    }

    pub fn leave(&mut self) {
        self.active.store(false, Ordering::Relaxed);
    }

    fn receive(&mut self) {
        while let Some(r) = self.reports.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match r {
                Report::Lines(lines) => self.lines = Some(lines),
                Report::Winget(w) => self.winget = w,
                Report::Stage(s) => self.stage = Some(s),
                Report::Idle => {
                    self.busy = false;
                    if self.stage == Some(Stage::Done) {
                        self.stage = None;
                    }
                }
            }
        }
        let ready = self.state() == EverythingState::Ready;
        if ready && self.ready_at.is_none() {
            self.ready_at = Some(Instant::now());
        } else if !ready {
            self.ready_at = None;
        }
    }

    fn state(&self) -> EverythingState {
        let Some(lines) = &self.lines else { return EverythingState::Checking };
        let Some(line) = lines.iter().find(|l| l.status != Status::Ok) else { return EverythingState::Ready };
        match (line.status, line.check, line.fix) {
            (Status::Waiting, ..) => EverythingState::Indexing,
            (_, troubleshoot::Check::Installed, _) => EverythingState::Missing,
            (_, troubleshoot::Check::Version, _) => EverythingState::WrongEdition(line.note.unwrap_or("troubleshoot.alpha")),
            (_, _, Some(fix)) => EverythingState::Problem(fix, line.note.unwrap_or("welcome.everything.problem")),
            _ => EverythingState::Indexing,
        }
    }

    fn failed(&self) -> bool {
        matches!(self.stage, Some(Stage::Failed(_)))
    }

    pub fn primary(&self) -> Option<Primary> {
        if self.busy {
            let label = self.stage.as_ref().map(|s| t(s.text_key())).unwrap_or_else(|| t("welcome.checking"));
            return Some(Primary { label, enabled: false, arrow: false });
        }
        let label = match self.state() {
            EverythingState::Missing | EverythingState::WrongEdition(_) if self.failed() || !self.winget => t("welcome.everything.download_page"),
            EverythingState::Missing => t("welcome.everything.install"),
            EverythingState::WrongEdition(_) => t("welcome.everything.use14"),
            EverythingState::Problem(fix, _) => t(fix.label_key()),
            _ => return None,
        };
        Some(Primary { label, enabled: true, arrow: false })
    }

    pub fn on_primary(&mut self, cfg: &mut Config) -> Flow {
        if self.busy {
            return Flow::Stay;
        }
        let job = match self.state() {
            EverythingState::Missing | EverythingState::WrongEdition(_) if self.failed() || !self.winget => {
                win::open(troubleshoot::DOWNLOAD_URL);
                return Flow::Stay;
            }
            EverythingState::Missing | EverythingState::WrongEdition(_) => {
                self.stage = Some(Stage::Preparing);
                Job::Install
            }
            EverythingState::Problem(fix, _) => Job::Fix(fix),
            _ => return Flow::Next,
        };
        // Getting Everything means using it, even after choosing to go without.
        if !cfg.use_everything {
            cfg.use_everything = true;
            save(cfg);
        }
        if let Some(jobs) = &self.jobs {
            self.busy = jobs.send(job).is_ok();
        }
        Flow::Stay
    }

    /// The 104 px ring around Everything's icon: the download's progress, a spinning arc while
    /// waiting, green when done, red when the install failed.
    fn ring(&self, painter: &Painter, center: Pos2, p: &Palette, time: f32) -> bool {
        painter.circle_stroke(center, 46.0, Stroke::new(4.0, p.key_line));
        let ready = self.state() == EverythingState::Ready;
        let mut animating = false;
        match &self.stage {
            Some(Stage::Failed(_)) => {
                painter.circle_stroke(center, 46.0, Stroke::new(4.0, DANGER));
            }
            Some(Stage::Downloading(Some(pct))) => arc(painter, center, 46.0, 0.0, *pct as f32 / 100.0, Stroke::new(4.0, p.accent)),
            Some(Stage::Done) => {
                painter.circle_stroke(center, 46.0, Stroke::new(4.0, p.ok));
            }
            Some(_) => {
                arc(painter, center, 46.0, time / 1.1, 0.27, Stroke::new(4.0, p.accent));
                animating = true;
            }
            None if ready => {
                let k = self.ready_at.map(|at| ease_out(at.elapsed().as_secs_f32() / 0.5)).unwrap_or(1.0);
                arc(painter, center, 46.0, 0.0, k, Stroke::new(4.0, p.ok));
                animating = k < 1.0;
            }
            None => {}
        }
        let tile = Rect::from_center_size(center, vec2(64.0, 64.0));
        painter.rect_filled(tile, CornerRadius::same(16), EVERYTHING_ORANGE);
        painter.text(center, Align2::CENTER_CENTER, glyph::SEARCH, icon_font(30.0), Color32::WHITE);
        if ready {
            let badge = center + vec2(30.0, 30.0);
            painter.circle(badge, 13.0, p.ok, Stroke::new(3.0, p.tint.to_opaque()));
            painter.text(badge, Align2::CENTER_CENTER, glyph::CHECK, icon_font(12.0), Color32::WHITE);
        }
        animating
    }

    /// Returns (still animating, the user chose to go without Everything).
    pub fn draw(&mut self, ui: &mut Ui, rect: Rect, live: bool, p: &Palette) -> (bool, bool) {
        self.receive();
        let painter = ui.painter().clone();
        let cx = rect.center().x;
        // Ring 104, 16, title 28, 8, intro ~40, 16, status 24, 10, button 34.
        let top = rect.top() + 12.0 + (rect.height() - 280.0) / 2.0;
        let time = ui.input(|i| i.time) as f32;
        let mut animating = self.ring(&painter, pos2(cx, top + 52.0), p, time);
        let mut y = top + 104.0 + 16.0;
        y += title(&painter, pos2(cx, y), &t("welcome.everything.title"), p) + 8.0;
        y += paragraph(&painter, pos2(cx, y), &t("welcome.everything.intro"), 400.0, 13.5, p.dim) + 16.0;
        let at = pos2(cx, y + 12.0);
        match (&self.stage, self.state()) {
            (Some(Stage::WaitingForUac), _) => {
                status_chip(&painter, at, Some(glyph::SHIELD), &t("install.uac"), p.warn);
            }
            (Some(stage @ Stage::Failed(_)), _) => {
                status_chip(&painter, at, None, &t(stage.text_key()), DANGER);
            }
            (Some(Stage::Downloading(Some(pct))), _) => {
                painter.text(at, Align2::CENTER_CENTER, format!("{} {pct}%", t("install.downloading")), FontId::proportional(13.5), p.dim);
            }
            (Some(stage), _) if stage != &Stage::Done => {
                painter.text(at, Align2::CENTER_CENTER, t(stage.text_key()), FontId::proportional(13.5), p.dim);
            }
            (_, EverythingState::Checking) => {
                painter.text(at, Align2::CENTER_CENTER, t("welcome.checking"), FontId::proportional(13.5), p.dim);
            }
            (_, EverythingState::Ready) => {
                status_chip(&painter, at, Some(glyph::CHECK), &t("welcome.everything.ready"), p.ok);
            }
            (_, EverythingState::Indexing) => {
                status_chip(&painter, at, None, &t("troubleshoot.indexing"), p.accent);
            }
            (_, EverythingState::Missing) => {
                status_chip(&painter, at, None, &t("welcome.everything.missing"), DANGER);
            }
            (_, EverythingState::WrongEdition(note)) => {
                let text = if note == "troubleshoot.alpha" { t("welcome.everything.alpha") } else { t(note) };
                status_chip(&painter, at, Some(glyph::WARNING), &text, p.warn);
            }
            (_, EverythingState::Problem(_, note)) => {
                status_chip(&painter, at, Some(glyph::WARNING), &t(note), p.warn);
            }
        }
        if self.busy {
            animating = true;
        }
        // Going without Everything, while it does not work yet.
        let mut skip = false;
        let state = self.state();
        if live && !self.busy && !matches!(state, EverythingState::Ready | EverythingState::Indexing | EverythingState::Checking) {
            skip = button_row(ui, pos2(cx, y + 24.0 + 10.0 + 17.0), &[(t("welcome.everything.skip"), None, Style::Ghost)], p).is_some();
        }
        (animating, skip)
    }
}

// ---------------------------------------------------------------------------------------------
// Page 4: preferences

pub(crate) struct PrefsPage {
    autostart: bool,
}

impl PrefsPage {
    pub fn new() -> Self {
        Self { autostart: win::autostart_enabled() }
    }

    /// The page comes into view: show the start-up entry as it is now (the installer may have
    /// set it; the portable version has none).
    pub fn enter(&mut self) {
        self.autostart = win::autostart_enabled();
    }

    pub fn draw(&mut self, ui: &mut Ui, rect: Rect, live: bool, p: &Palette, cfg: &mut Config) -> bool {
        let painter = ui.painter().clone();
        let cx = rect.center().x;
        const WIDTH: f32 = 460.0;
        const TEXT_W: f32 = WIDTH - 16.0 - 32.0 - 12.0 - 12.0 - 40.0 - 16.0;
        let prefix = cfg.dictionary_prefix.trim().to_string();
        let rows: [(char, Color32, String, String, bool); 3] = [
            (glyph::POWER, p.accent, t("welcome.prefs.autostart"), t("welcome.prefs.autostart_desc"), self.autostart),
            (glyph::BOOK, Color32::from_rgb(175, 82, 222), t("welcome.prefs.dictionary"), tf("welcome.prefs.dictionary_desc", &[("prefix", &prefix)]), cfg.dictionary),
            (glyph::MONEY, Color32::from_rgb(48, 176, 82), t("welcome.prefs.currency"), t("welcome.prefs.currency_desc"), cfg.currency),
        ];
        let descs: Vec<_> = rows
            .iter()
            .map(|r| painter.layout(r.3.clone(), FontId::proportional(12.5), p.dim, TEXT_W))
            .collect();
        let heights: Vec<f32> = descs.iter().map(|d| (14.0 + 18.0 + 2.0 + d.size().y + 14.0).max(60.0)).collect();
        let group_h: f32 = heights.iter().sum();
        let block = 28.0 + 6.0 + 18.0 + 20.0 + group_h;
        let top = rect.top() + 12.0 + (rect.height() - block) / 2.0;
        let mut y = top + title(&painter, pos2(cx, top), &t("welcome.prefs.title"), p) + 6.0;
        painter.text(pos2(cx, y + 9.0), Align2::CENTER_CENTER, t("welcome.prefs.intro"), FontId::proportional(13.5), p.dim);
        y += 18.0 + 20.0;
        let group = Rect::from_min_size(pos2(cx - WIDTH / 2.0, y), vec2(WIDTH, group_h));
        painter.rect(group, CornerRadius::same(12), p.key_bg, Stroke::new(1.0, p.key_line), egui::StrokeKind::Inside);
        let mut toggled = None;
        for (i, (row, desc)) in rows.iter().zip(descs).enumerate() {
            let r = Rect::from_min_size(pos2(group.left(), y), vec2(WIDTH, heights[i]));
            if i > 0 {
                painter.line_segment([pos2(r.left() + 16.0, r.top()), pos2(r.right() - 16.0, r.top())], Stroke::new(1.0, p.key_line));
            }
            if live {
                let resp = ui.interact(r, egui::Id::unique(("kitje-welcome-pref-row", i)), Sense::click());
                if resp.hovered() {
                    painter.rect_filled(r.shrink(1.0), CornerRadius::same(11), p.hover);
                }
                if resp.clicked() {
                    toggled = Some(i);
                }
            }
            let tile = Rect::from_min_size(pos2(r.left() + 16.0, r.center().y - 16.0), vec2(32.0, 32.0));
            painter.rect_filled(tile, CornerRadius::same(8), row.1);
            let glyph_color = if row.1 == p.accent { p.on_accent } else { Color32::WHITE };
            painter.text(tile.center(), Align2::CENTER_CENTER, row.0, icon_font(15.0), glyph_color);
            let x = tile.right() + 12.0;
            let text_top = r.center().y - (18.0 + 2.0 + desc.size().y) / 2.0;
            painter.text(pos2(x, text_top + 9.0), Align2::LEFT_CENTER, &row.2, FontId::proportional(14.0), p.text);
            painter.galley(pos2(x, text_top + 20.0), desc, p.dim);
            let on = ui.ctx().animate_bool_with_time(egui::Id::unique(("kitje-welcome-pref", i)), row.4, 0.15);
            switch(&painter, pos2(r.right() - 16.0, r.center().y), on, p);
            y += heights[i];
        }
        match toggled {
            Some(0) => {
                self.autostart = !self.autostart;
                win::set_autostart(self.autostart);
                // The tray menu's check mark.
                ipc::send(ipc::Msg::Reload);
            }
            Some(1) => {
                cfg.dictionary = !cfg.dictionary;
                save(cfg);
            }
            Some(_) => {
                cfg.currency = !cfg.currency;
                save(cfg);
            }
            None => {}
        }
        toggled.is_some()
    }
}

// ---------------------------------------------------------------------------------------------
// Page 5: try it

/// Four example cards; a click opens the launcher with the example typed in.
pub(crate) fn draw_try(ui: &mut Ui, rect: Rect, live: bool, p: &Palette, lang: &str, cfg: &Config) {
    let painter = ui.painter().clone();
    let cx = rect.center().x;
    const WIDTH: f32 = 440.0;
    const GAP: f32 = 10.0;
    const CARD_H: f32 = 74.0;
    let block = 28.0 + 8.0 + 18.0 + 18.0 + 2.0 * CARD_H + GAP;
    let top = rect.top() + 12.0 + (rect.height() - block) / 2.0;
    let mut y = top + title(&painter, pos2(cx, top), &t("welcome.try.title"), p) + 8.0;
    painter.text(pos2(cx, y + 9.0), Align2::CENTER_CENTER, t("welcome.try.intro"), FontId::proportional(13.5), p.dim);
    y += 18.0 + 18.0;
    let card_w = (WIDTH - GAP) / 2.0;
    for (i, ex) in welcome::examples(lang, cfg).into_iter().enumerate() {
        let (col, row) = ((i % 2) as f32, (i / 2) as f32);
        let r = Rect::from_min_size(pos2(cx - WIDTH / 2.0 + col * (card_w + GAP), y + row * (CARD_H + GAP)), vec2(card_w, CARD_H));
        let mut hover = false;
        if live {
            let resp = ui.interact(r, egui::Id::unique(("kitje-welcome-example", i)), Sense::click());
            hover = resp.hovered();
            if resp.clicked() {
                ipc::show_query(&ex.input);
            }
        }
        let fill = if hover { p.hover } else { p.key_bg };
        let line = if hover { p.accent.gamma_multiply(0.6) } else { p.key_line };
        painter.rect(r, CornerRadius::same(12), fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
        painter.text(pos2(r.left() + 16.0, r.top() + 26.0), Align2::LEFT_CENTER, &ex.input, code_font(16.0), p.text);
        painter.text(pos2(r.left() + 16.0, r.top() + 52.0), Align2::LEFT_CENTER, t(ex.label), FontId::proportional(12.5), p.dim);
    }
}
