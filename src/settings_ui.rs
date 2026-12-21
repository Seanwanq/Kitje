//! The settings window: `kitje.exe --settings`, a separate small process so the launcher stays
//! lean. Every change is saved at once and the running launcher is told to reload.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Key, Layout, Margin, RichText, Sense, Stroke, Ui, pos2, vec2,
};

use crate::chrome::{self, Chrome, ChromeColors};
use crate::config::{self, Config, Engine};
use crate::i18n::{Lang, t, tf};
use crate::item::glyph;
use crate::style::{self, icon_font};
use crate::{currency, ipc, tray, win};

/// The window title, in the interface language.
pub fn title() -> String {
    t("settings.title")
}

/// The launcher opens the troubleshooter, so it closes when the launcher quits; this window
/// opens it itself only when no launcher runs.
fn open_troubleshooter() {
    if !ipc::send(ipc::Msg::Troubleshoot) {
        win::open_troubleshooter();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    General,
    Language,
    Appearance,
    Plugins,
    Web,
    Files,
    About,
}

const PAGES: &[(Page, char, &str)] = &[
    (Page::General, glyph::SETTINGS, "settings.page.general"),
    (Page::Language, glyph::LANGUAGE, "language.section"),
    (Page::Appearance, glyph::PERSONALIZE, "settings.page.appearance"),
    (Page::Plugins, glyph::APPS, "settings.page.plugins"),
    (Page::Web, glyph::GLOBE, "settings.page.web"),
    (Page::Files, glyph::FOLDER, "settings.page.files"),
    (Page::About, glyph::INFO, "settings.page.about"),
];

/// The settings window's palette, shared with the other small kitje windows.
pub(crate) struct Colors {
    pub bg: Color32,
    pub side: Color32,
    pub card: Color32,
    pub card_line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    /// Text and glyphs on the accent (`style::on_accent`).
    pub on_accent: Color32,
    pub nav_sel: Color32,
    /// On composition glass (#59): its tint and border, as the launcher's.
    pub glass: Color32,
    pub rim: Color32,
}

impl Colors {
    /// On the glass (`win::glass`), the sidebar is the glass itself and its selection a light
    /// wash over it; elsewhere both are solid.
    pub fn new(dark: bool) -> Self {
        let c = Self::solid(dark);
        if !win::glass() {
            return c;
        }
        let nav_sel = if dark { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(14) };
        Self { side: Color32::TRANSPARENT, nav_sel, ..c }
    }

    fn solid(dark: bool) -> Self {
        let accent = style::accent(dark);
        let on_accent = style::on_accent(accent);
        let launcher = crate::app::Palette::new(dark, true);
        let (glass, rim) = (launcher.glass, launcher.rim);
        if dark {
            Self {
                bg: Color32::from_rgb(32, 32, 35),
                side: Color32::from_rgb(28, 28, 31),
                card: Color32::from_rgb(43, 43, 47),
                card_line: Color32::from_rgb(55, 55, 60),
                text: Color32::from_rgb(236, 236, 240),
                dim: Color32::from_rgb(160, 160, 168),
                accent,
                on_accent,
                nav_sel: Color32::from_rgb(50, 50, 55),
                glass,
                rim,
            }
        } else {
            Self {
                bg: Color32::from_rgb(243, 243, 246),
                side: Color32::from_rgb(236, 236, 240),
                card: Color32::from_rgb(252, 252, 253),
                card_line: Color32::from_rgb(226, 226, 230),
                text: Color32::from_rgb(26, 26, 30),
                dim: Color32::from_rgb(100, 100, 108),
                accent,
                on_accent,
                nav_sel: Color32::from_rgb(222, 222, 228),
                glass,
                rim,
            }
        }
    }
}

pub struct Settings {
    cfg: Config,
    saved: Config,
    changed_at: Option<Instant>,
    page: Page,
    colors: Colors,
    dark: bool,
    /// `style::theme_generation` when the colours were made.
    theme_seen: u64,
    recording: bool,
    hotkey_error: Option<String>,
    autostart: bool,
    exclude_text: String,
    status: Option<(String, Instant)>,
    /// kitje's own title bar, on the glass (#59); the system's otherwise.
    chrome: Option<Chrome>,
}

impl Settings {
    fn from_eframe(cc: &eframe::CreationContext<'_>, row: Option<&str>) -> Self {
        Self::new(&cc.egui_ctx, None, row)
    }

    /// `row` names a row to open at: "hotkey" opens the hotkey, ready for a new one. `hwnd`:
    /// the window, when kitje's own loop made it without a title bar.
    fn new(ctx: &egui::Context, hwnd: Option<isize>, row: Option<&str>) -> Self {
        style::install_fonts(ctx);
        style::follow_system(ctx);
        let theme_seen = style::theme_generation();
        let cfg = config::reload();
        let dark = style::is_dark(&cfg);
        let chrome = hwnd.map(|hwnd| {
            win::init(hwnd, ctx.clone());
            win::style_window(dark);
            Chrome::install(hwnd, ctx, true, true)
        });
        let s = Self {
            exclude_text: cfg.exclude.join("\n"),
            saved: cfg.clone(),
            cfg,
            changed_at: None,
            page: Page::General,
            colors: Colors::new(dark),
            dark,
            theme_seen,
            recording: row == Some("hotkey"),
            hotkey_error: None,
            autostart: win::autostart_enabled(),
            status: None,
            chrome,
        };
        s.apply_style(ctx);
        s
    }

    fn apply_style(&self, ctx: &egui::Context) {
        apply_style(ctx, self.dark, &self.colors);
    }
}

/// Visuals and spacing of the settings window.
pub(crate) fn apply_style(ctx: &egui::Context, dark: bool, c: &Colors) {
    {
        let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.panel_fill = c.bg;
        visuals.window_fill = c.card;
        visuals.extreme_bg_color = if dark { Color32::from_rgb(30, 30, 33) } else { Color32::WHITE };
        visuals.selection.bg_fill = c.accent;
        visuals.selection.stroke = Stroke::new(1.0, c.on_accent);
        visuals.hyperlink_color = c.accent;
        for w in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
            &mut visuals.widgets.noninteractive,
        ] {
            w.corner_radius = CornerRadius::same(6);
        }
        visuals.widgets.noninteractive.fg_stroke.color = c.text;
        visuals.widgets.inactive.fg_stroke.color = c.text;
        style::set_visuals(ctx, visuals);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = vec2(8.0, 8.0);
            s.spacing.button_padding = vec2(12.0, 5.0);
            s.spacing.interact_size.y = 30.0;
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        });
    }
}

impl Settings {

    fn mark_changed(&mut self) {
        self.changed_at = Some(Instant::now());
    }

    /// Save shortly after the last change (text fields change on every keystroke).
    fn autosave(&mut self, ctx: &egui::Context) {
        let Some(at) = self.changed_at else { return };
        if at.elapsed() < Duration::from_millis(350) {
            ctx.request_repaint_after(Duration::from_millis(360));
            return;
        }
        self.changed_at = None;
        self.cfg.exclude = self.exclude_text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        let cfg = config::sanitize(self.cfg.clone());
        if cfg == self.saved {
            return;
        }
        match config::save(&cfg) {
            Ok(()) => {
                let reloaded = ipc::send(ipc::Msg::Reload);
                if cfg.language != self.saved.language {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title(title()));
                }
                self.saved = cfg;
                self.status = Some((
                    if reloaded { t("settings.saved") } else { t("settings.saved_not_running") },
                    Instant::now(),
                ));
            }
            Err(e) => self.status = Some((tf("settings.save_failed", &[("error", &e.to_string())]), Instant::now())),
        }
        self.refresh_theme(ctx, false);
    }

    /// Follow the theme setting and Windows' colours; `always`: remake the colours even if
    /// light/dark stays (the accent changed).
    fn refresh_theme(&mut self, ctx: &egui::Context, always: bool) {
        let dark = style::is_dark(&self.cfg);
        if dark != self.dark || always {
            if dark != self.dark && self.chrome.is_some() {
                win::style_window(dark);
            }
            self.dark = dark;
            self.colors = Colors::new(dark);
            self.apply_style(ctx);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let c = &self.colors;
        // On the glass the logo is the title bar's title, centred in it.
        ui.add_space(if self.chrome.is_some() { (chrome::TITLE_H - 28.0) / 2.0 } else { 18.0 });
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(8), c.accent);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph::SEARCH, icon_font(14.0), c.on_accent);
            ui.label(RichText::new("kitje").size(17.0).strong().color(c.text));
        });
        ui.add_space(18.0);
        for (page, g, label) in PAGES {
            let selected = self.page == *page;
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, 36.0), Sense::click());
            let rect = rect.translate(vec2(6.0, 0.0));
            if selected {
                ui.painter().rect_filled(rect, CornerRadius::same(6), c.nav_sel);
                let bar = egui::Rect::from_center_size(pos2(rect.left() + 2.0, rect.center().y), vec2(3.0, 16.0));
                ui.painter().rect_filled(bar, CornerRadius::same(2), c.accent);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(6), c.nav_sel.gamma_multiply(0.5));
            }
            ui.painter().text(pos2(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, *g, icon_font(15.0), c.text);
            ui.painter().text(pos2(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, t(label), FontId::proportional(14.0), c.text);
            if resp.clicked() {
                self.page = *page;
                self.recording = false;
            }
            ui.add_space(2.0);
        }
    }

    fn content(&mut self, ui: &mut Ui) {
        let title = PAGES.iter().find(|(p, ..)| *p == self.page).map(|(_, _, key)| t(key)).unwrap_or_default();
        ui.add_space(20.0);
        ui.label(RichText::new(title).size(26.0).strong().color(self.colors.text));
        ui.add_space(10.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 16.0);
            match self.page {
                Page::General => self.page_general(ui),
                Page::Language => self.page_language(ui),
                Page::Appearance => self.page_appearance(ui),
                Page::Plugins => self.page_plugins(ui),
                Page::Web => self.page_web(ui),
                Page::Files => self.page_files(ui),
                Page::About => self.page_about(ui),
            }
            ui.add_space(24.0);
        });
    }

    // ----- pages ----------------------------------------------------------------------------

    fn page_general(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        card(ui, &c, |ui| {
            row(ui, &c, &t("settings.general.hotkey"), &t("settings.general.hotkey_desc"), |ui| self.hotkey_control(ui));
            if let Some(e) = &self.hotkey_error {
                ui.label(RichText::new(e).color(Color32::from_rgb(230, 80, 70)).size(12.5));
            }
        });
        card(ui, &c, |ui| {
            row(ui, &c, &t("settings.general.autostart"), &t("settings.general.autostart_desc"), |ui| {
                if toggle(ui, &mut self.autostart).changed() {
                    win::set_autostart(self.autostart);
                    ipc::send(ipc::Msg::Reload);
                }
            });
            separator(ui, &c);
            row(ui, &c, &t("settings.general.hide_on_blur"), &t("settings.general.hide_on_blur_desc"), |ui| {
                if toggle(ui, &mut self.cfg.hide_on_blur).changed() {
                    self.mark_changed();
                }
            });
            separator(ui, &c);
            row(ui, &c, &t("settings.general.pinyin"), &t("settings.general.pinyin_desc"), |ui| {
                if toggle(ui, &mut self.cfg.pinyin).changed() {
                    self.mark_changed();
                }
            });
        });
    }

    fn page_language(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        let mut changed = false;
        card(ui, &c, |ui| {
            row(ui, &c, &t("language.interface"), &t("language.interface_desc"), |ui| {
                let options: Vec<(String, String)> = std::iter::once(("auto".to_string(), t("language.follow_system")))
                    .chain(Lang::ALL.iter().map(|l| (l.code().to_string(), l.native_name().to_string())))
                    .collect();
                let current = options.iter().find(|(v, _)| *v == self.cfg.language).map(|(_, l)| l.clone()).unwrap_or_default();
                egui::ComboBox::from_id_salt("interface-language").selected_text(current).width(160.0).show_ui(ui, |ui| {
                    for (value, label) in &options {
                        changed |= ui.selectable_value(&mut self.cfg.language, value.clone(), label).changed();
                    }
                });
            });
            separator(ui, &c);
            row(ui, &c, &t("language.number_format"), &t("language.number_format_desc"), |ui| {
                let options = [("auto", t("language.follow_system")), ("dot", "1.5".to_string()), ("comma", "1,5".to_string())];
                let current = options.iter().find(|(v, _)| *v == self.cfg.number_format).map(|(_, l)| l.clone()).unwrap_or_else(|| options[0].1.clone());
                egui::ComboBox::from_id_salt("number-format").selected_text(current).width(160.0).show_ui(ui, |ui| {
                    for (value, label) in &options {
                        changed |= ui.selectable_value(&mut self.cfg.number_format, value.to_string(), label).changed();
                    }
                });
            });            separator(ui, &c);
            row(ui, &c, &t("language.local_currency"), &t("language.local_currency_desc"), |ui| {
                let label = |code: &str| format!("{code} · {}", currency::name(code));
                let system = currency::local_currency("auto", &currency::system_currency());
                let options: Vec<(String, String)> = std::iter::once(("auto".to_string(), format!("{} ({system})", t("language.follow_system"))))
                    .chain(currency::CURRENCIES.iter().map(|c| (c.code.to_string(), label(c.code))))
                    .collect();
                let current = options.iter().find(|(v, _)| *v == self.cfg.local_currency).map(|(_, l)| l.clone()).unwrap_or_else(|| options[0].1.clone());
                egui::ComboBox::from_id_salt("local-currency").selected_text(current).width(200.0).height(320.0).show_ui(ui, |ui| {
                    for (value, label) in &options {
                        changed |= ui.selectable_value(&mut self.cfg.local_currency, value.clone(), label).changed();
                    }
                });
            });
        });
        if changed {
            // Save right away: the tray and this window switch language at once.
            self.changed_at = Some(Instant::now() - Duration::from_secs(1));
        }
    }

    fn hotkey_control(&mut self, ui: &mut Ui) {
        if self.recording {
            let captured = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } if !is_modifier_key(*key) => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, mods)) = captured {
                if key == Key::Escape && !mods.any() {
                    self.recording = false;
                } else if let Some(text) = hotkey_text(key, mods) {
                    if tray::parse_hotkey(&text).is_some() && (mods.ctrl || mods.alt || win_key_down() || is_function_key(key)) {
                        self.cfg.hotkey = text;
                        self.hotkey_error = None;
                        self.recording = false;
                        self.mark_changed();
                    } else {
                        self.hotkey_error = Some(t("settings.general.hotkey_needs_modifier"));
                    }
                }
            }
            let resp = ui.add(egui::Button::new(RichText::new(t("settings.general.hotkey_recording")).color(self.colors.accent)));
            if resp.clicked_elsewhere() {
                self.recording = false;
            }
            ui.ctx().request_repaint();
        } else {
            let resp = ui.add(egui::Button::new(t("settings.general.hotkey_change")));
            if resp.clicked() {
                self.recording = true;
                self.hotkey_error = None;
            }
            ui.add_space(4.0);
            for (i, part) in self.cfg.hotkey.split('+').rev().enumerate() {
                if i > 0 {
                    ui.label(RichText::new("+").color(self.colors.dim));
                }
                keycap(ui, &self.colors, part.trim());
            }
        }
    }

    fn page_appearance(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        let mut changed = false;
        card(ui, &c, |ui| {
            row(ui, &c, &t("settings.appearance.theme"), &t("settings.appearance.theme_desc"), |ui| {
                for (v, label) in [("light", t("settings.appearance.light")), ("dark", t("settings.appearance.dark")), ("auto", t("settings.appearance.follow_system"))] {
                    if ui.selectable_label(self.cfg.theme == v, label).clicked() && self.cfg.theme != v {
                        self.cfg.theme = v.into();
                        changed = true;
                    }
                }
            });
            separator(ui, &c);
            row(ui, &c, &t("settings.appearance.animations"), &t("settings.appearance.animations_desc"), |ui| {
                changed |= toggle(ui, &mut self.cfg.animations).changed();
            });
        });
        card(ui, &c, |ui| {
            row(ui, &c, &t("settings.appearance.width"), &t("settings.appearance.width_desc"), |ui| {
                changed |= ui.add(egui::Slider::new(&mut self.cfg.width, 480.0..=1200.0).step_by(10.0).integer()).changed();
            });
            separator(ui, &c);
            row(ui, &c, &t("settings.appearance.max_results"), &t("settings.appearance.max_results_desc"), |ui| {
                changed |= ui.add(egui::Slider::new(&mut self.cfg.max_results, 3..=20)).changed();
            });
            separator(ui, &c);
            row(ui, &c, &t("settings.appearance.max_apps"), &t("settings.appearance.max_apps_desc"), |ui| {
                changed |= ui.add(egui::Slider::new(&mut self.cfg.max_apps, 0..=10)).changed();
            });
        });
        if changed {
            self.mark_changed();
        }
    }

    fn page_plugins(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        let mut changed = false;
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::CALC, [255, 149, 0], &t("settings.plugins.calc"), &t("settings.plugins.calc_desc"), None);
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::MONEY, [48, 176, 82], &t("settings.plugins.currency"), &t("settings.plugins.currency_desc"), Some(&mut self.cfg.currency));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::POWER, [255, 69, 58], &t("settings.plugins.system"), &t("settings.plugins.system_desc"), Some(&mut self.cfg.system_commands));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::SETTINGS, [120, 120, 128], &t("settings.plugins.settings_pages"), &t("settings.plugins.settings_pages_desc"), Some(&mut self.cfg.settings_pages));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::WINDOW, [175, 82, 222], &t("settings.plugins.windows"), &t("settings.plugins.windows_desc"), Some(&mut self.cfg.windows));
            separator(ui, &c);
            row(ui, &c, &t("settings.prefix"), &t("settings.plugins.windows_prefix_desc"), |ui| changed |= prefix_edit(ui, &mut self.cfg.windows_prefix));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::TERMINAL, [90, 90, 98], &t("settings.plugins.shell"), &t("settings.plugins.shell_desc"), None);
            row(ui, &c, &t("settings.prefix"), &t("settings.plugins.shell_prefix_desc"), |ui| changed |= prefix_edit(ui, &mut self.cfg.shell_prefix));
            separator(ui, &c);
            row(ui, &c, &t("settings.plugins.shell_program"), "", |ui| {
                for (v, label) in [("pwsh", "PowerShell 7"), ("powershell", "PowerShell"), ("cmd", "cmd")] {
                    if ui.selectable_label(self.cfg.shell == v, label).clicked() && self.cfg.shell != v {
                        self.cfg.shell = v.into();
                        changed = true;
                    }
                }
            });
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::BOOK, [48, 176, 82], &t("settings.plugins.dictionary"), &t("settings.plugins.dictionary_desc"), Some(&mut self.cfg.dictionary));
            separator(ui, &c);
            row(ui, &c, &t("settings.prefix"), &t("settings.plugins.dictionary_prefix_desc"), |ui| changed |= prefix_edit(ui, &mut self.cfg.dictionary_prefix));
        });
        if changed {
            self.mark_changed();
        }
    }

    fn page_web(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        let mut changed = false;
        card(ui, &c, |ui| {
            row(ui, &c, &t("settings.web.fallback"), &t("settings.web.fallback_desc"), |ui| {
                changed |= toggle(ui, &mut self.cfg.web_fallback).changed();
            });
            separator(ui, &c);
            row(ui, &c, &t("settings.web.default_engine"), "", |ui| {
                let current = self
                    .cfg
                    .engines
                    .iter()
                    .find(|e| e.keyword == self.cfg.default_engine)
                    .map(|e| e.name.clone())
                    .unwrap_or_default();
                egui::ComboBox::from_id_salt("default-engine").selected_text(current).width(160.0).show_ui(ui, |ui| {
                    for e in &self.cfg.engines {
                        changed |= ui.selectable_value(&mut self.cfg.default_engine, e.keyword.clone(), &e.name).changed();
                    }
                });
            });
            separator(ui, &c);
            row(ui, &c, &t("settings.web.browser_keywords"), &t("settings.web.browser_keywords_desc"), |ui| {
                changed |= toggle(ui, &mut self.cfg.browser_keywords).changed();
            });
        });
        ui.add_space(4.0);
        ui.label(RichText::new(t("settings.web.help")).color(c.dim).size(12.5));
        ui.add_space(4.0);
        card(ui, &c, |ui| {
            let mut remove = None;
            ui.horizontal(|ui| {
                ui.add_sized([70.0, 18.0], egui::Label::new(RichText::new(t("settings.web.keyword")).color(c.dim).size(12.5)));
                ui.add_sized([120.0, 18.0], egui::Label::new(RichText::new(t("settings.web.name")).color(c.dim).size(12.5)));
                ui.label(RichText::new(t("settings.web.url")).color(c.dim).size(12.5));
            });
            for (i, e) in self.cfg.engines.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= ui.add_sized([70.0, 28.0], egui::TextEdit::singleline(&mut e.keyword)).changed();
                    changed |= ui.add_sized([120.0, 28.0], egui::TextEdit::singleline(&mut e.name)).changed();
                    let w = ui.available_width() - 40.0;
                    changed |= ui.add_sized([w, 28.0], egui::TextEdit::singleline(&mut e.url)).changed();
                    if ui.add(egui::Button::new(RichText::new(glyph::DELETE.to_string()).font(icon_font(13.0))).frame(false)).on_hover_text(t("settings.web.delete")).clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.cfg.engines.remove(i);
                changed = true;
            }
            ui.horizontal(|ui| {
                if ui.button(t("settings.web.add")).clicked() {
                    self.cfg.engines.push(Engine { keyword: "".into(), name: t("settings.web.new_engine"), url: "https://example.com/search?q={q}".into() });
                    changed = true;
                }
                if ui.button(t("settings.reset")).clicked() {
                    self.cfg.engines = config::default_engines();
                    self.cfg.default_engine = "g".into();
                    changed = true;
                }
            });
        });
        if changed {
            self.mark_changed();
        }
    }

    fn page_files(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        let mut changed = false;
        card(ui, &c, |ui| {
            row(ui, &c, &t("settings.files.use_everything"), &t("settings.files.use_everything_desc"), |ui| {
                changed |= toggle(ui, &mut self.cfg.use_everything).changed();
            });
            if !self.cfg.use_everything {
                separator(ui, &c);
                row(ui, &c, &t("settings.files.hint"), &t("settings.files.hint_desc"), |ui| {
                    changed |= toggle(ui, &mut self.cfg.files_hint).changed();
                });
            }
        });
        if changed {
            self.mark_changed();
        }
        if !self.cfg.use_everything {
            return;
        }
        card(ui, &c, |ui| {
            let running = win::everything_running();
            row(
                ui,
                &c,
                "Everything",
                &t(if running { "settings.files.running" } else { "settings.files.not_running" }),
                |ui| {
                    if running {
                        ui.label(RichText::new(t("settings.files.running_badge")).color(Color32::from_rgb(48, 176, 82)));
                    } else if ui.button(t("settings.files.start")).clicked() && !win::start_everything() {
                        open_troubleshooter();
                    }
                    if ui.button(t("tray.everything")).clicked() {
                        open_troubleshooter();
                    }
                },
            );
        });
        ui.add_space(4.0);
        ui.label(RichText::new(t("settings.files.excludes_help")).color(c.dim).size(12.5));
        card(ui, &c, |ui| {
            let resp = ui.add(
                egui::TextEdit::multiline(&mut self.exclude_text)
                    .font(FontId::monospace(13.0))
                    .desired_rows(14)
                    .desired_width(f32::INFINITY),
            );
            if resp.changed() {
                self.mark_changed();
            }
            ui.horizontal(|ui| {
                if ui.button(t("settings.reset")).clicked() {
                    self.exclude_text = config::DEFAULT_EXCLUDES.join("\n");
                    self.mark_changed();
                }
            });
        });
    }

    fn page_about(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        card(ui, &c, |ui| {
            row(ui, &c, &format!("kitje {}", env!("CARGO_PKG_VERSION")), &t("settings.about.tagline"), |ui| {
                if ui.button(t("settings.about.open_folder")).clicked() {
                    win::open(&config::dir().to_string_lossy());
                }
            });
        });
        ui.add_space(4.0);
        ui.label(RichText::new(t("settings.about.keys")).size(15.0).strong().color(c.text));
        card(ui, &c, |ui| {
            let keys: &[(&str, &str)] = &[
                ("Enter", "settings.about.key_enter"),
                ("Ctrl+Enter", "settings.about.key_reveal"),
                ("Ctrl+Shift+Enter", "settings.about.key_admin"),
                ("Ctrl+Shift+C", "settings.about.key_copy_path"),
                ("↑ ↓ / Tab", "settings.about.key_select"),
                ("Esc", "settings.about.key_esc"),
            ];
            for (i, (k, what)) in keys.iter().enumerate() {
                if i > 0 {
                    separator(ui, &c);
                }
                ui.horizontal(|ui| {
                    ui.add_sized([220.0, 24.0], egui::Label::new(RichText::new(t(what)).color(c.text)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| keycap(ui, &c, k));
                });
            }
        });
        ui.add_space(4.0);
        ui.label(RichText::new(t("settings.about.tips")).size(15.0).strong().color(c.text));
        card(ui, &c, |ui| {
            for tip in [
                "settings.about.tip_url",
                "settings.about.tip_engines",
                "settings.about.tip_prefixes",
                "settings.about.tip_ranking",
            ] {
                ui.label(RichText::new(format!("•  {}", t(tip))).color(c.text));
            }
        });
    }
}

impl eframe::App for Settings {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}

impl crate::window_loop::GlassApp for Settings {
    fn frame(&mut self, ui: &mut Ui) {
        Settings::frame(self, ui);
    }

    fn glass_colors(&self) -> (Color32, Color32) {
        (self.colors.glass, self.colors.rim)
    }
}

impl Settings {
    /// One frame, from either event loop (`window_loop`, or eframe's).
    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        if style::theme_changed(&mut self.theme_seen) {
            self.refresh_theme(&ctx, true);
        }
        let c = Colors::new(self.dark);
        egui::Panel::left("nav")
            .exact_size(190.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(c.side))
            .show(ui, |ui| self.sidebar(ui));
        // On the glass the content sits on a solid sheet beside the see-through sidebar, below
        // the title bar's buttons.
        let top = if self.chrome.is_some() { chrome::TITLE_H as i8 } else { 0 };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(c.bg).inner_margin(Margin { left: 28, right: 12, top, bottom: 0 }))
            .show(ui, |ui| {
                self.content(ui);
            });
        if let Some(chrome) = &self.chrome {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("kitje-title-bar"));
            let colors = ChromeColors { text: c.text, dark: self.dark };
            ui.scope_builder(egui::UiBuilder::new().max_rect(full).layer_id(layer), |ui| chrome.title_bar(ui, &colors));
        }

        // Save status, bottom right.
        if let Some((msg, at)) = &self.status {
            let age = at.elapsed().as_secs_f32();
            if age < 2.5 {
                let alpha = (2.5 - age).min(1.0);
                let screen = ctx.content_rect();
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("status")));
                let g = painter.layout_no_wrap(msg.clone(), FontId::proportional(12.5), c.dim.gamma_multiply(alpha));
                let r = egui::Rect::from_min_size(
                    pos2(screen.right() - g.size().x - 36.0, screen.bottom() - 40.0),
                    g.size() + vec2(20.0, 12.0),
                );
                painter.rect(r, CornerRadius::same(8), c.card.gamma_multiply(alpha), Stroke::new(1.0, c.card_line.gamma_multiply(alpha)), egui::StrokeKind::Inside);
                painter.galley(r.min + vec2(10.0, 6.0), g, c.dim);
                ctx.request_repaint();
            }
        }
        self.autosave(&ctx);
    }
}

// ----- widgets --------------------------------------------------------------------------------

pub(crate) fn card(ui: &mut Ui, c: &Colors, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(c.card)
        .stroke(Stroke::new(1.0, c.card_line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(8.0);
}

/// A settings row: title and description on the left, the control on the right.
pub(crate) fn row(ui: &mut Ui, c: &Colors, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        if desc.is_empty() {
            ui.set_min_height(30.0);
            ui.label(RichText::new(title).color(c.text).size(14.0));
        } else {
            ui.set_min_height(40.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).color(c.text).size(14.0));
                ui.label(RichText::new(desc).color(c.dim).size(12.0));
            });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

pub(crate) fn separator(ui: &mut Ui, c: &Colors) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, c.card_line));
}

/// Plugin card header: icon, name and description, and its on/off switch if it has one.
/// Returns whether the switch changed.
fn plugin_head(ui: &mut Ui, c: &Colors, g: char, rgb: [u8; 3], title: &str, desc: &str, on: Option<&mut bool>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(8), Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        ui.painter().text(r.center(), Align2::CENTER_CENTER, g, icon_font(16.0), Color32::WHITE);
        ui.add_space(4.0);
        let text_w = ui.available_width() - if on.is_some() { 64.0 } else { 0.0 };
        ui.vertical(|ui| {
            ui.set_width(text_w);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).color(c.text).size(14.5).strong());
            ui.label(RichText::new(desc).color(c.dim).size(12.0));
        });
        if let Some(on) = on {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| changed = toggle(ui, on).changed());
        }
    });
    changed
}

/// A Windows 11 style on/off switch.
fn toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let size = vec2(40.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let dark = ui.visuals().dark_mode;
    let accent = style::accent(dark);
    let off_line = if dark { Color32::from_gray(160) } else { Color32::from_gray(110) };
    let fill = style::mix(Color32::TRANSPARENT, accent, t);
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(10), fill, Stroke::new(1.0, style::mix(off_line, accent, t)), egui::StrokeKind::Inside);
    let knob_r = if resp.hovered() { 6.5 } else { 5.5 };
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    let knob = style::mix(off_line, style::on_accent(accent), t);
    painter.circle_filled(pos2(x, rect.center().y), knob_r, knob);
    resp
}

fn prefix_edit(ui: &mut Ui, value: &mut String) -> bool {
    ui.add_sized([70.0, 28.0], egui::TextEdit::singleline(value).align(Align2::CENTER_CENTER)).changed()
}

fn keycap(ui: &mut Ui, c: &Colors, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.5), c.text);
    let (r, _) = ui.allocate_exact_size(g.size() + vec2(16.0, 10.0), Sense::hover());
    ui.painter().rect(r, CornerRadius::same(5), c.bg, Stroke::new(1.0, c.card_line), egui::StrokeKind::Inside);
    // A slightly heavier bottom edge, like a real key.
    ui.painter().line_segment([r.left_bottom() + vec2(3.0, -0.5), r.right_bottom() + vec2(-3.0, -0.5)], Stroke::new(1.5, c.card_line));
    ui.painter().galley(r.center() - g.size() / 2.0, g, c.text);
}

pub(crate) fn win_key_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
    unsafe { (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0 || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0 }
}

pub(crate) fn is_function_key(key: Key) -> bool {
    let n = key.name();
    n.len() >= 2 && n.starts_with('F') && n[1..].chars().all(|c| c.is_ascii_digit())
}

/// egui sends Alt, Ctrl, Shift and Win on their own as key presses too.
/// A recorder skips them and waits for the key that goes with them.
pub(crate) fn is_modifier_key(key: Key) -> bool {
    matches!(
        key,
        Key::AltLeft
            | Key::AltRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

/// "Ctrl+Alt+K" from a key press, or None for a lone modifier.
pub(crate) fn hotkey_text(key: Key, mods: egui::Modifiers) -> Option<String> {
    if is_modifier_key(key) {
        return None;
    }
    let name = match key {
        Key::Space => "Space".to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Tab => "Tab".to_string(),
        Key::Backtick => "Backquote".to_string(),
        Key::Minus => "Minus".to_string(),
        Key::Equals => "Equal".to_string(),
        Key::Comma => "Comma".to_string(),
        Key::Period => "Period".to_string(),
        Key::Slash => "Slash".to_string(),
        Key::Semicolon => "Semicolon".to_string(),
        Key::OpenBracket => "BracketLeft".to_string(),
        Key::CloseBracket => "BracketRight".to_string(),
        Key::Backslash => "Backslash".to_string(),
        k => k.name().to_string(),
    };
    let mut parts = Vec::new();
    if mods.ctrl {
        parts.push("Ctrl");
    }
    if mods.alt {
        parts.push("Alt");
    }
    if mods.shift {
        parts.push("Shift");
    }
    if win_key_down() {
        parts.push("Win");
    }
    let mut s = parts.join("+");
    if !s.is_empty() {
        s.push('+');
    }
    s.push_str(&name);
    Some(s)
}

/// `kitje --settings`
pub fn run(row: Option<String>) {
    // The interface language from the settings, before the title is used to find or name the window.
    let _ = config::get();
    if !win::acquire_mutex("settings") {
        win::focus_window_titled(&title());
        return;
    }
    let viewport = egui::ViewportBuilder::default()
        .with_title(title())
        .with_app_id("kitje-settings")
        .with_inner_size([860.0, 620.0])
        .with_min_inner_size([680.0, 460.0]);
    // On the launcher's glass with kitje's own title bar (#59); eframe and the system's title
    // bar where that cannot start.
    if crate::window_loop::wanted() {
        use crate::window_loop::{self, Error, Show};
        let glass = viewport.clone().with_decorations(false).with_transparent(true);
        let row = row.clone();
        match window_loop::run("settings window", glass, Show::CentredAfterFirstFrame, move |ctx, hwnd| Settings::new(ctx, Some(hwnd), row.as_deref())) {
            Ok(()) => return,
            Err(Error::Fatal(e)) => {
                crate::trace(&format!("settings window: {e}"));
                return;
            }
            Err(Error::Unavailable(e)) => crate::trace(&format!("Direct3D composition unavailable ({e}); using OpenGL")),
        }
    }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, centered: true, ..Default::default() };
    let _ = eframe::run_native("kitje-settings", options, Box::new(move |cc| Ok(Box::new(Settings::from_eframe(cc, row.as_deref())))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_modifier_is_not_a_hotkey() {
        let alt = egui::Modifiers { alt: true, ..Default::default() };
        let ctrl = egui::Modifiers { ctrl: true, ..Default::default() };
        assert_eq!(hotkey_text(Key::AltLeft, alt), None);
        assert_eq!(hotkey_text(Key::AltRight, alt), None);
        assert_eq!(hotkey_text(Key::ControlLeft, ctrl), None);
        assert_eq!(hotkey_text(Key::ShiftLeft, egui::Modifiers::SHIFT), None);
        assert_eq!(hotkey_text(Key::SuperLeft, egui::Modifiers::NONE), None);
    }

    #[test]
    fn the_key_after_a_modifier_is_the_hotkey() {
        let alt = egui::Modifiers { alt: true, ..Default::default() };
        let ctrl = egui::Modifiers { ctrl: true, ..Default::default() };
        assert_eq!(hotkey_text(Key::Space, alt).as_deref(), Some("Alt+Space"));
        assert_eq!(hotkey_text(Key::Space, ctrl).as_deref(), Some("Ctrl+Space"));
        assert!(tray::parse_hotkey("Alt+Space").is_some());
    }
}
