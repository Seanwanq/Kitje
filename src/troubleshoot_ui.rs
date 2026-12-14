//! The Everything troubleshooter: `kitje --everything`, a small window of its own (like the
//! settings window) that runs the checks in `troubleshoot` and offers a fix for each problem.
//! It looks again every second, so a fix shows up by itself.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use eframe::egui::{self, Align, Color32, Layout, Margin, RichText, Ui};

use crate::i18n::t;
use crate::settings_ui::{Colors, apply_style, card, separator};
use crate::troubleshoot::{self, Facts, Fix, Line, Status};
use crate::item::glyph;
use crate::style::icon_font;
use crate::{config, style, win};

pub fn title() -> String {
    t("troubleshoot.title")
}

enum Job {
    Check,
    Fix(Fix),
}

struct Troubleshooter {
    colors: Colors,
    facts: Option<Facts>,
    lines: Vec<Line>,
    /// A fix is running.
    busy: bool,
    jobs: Sender<Job>,
    results: Receiver<(Facts, bool)>,
}

impl Troubleshooter {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        style::install_fonts(&cc.egui_ctx);
        let dark = style::is_dark(&config::get());
        let colors = Colors::new(dark);
        apply_style(&cc.egui_ctx, dark, &colors);
        // One worker owns the SDK; it looks again every second and after each fix.
        let (jobs, job_rx) = channel::<Job>();
        let (result_tx, results) = channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            loop {
                let fixing = match job_rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(Job::Fix(fix)) => {
                        let _ = result_tx.send((troubleshoot::gather(), true));
                        ctx.request_repaint();
                        run_fix(fix);
                        false
                    }
                    Ok(Job::Check) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => false,
                    Err(_) => return,
                };
                if result_tx.send((troubleshoot::gather(), fixing)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        let _ = jobs.send(Job::Check);
        Self { colors, facts: None, lines: Vec::new(), busy: false, jobs, results }
    }
}

fn run_fix(fix: Fix) {
    match fix {
        Fix::Start => {
            troubleshoot::start();
        }
        Fix::Restart => {
            troubleshoot::restart();
        }
        Fix::Download | Fix::Use14 => {
            win::open(troubleshoot::DOWNLOAD_URL);
        }
    }
    // Give Everything a moment to open its window before looking again.
    std::thread::sleep(Duration::from_millis(1200));
}

impl eframe::App for Troubleshooter {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        while let Ok((facts, busy)) = self.results.try_recv() {
            self.lines = troubleshoot::diagnose(&facts);
            self.facts = Some(facts);
            self.busy = busy;
        }
        let c = &self.colors;
        let mut fix_clicked = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(c.bg).inner_margin(Margin::symmetric(24, 20)))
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
                        if let Some(fix) = line_ui(ui, c, line, self.facts.as_ref(), self.busy) {
                            fix_clicked = Some(fix);
                        }
                    }
                });
                if troubleshoot::all_ok(&self.lines) {
                    ui.label(RichText::new(t("troubleshoot.all_ok")).color(Color32::from_rgb(48, 176, 82)));
                }
            });
        if let Some(fix) = fix_clicked {
            self.busy = true;
            let _ = self.jobs.send(Job::Fix(fix));
        }
    }
}

/// One check: mark, title and note on the left, its fix on the right. Returns a clicked fix.
fn line_ui(ui: &mut Ui, c: &Colors, line: &Line, facts: Option<&Facts>, busy: bool) -> Option<Fix> {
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
        if let Some(fix) = line.fix {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!busy, egui::Button::new(t(fix.label_key()))).clicked() {
                    clicked = Some(fix);
                }
            });
        }
    });
    clicked
}

/// `kitje --everything`
pub fn run() {
    if !win::acquire_mutex("everything") {
        win::focus_window_titled(&title());
        return;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title())
            .with_app_id("kitje-everything")
            .with_inner_size([560.0, 440.0])
            .with_min_inner_size([460.0, 400.0]),
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    };
    let _ = eframe::run_native("kitje-everything", options, Box::new(|cc| Ok(Box::new(Troubleshooter::new(cc)))));
}
