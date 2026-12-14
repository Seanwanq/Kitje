//! The settings window: `kitje.exe --settings`, a separate small process so the launcher stays
//! lean. Every change is saved at once and the running launcher is told to reload.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Key, Layout, Margin, RichText, Sense, Stroke, Ui, pos2, vec2,
};

use crate::config::{self, Config, Engine};
use crate::i18n::{Lang, t};
use crate::item::glyph;
use crate::style::{self, icon_font};
use crate::{ipc, tray, win};

pub const TITLE: &str = "kitje 设置";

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
    (Page::General, glyph::SETTINGS, "通用"),
    (Page::Language, glyph::LANGUAGE, "语言和区域"),
    (Page::Appearance, glyph::PERSONALIZE, "外观"),
    (Page::Plugins, glyph::APPS, "插件"),
    (Page::Web, glyph::GLOBE, "网页搜索"),
    (Page::Files, glyph::FOLDER, "文件搜索"),
    (Page::About, glyph::INFO, "关于"),
];

struct Colors {
    bg: Color32,
    side: Color32,
    card: Color32,
    card_line: Color32,
    text: Color32,
    dim: Color32,
    accent: Color32,
    nav_sel: Color32,
}

impl Colors {
    fn new(dark: bool) -> Self {
        let accent = style::accent();
        if dark {
            Self {
                bg: Color32::from_rgb(32, 32, 35),
                side: Color32::from_rgb(28, 28, 31),
                card: Color32::from_rgb(43, 43, 47),
                card_line: Color32::from_rgb(55, 55, 60),
                text: Color32::from_rgb(236, 236, 240),
                dim: Color32::from_rgb(160, 160, 168),
                accent,
                nav_sel: Color32::from_rgb(50, 50, 55),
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
                nav_sel: Color32::from_rgb(222, 222, 228),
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
    recording: bool,
    hotkey_error: Option<String>,
    autostart: bool,
    exclude_text: String,
    status: Option<(String, Instant)>,
}

impl Settings {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        style::install_fonts(&cc.egui_ctx);
        let cfg = config::reload();
        let dark = style::is_dark(&cfg);
        let s = Self {
            exclude_text: cfg.exclude.join("\n"),
            saved: cfg.clone(),
            cfg,
            changed_at: None,
            page: Page::General,
            colors: Colors::new(dark),
            dark,
            recording: false,
            hotkey_error: None,
            autostart: win::autostart_enabled(),
            status: None,
        };
        s.apply_style(&cc.egui_ctx);
        s
    }

    fn apply_style(&self, ctx: &egui::Context) {
        let c = &self.colors;
        let mut visuals = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.panel_fill = c.bg;
        visuals.window_fill = c.card;
        visuals.extreme_bg_color = if self.dark { Color32::from_rgb(30, 30, 33) } else { Color32::WHITE };
        visuals.selection.bg_fill = c.accent;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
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
        ctx.set_visuals(visuals);
        ctx.global_style_mut(|s| {
            s.spacing.item_spacing = vec2(8.0, 8.0);
            s.spacing.button_padding = vec2(12.0, 5.0);
            s.spacing.interact_size.y = 30.0;
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        });
    }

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
                self.saved = cfg;
                self.status = Some((
                    if reloaded { "已保存，立即生效".into() } else { "已保存（kitje 未运行，下次启动生效）".into() },
                    Instant::now(),
                ));
            }
            Err(e) => self.status = Some((format!("保存失败：{e}"), Instant::now())),
        }
        let dark = style::is_dark(&self.cfg);
        if dark != self.dark {
            self.dark = dark;
            self.colors = Colors::new(dark);
            self.apply_style(ctx);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let c = &self.colors;
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(8), c.accent);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph::SEARCH, icon_font(14.0), Color32::WHITE);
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
            ui.painter().text(pos2(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, *label, FontId::proportional(14.0), c.text);
            if resp.clicked() {
                self.page = *page;
                self.recording = false;
            }
            ui.add_space(2.0);
        }
    }

    fn content(&mut self, ui: &mut Ui) {
        let title = PAGES.iter().find(|(p, ..)| *p == self.page).map(|(_, _, l)| *l).unwrap_or("");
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
            row(ui, &c, "快捷键", "打开和关闭 kitje 的全局快捷键", |ui| self.hotkey_control(ui));
            if let Some(e) = &self.hotkey_error {
                ui.label(RichText::new(e).color(Color32::from_rgb(230, 80, 70)).size(12.5));
            }
        });
        card(ui, &c, |ui| {
            row(ui, &c, "开机时启动", "登录 Windows 后在托盘中待命", |ui| {
                if toggle(ui, &mut self.autostart).changed() {
                    win::set_autostart(self.autostart);
                    ipc::send(ipc::Msg::Reload);
                }
            });
            separator(ui, &c);
            row(ui, &c, "失去焦点时隐藏", "点到别的窗口时自动收起", |ui| {
                if toggle(ui, &mut self.cfg.hide_on_blur).changed() {
                    self.mark_changed();
                }
            });
            separator(ui, &c);
            row(ui, &c, "拼音匹配", "用全拼或首字母找应用、窗口和命令，例如 wx 找到微信", |ui| {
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
                    egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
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
                        self.hotkey_error = Some("需要至少一个修饰键（Ctrl、Alt 或 Win），或者 F1–F24".into());
                    }
                }
            }
            let resp = ui.add(egui::Button::new(RichText::new("请按下新的快捷键…  Esc 取消").color(self.colors.accent)));
            if resp.clicked_elsewhere() {
                self.recording = false;
            }
            ui.ctx().request_repaint();
        } else {
            let resp = ui.add(egui::Button::new("更改"));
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
            row(ui, &c, "主题", "深色、浅色，或跟随 Windows", |ui| {
                for (v, label) in [("light", "浅色"), ("dark", "深色"), ("auto", "跟随系统")] {
                    if ui.selectable_label(self.cfg.theme == v, label).clicked() && self.cfg.theme != v {
                        self.cfg.theme = v.into();
                        changed = true;
                    }
                }
            });
            separator(ui, &c);
            row(ui, &c, "动画", "窗口淡入、高度变化、选中项滑动", |ui| {
                changed |= toggle(ui, &mut self.cfg.animations).changed();
            });
        });
        card(ui, &c, |ui| {
            row(ui, &c, "窗口宽度", "搜索框的宽度（像素）", |ui| {
                changed |= ui.add(egui::Slider::new(&mut self.cfg.width, 480.0..=1200.0).step_by(10.0).integer()).changed();
            });
            separator(ui, &c);
            row(ui, &c, "最多显示结果", "列表最多几行（不含分组标题）", |ui| {
                changed |= ui.add(egui::Slider::new(&mut self.cfg.max_results, 3..=20)).changed();
            });
            separator(ui, &c);
            row(ui, &c, "最多显示应用", "其中最多几行是应用", |ui| {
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
            changed |= plugin_head(ui, &c, glyph::CALC, [255, 149, 0], "计算器与单位换算", "直接输入算式：2^10、sqrt(2)*3、sin(30°)、10 km to mi、255 to hex、100 f to c", None);
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::MONEY, [48, 176, 82], "汇率换算", "100 usd to cny、50 欧元换人民币、$20。汇率每 12 小时从 open.er-api.com 下载一次，不发送搜索内容", Some(&mut self.cfg.currency));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::POWER, [255, 69, 58], "系统命令", "锁屏、睡眠、休眠、关机、重启、注销、清空回收站。关机类命令需要按两次 Enter 确认", Some(&mut self.cfg.system_commands));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::SETTINGS, [120, 120, 128], "Windows 设置与系统工具", "蓝牙、显示、WLAN、默认应用、环境变量、设备管理器、注册表……", Some(&mut self.cfg.settings_pages));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::WINDOW, [175, 82, 222], "窗口切换", "搜索时列出匹配的已打开窗口；输入前缀列出全部窗口", Some(&mut self.cfg.windows));
            separator(ui, &c);
            row(ui, &c, "前缀", "例如 “<” 或 “<chrome”", |ui| changed |= prefix_edit(ui, &mut self.cfg.windows_prefix));
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::TERMINAL, [90, 90, 98], "命令行", "前缀后输入命令，Enter 在新控制台运行，Ctrl+Shift+Enter 以管理员身份运行", None);
            row(ui, &c, "前缀", "例如 “> ipconfig”", |ui| changed |= prefix_edit(ui, &mut self.cfg.shell_prefix));
            separator(ui, &c);
            row(ui, &c, "使用的 Shell", "", |ui| {
                for (v, label) in [("pwsh", "PowerShell 7"), ("powershell", "PowerShell"), ("cmd", "cmd")] {
                    if ui.selectable_label(self.cfg.shell == v, label).clicked() && self.cfg.shell != v {
                        self.cfg.shell = v.into();
                        changed = true;
                    }
                }
            });
        });
        card(ui, &c, |ui| {
            changed |= plugin_head(ui, &c, glyph::BOOK, [48, 176, 82], "词典", "前缀 + 空格 + 单词或中文，英汉互查（有道）。只有前缀后的文字会发送出去", Some(&mut self.cfg.dictionary));
            separator(ui, &c);
            row(ui, &c, "前缀", "例如 “d apple”、“d 苹果”", |ui| changed |= prefix_edit(ui, &mut self.cfg.dictionary_prefix));
        });
        if changed {
            self.mark_changed();
        }
    }

    fn page_web(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        let mut changed = false;
        card(ui, &c, |ui| {
            row(ui, &c, "在结果末尾提供网页搜索", "用默认搜索引擎搜索输入的内容", |ui| {
                changed |= toggle(ui, &mut self.cfg.web_fallback).changed();
            });
            separator(ui, &c);
            row(ui, &c, "默认搜索引擎", "", |ui| {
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
        });
        ui.add_space(4.0);
        ui.label(RichText::new("输入 “关键词 + 空格 + 内容” 直接用对应的引擎搜索，例如 “gh egui”。网址里的 {q} 会换成搜索内容。").color(c.dim).size(12.5));
        ui.add_space(4.0);
        card(ui, &c, |ui| {
            let mut remove = None;
            ui.horizontal(|ui| {
                ui.add_sized([70.0, 18.0], egui::Label::new(RichText::new("关键词").color(c.dim).size(12.5)));
                ui.add_sized([120.0, 18.0], egui::Label::new(RichText::new("名称").color(c.dim).size(12.5)));
                ui.label(RichText::new("网址").color(c.dim).size(12.5));
            });
            for (i, e) in self.cfg.engines.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= ui.add_sized([70.0, 28.0], egui::TextEdit::singleline(&mut e.keyword)).changed();
                    changed |= ui.add_sized([120.0, 28.0], egui::TextEdit::singleline(&mut e.name)).changed();
                    let w = ui.available_width() - 40.0;
                    changed |= ui.add_sized([w, 28.0], egui::TextEdit::singleline(&mut e.url)).changed();
                    if ui.add(egui::Button::new(RichText::new(glyph::DELETE.to_string()).font(icon_font(13.0))).frame(false)).on_hover_text("删除").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.cfg.engines.remove(i);
                changed = true;
            }
            ui.horizontal(|ui| {
                if ui.button("添加搜索引擎").clicked() {
                    self.cfg.engines.push(Engine { keyword: "".into(), name: "新引擎".into(), url: "https://example.com/search?q={q}".into() });
                    changed = true;
                }
                if ui.button("恢复默认").clicked() {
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
        card(ui, &c, |ui| {
            let running = win::everything_running();
            row(
                ui,
                &c,
                "Everything",
                if running { "正在运行，文件搜索可用" } else { "没有运行：kitje 需要 Everything 来搜索文件" },
                |ui| {
                    if running {
                        ui.label(RichText::new("● 运行中").color(Color32::from_rgb(48, 176, 82)));
                    } else if ui.button("启动 Everything").clicked() && !win::start_everything() {
                        win::open("https://www.voidtools.com/");
                    }
                },
            );
        });
        ui.add_space(4.0);
        ui.label(RichText::new("排除的路径：包含这些片段的文件不会出现在结果里，每行一个。").color(c.dim).size(12.5));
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
                if ui.button("恢复默认").clicked() {
                    self.exclude_text = config::DEFAULT_EXCLUDES.join("\n");
                    self.mark_changed();
                }
            });
        });
    }

    fn page_about(&mut self, ui: &mut Ui) {
        let c = Colors::new(self.dark);
        card(ui, &c, |ui| {
            row(ui, &c, &format!("kitje {}", env!("CARGO_PKG_VERSION")), "小巧的 Spotlight 式启动器，用 Everything 搜索文件", |ui| {
                if ui.button("打开设置文件夹").clicked() {
                    win::open(&config::dir().to_string_lossy());
                }
            });
        });
        ui.add_space(4.0);
        ui.label(RichText::new("快捷键").size(15.0).strong().color(c.text));
        card(ui, &c, |ui| {
            let keys: &[(&str, &str)] = &[
                ("Enter", "打开 / 运行 / 复制结果"),
                ("Ctrl+Enter", "在资源管理器中显示"),
                ("Ctrl+Shift+Enter", "以管理员身份运行"),
                ("Ctrl+Shift+C", "复制路径"),
                ("↑ ↓ / Tab", "选择"),
                ("Esc", "清空输入，再按一次收起"),
            ];
            for (i, (k, what)) in keys.iter().enumerate() {
                if i > 0 {
                    separator(ui, &c);
                }
                ui.horizontal(|ui| {
                    ui.add_sized([160.0, 24.0], egui::Label::new(RichText::new(*what).color(c.text)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| keycap(ui, &c, k));
                });
            }
        });
        ui.add_space(4.0);
        ui.label(RichText::new("小技巧").size(15.0).strong().color(c.text));
        card(ui, &c, |ui| {
            for tip in [
                "github.com 这类网址直接回车打开",
                "“gh 关键词” 在 GitHub 搜索，“bd 关键词” 在百度搜索，关键词可在“网页搜索”里改",
                "“< 关键词” 切换窗口，“> 命令” 运行命令行，“d 单词” 查词典",
                "常打开的文件和应用会越排越靠前",
            ] {
                ui.label(RichText::new(format!("•  {tip}")).color(c.text));
            }
        });
    }
}

impl eframe::App for Settings {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let c = Colors::new(self.dark);
        egui::Panel::left("nav")
            .exact_size(190.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(c.side))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(c.bg).inner_margin(Margin { left: 28, right: 12, top: 0, bottom: 0 }))
            .show(ui, |ui| {
                self.content(ui);
            });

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

fn card(ui: &mut Ui, c: &Colors, add: impl FnOnce(&mut Ui)) {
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
fn row(ui: &mut Ui, c: &Colors, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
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

fn separator(ui: &mut Ui, c: &Colors) {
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
    let accent = style::accent();
    let dark = ui.visuals().dark_mode;
    let off_line = if dark { Color32::from_gray(160) } else { Color32::from_gray(110) };
    let fill = style::mix(Color32::TRANSPARENT, accent, t);
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(10), fill, Stroke::new(1.0, style::mix(off_line, accent, t)), egui::StrokeKind::Inside);
    let knob_r = if resp.hovered() { 6.5 } else { 5.5 };
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    let knob = style::mix(off_line, Color32::WHITE, t);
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

fn win_key_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
    unsafe { (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0 || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0 }
}

fn is_function_key(key: Key) -> bool {
    let n = key.name();
    n.len() >= 2 && n.starts_with('F') && n[1..].chars().all(|c| c.is_ascii_digit())
}

/// "Ctrl+Alt+K" from a key press, or None for a lone modifier.
fn hotkey_text(key: Key, mods: egui::Modifiers) -> Option<String> {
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
pub fn run() {
    if !win::acquire_mutex("settings") {
        win::focus_window_titled(TITLE);
        return;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id("kitje-settings")
            .with_inner_size([860.0, 620.0])
            .with_min_inner_size([680.0, 460.0]),
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    };
    let _ = eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(Settings::new(cc)))));
}
