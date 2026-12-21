//! The Everything troubleshooter: `kitje --everything`, a small window of its own (like the
//! settings window) that runs the checks in `troubleshoot` and offers a fix for each problem.
//! It looks again every second, so a fix shows up by itself.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use eframe::egui::{self, Align, Color32, Layout, Margin, RichText, Ui};

use crate::chrome::{self, Chrome, ChromeColors};
use crate::i18n::t;
use crate::install::{self, Stage};
use crate::item::glyph;
use crate::settings_ui::{Colors, apply_style, card, separator};
use crate::style::icon_font;
use crate::troubleshoot::{self, Facts, Fix, Line, Status};
use crate::{config, style, win};

pub fn title() -> String {
    t("troubleshoot.title")
}

/// What a button in the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Fix(Fix),
    /// Install Everything 1.4 with winget.
    Install,
    OpenDownloadPage,
}

enum Msg {
    Facts(Facts),
    Winget(bool),
    Stage(Stage),
    Idle,
}

struct Troubleshooter {
    colors: Colors,
    /// `style::theme_generation` when the colours were made.
    theme_seen: u64,
    facts: Option<Facts>,
    lines: Vec<Line>,
    winget: bool,
    /// The last install stage, while installing and after a failure.
    stage: Option<Stage>,
    /// Something is running; buttons wait.
    busy: bool,
    jobs: Sender<Action>,
    results: Receiver<Msg>,
    dark: bool,
    /// kitje's own title bar, from kitje's own loop (#59); the system's otherwise.
    chrome: Option<Chrome>,
}

impl Troubleshooter {
    fn from_eframe(cc: &eframe::CreationContext<'_>) -> Self {
        Self::new(&cc.egui_ctx, None)
    }

    /// `hwnd`: the window, when kitje's own loop made it without a title bar.
    fn new(ctx: &egui::Context, hwnd: Option<isize>) -> Self {
        style::install_fonts(ctx);
        style::follow_system(ctx);
        let theme_seen = style::theme_generation();
        let dark = style::is_dark(&config::get());
        let chrome = hwnd.map(|hwnd| {
            win::init(hwnd, ctx.clone());
            win::style_window(dark);
            Chrome::install(hwnd, ctx, false, true)
        });
        let colors = Colors::new(dark);
        apply_style(ctx, dark, &colors);
        // One worker owns the SDK: it looks again every second, and runs what is clicked.
        let (jobs, job_rx) = channel::<Action>();
        let (tx, results) = channel();
        let worker_ctx = ctx.clone();
        std::thread::spawn(move || {
            let ctx = worker_ctx;
            let send = |m: Msg| {
                let ok = tx.send(m).is_ok();
                ctx.request_repaint();
                ok
            };
            send(Msg::Facts(troubleshoot::gather()));
            send(Msg::Winget(install::winget_available()));
            loop {
                match job_rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(action) => {
                        run(action, &|stage| {
                            send(Msg::Stage(stage));
                        });
                        send(Msg::Idle);
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
                if !send(Msg::Facts(troubleshoot::gather())) {
                    return;
                }
            }
        });
        Self { colors, theme_seen, facts: None, lines: Vec::new(), winget: false, stage: None, busy: false, jobs, results, dark, chrome }
    }

    /// The buttons for a check's fix. Getting Everything means installing it when winget is
    /// there, with the download page as the other way; after a failed install, only the
    /// download page.
    fn actions(&self, fix: Fix) -> Vec<Action> {
        match fix {
            Fix::Download | Fix::Use14 if self.winget && !matches!(self.stage, Some(Stage::Failed(_))) => vec![Action::Install, Action::OpenDownloadPage],
            Fix::Download | Fix::Use14 => vec![Action::OpenDownloadPage],
            fix => vec![Action::Fix(fix)],
        }
    }
}

fn run(action: Action, on_stage: &dyn Fn(Stage)) {
    match action {
        Action::Fix(Fix::Start) => {
            troubleshoot::start();
        }
        Action::Fix(Fix::Restart) => {
            troubleshoot::restart();
        }
        Action::Fix(Fix::Download | Fix::Use14) | Action::OpenDownloadPage => {
            win::open(troubleshoot::DOWNLOAD_URL);
        }
        Action::Install => {
            let _ = install::install_everything(on_stage);
        }
    }
    // Give Everything a moment to open its window before looking again.
    std::thread::sleep(Duration::from_millis(1200));
}

fn label(action: Action) -> String {
    match action {
        Action::Fix(fix) => t(fix.label_key()),
        Action::Install => t("install.button"),
        Action::OpenDownloadPage => t("troubleshoot.fix_download"),
    }
}

impl eframe::App for Troubleshooter {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}

impl crate::window_loop::GlassApp for Troubleshooter {
    fn frame(&mut self, ui: &mut Ui) {
        Troubleshooter::frame(self, ui);
    }

    /// Denser than the launcher's: here the glass is behind paragraphs of dim text, which over
    /// a white window would sink into its grey.
    fn glass_colors(&self) -> (Color32, Color32) {
        let [r, g, b, _] = self.colors.glass.to_srgba_unmultiplied();
        (Color32::from_rgba_unmultiplied(r, g, b, 217), self.colors.rim)
    }
}

impl Troubleshooter {
    /// One frame, from either event loop (`window_loop`, or eframe's).
    fn frame(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        if style::theme_changed(&mut self.theme_seen) {
            let dark = style::is_dark(&config::get());
            if dark != self.dark && self.chrome.is_some() {
                win::style_window(dark);
            }
            self.dark = dark;
            self.colors = Colors::new(dark);
            apply_style(ui.ctx(), dark, &self.colors);
        }
        while let Ok(msg) = self.results.try_recv() {
            match msg {
                Msg::Facts(facts) => {
                    self.lines = troubleshoot::diagnose(&facts);
                    self.facts = Some(facts);
                }
                Msg::Winget(w) => self.winget = w,
                Msg::Stage(s) => self.stage = Some(s),
                Msg::Idle => {
                    self.busy = false;
                    if self.stage == Some(Stage::Done) {
                        self.stage = None;
                    }
                }
            }
        }
        let c = &self.colors;
        let mut clicked = None;
        // On the glass the whole window is see-through, under its own title bar.
        let (fill, top) = match &self.chrome {
            Some(_) if win::glass() => (Color32::TRANSPARENT, chrome::TITLE_H as i8),
            Some(_) => (c.bg, chrome::TITLE_H as i8),
            None => (c.bg, 20),
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(fill).inner_margin(Margin { left: 24, right: 24, top, bottom: 20 }))
            .show(ui, |ui| {
                ui.label(RichText::new(title()).size(24.0).strong().color(c.text));
                ui.label(RichText::new(t("troubleshoot.intro")).color(c.dim));
                ui.add_space(10.0);
                if self.lines.is_empty() {
                    ui.label(RichText::new(t("troubleshoot.checking")).color(c.dim));
                    return;
                }
                card(ui, c, |ui| {
                    for (i, line) in self.lines.iter().enumerate() {
                        if i > 0 {
                            separator(ui, c);
                        }
                        let actions = line.fix.map(|f| self.actions(f)).unwrap_or_default();
                        if let Some(a) = line_ui(ui, c, line, self.facts.as_ref(), &actions, self.busy) {
                            clicked = Some(a);
                        }
                    }
                });
                if let Some(stage) = &self.stage {
                    stage_ui(ui, c, stage);
                } else if troubleshoot::all_ok(&self.lines) {
                    ui.label(RichText::new(t("troubleshoot.all_ok")).color(Color32::from_rgb(48, 176, 82)));
                }
            });
        if let Some(action) = clicked {
            self.busy = true;
            if action == Action::Install {
                self.stage = Some(Stage::Preparing);
            }
            let _ = self.jobs.send(action);
        }
        if let Some(chrome) = &self.chrome {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("kitje-title-bar"));
            let colors = ChromeColors { text: self.colors.text, dark: self.dark };
            ui.scope_builder(egui::UiBuilder::new().max_rect(full).layer_id(layer), |ui| chrome.title_bar(ui, &colors));
        }
    }
}

/// The install stage, with a progress bar while downloading.
pub fn stage_ui(ui: &mut Ui, c: &Colors, stage: &Stage) {
    let failed = matches!(stage, Stage::Failed(_));
    let color = if failed { Color32::from_rgb(230, 80, 70) } else { c.text };
    ui.horizontal(|ui| {
        if !failed && *stage != Stage::Done {
            ui.spinner();
        }
        ui.label(RichText::new(t(stage.text_key())).color(color));
    });
    if let Stage::Downloading(Some(p)) = stage {
        ui.add(egui::ProgressBar::new(*p as f32 / 100.0).show_percentage().desired_height(6.0));
    }
}

/// One check: mark, title and note on the left, its buttons on the right. Returns a click.
fn line_ui(ui: &mut Ui, c: &Colors, line: &Line, facts: Option<&Facts>, actions: &[Action], busy: bool) -> Option<Action> {
    let (mark, color) = match line.status {
        Status::Ok => (glyph::CHECK, Color32::from_rgb(48, 176, 82)),
        Status::Failed => (glyph::CLOSE, Color32::from_rgb(230, 80, 70)),
        Status::Waiting => (glyph::MORE, Color32::from_rgb(230, 160, 40)),
        Status::Skipped => (glyph::DASH, c.dim),
    };
    let note = match (line.note, line.check, facts) {
        (Some(key), ..) => t(key),
        (None, troubleshoot::Check::Installed, Some(f)) => f.exe.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
        (None, troubleshoot::Check::Version, Some(f)) => f.version.map(troubleshoot::version_text).unwrap_or_default(),
        _ => String::new(),
    };
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.set_min_height(if note.is_empty() { 30.0 } else { 40.0 });
        ui.label(RichText::new(mark.to_string()).font(icon_font(16.0)).color(color));
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let text = if line.status == Status::Skipped { c.dim } else { c.text };
            ui.label(RichText::new(t(line.check.title_key())).color(text).size(14.0));
            if !note.is_empty() {
                ui.label(RichText::new(note).color(c.dim).size(12.0));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Right to left: the first (recommended) action ends up rightmost.
            for (i, &action) in actions.iter().enumerate() {
                let primary = i == 0 && actions.len() > 1;
                let text = RichText::new(label(action));
                let mut button = egui::Button::new(if primary { text.color(c.on_accent) } else { text });
                if primary {
                    button = button.fill(c.accent);
                }
                if ui.add_enabled(!busy, button).clicked() {
                    clicked = Some(action);
                }
            }
        });
    });
    clicked
}

/// `kitje --everything`
pub fn run_window() {
    // The interface language from the settings, before the title is used to find or name the window.
    let _ = config::get();
    if !win::acquire_mutex("everything") {
        win::focus_window_titled(&title());
        return;
    }
    let viewport = egui::ViewportBuilder::default()
        .with_title(title())
        .with_app_id("kitje-everything")
        .with_inner_size([600.0, 460.0])
        .with_min_inner_size([500.0, 420.0]);
    // On the launcher's glass with kitje's own title bar (#59); eframe and the system's title
    // bar where that cannot start.
    if crate::window_loop::wanted() {
        use crate::window_loop::{self, Error, Show};
        let glass = viewport.clone().with_decorations(false).with_transparent(true).with_maximize_button(false);
        match window_loop::run("everything window", glass, Show::CentredAfterFirstFrame, |ctx, hwnd| Troubleshooter::new(ctx, Some(hwnd))) {
            Ok(()) => return,
            Err(Error::Fatal(e)) => {
                crate::trace(&format!("everything window: {e}"));
                return;
            }
            Err(Error::Unavailable(e)) => crate::trace(&format!("Direct3D composition unavailable ({e}); using OpenGL")),
        }
    }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, centered: true, ..Default::default() };
    let _ = eframe::run_native("kitje-everything", options, Box::new(|cc| Ok(Box::new(Troubleshooter::from_eframe(cc)))));
}
