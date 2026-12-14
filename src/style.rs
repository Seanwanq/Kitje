//! Fonts and colours shared by the launcher and the settings window.

use eframe::egui::{self, Color32, FontFamily, FontId};

use crate::config::Config;
use crate::win;

pub const ICON_FAMILY: &str = "icons";

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICON_FAMILY.into()))
}

pub fn is_dark(cfg: &Config) -> bool {
    match cfg.theme.to_ascii_lowercase().as_str() {
        "dark" => true,
        "light" => false,
        _ => win::system_prefers_dark(),
    }
}

pub fn accent() -> Color32 {
    win::accent_color()
        .map(|[r, g, b]| Color32::from_rgb(r, g, b))
        .unwrap_or(Color32::from_rgb(10, 132, 255))
}

/// Segoe UI (Variable when present) for Latin text, Microsoft YaHei UI for Chinese, and
/// Segoe Fluent Icons for glyphs. Memory-mapped, so only the glyphs drawn are paged in.
pub fn install_fonts(ctx: &egui::Context) {
    let fonts_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()) + r"\Fonts\";
    let mut defs = egui::FontDefinitions::default();
    let mut text_fonts = Vec::new();
    let candidates: &[(&str, &[(&str, u32)])] = &[
        ("segoe", &[("segoeui.ttf", 0)]),
        ("yahei", &[("msyh.ttc", 1), ("msyh.ttf", 0)]),
        (ICON_FAMILY, &[("SegoeIcons.ttf", 0), ("segmdl2.ttf", 0)]),
    ];
    for (name, files) in candidates {
        for (file, index) in files.iter() {
            let Ok(f) = std::fs::File::open(format!("{fonts_dir}{file}")) else { continue };
            let Ok(map) = (unsafe { memmap2::Mmap::map(&f) }) else { continue };
            let map: &'static memmap2::Mmap = Box::leak(Box::new(map));
            let bytes: &'static [u8] = &map[..];
            let mut data = egui::FontData::from_static(bytes);
            data.index = *index;
            defs.font_data.insert(name.to_string(), std::sync::Arc::new(data));
            if *name == ICON_FAMILY {
                defs.families.insert(FontFamily::Name(ICON_FAMILY.into()), vec![name.to_string()]);
            } else {
                text_fonts.push(name.to_string());
            }
            break;
        }
    }
    if !defs.families.contains_key(&FontFamily::Name(ICON_FAMILY.into())) {
        // No icon font (very old Windows): fall back to the text fonts so drawing never panics.
        let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
        defs.families.insert(FontFamily::Name(ICON_FAMILY.into()), fallback);
    }
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = defs.families.entry(family.clone()).or_default();
        let insert_at = if family == FontFamily::Proportional { 0 } else { list.len() };
        for (k, name) in text_fonts.iter().enumerate() {
            if family == FontFamily::Monospace && name == "segoe" {
                continue;
            }
            list.insert((insert_at + k).min(list.len()), name.clone());
        }
    }
    ctx.set_fonts(defs);
}

/// Linear blend of two colours.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Ease-out cubic.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}
