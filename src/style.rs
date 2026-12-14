//! Fonts and colours shared by the launcher and kitje's other windows.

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

pub const BOLD_FAMILY: &str = "bold";
pub const CODE_FAMILY: &str = "code";

/// Semibold text (Segoe UI Semibold, Microsoft YaHei Bold), for titles.
pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD_FAMILY.into()))
}

/// Monospaced text (Cascadia Mono, else Consolas), for things to type.
pub fn code_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(CODE_FAMILY.into()))
}

/// Segoe UI (Variable when present) for Latin text, Microsoft YaHei UI for Chinese, and
/// Segoe Fluent Icons for glyphs; also the semibold and monospaced families above. Memory-
/// mapped, so only the glyphs drawn are paged in. A family whose fonts are missing falls back
/// to the normal text fonts, so drawing never panics.
pub fn install_fonts(ctx: &egui::Context) {
    let fonts_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()) + r"\Fonts\";
    let mut defs = egui::FontDefinitions::default();
    // (name, family it belongs to, files to try in order)
    let candidates: &[(&str, &str, &[(&str, u32)])] = &[
        ("segoe", "text", &[("segoeui.ttf", 0)]),
        ("yahei", "text", &[("msyh.ttc", 1), ("msyh.ttf", 0)]),
        (ICON_FAMILY, ICON_FAMILY, &[("SegoeIcons.ttf", 0), ("segmdl2.ttf", 0)]),
        ("segoe-semibold", BOLD_FAMILY, &[("seguisb.ttf", 0)]),
        ("yahei-bold", BOLD_FAMILY, &[("msyhbd.ttc", 1), ("msyhbd.ttf", 0)]),
        ("mono", CODE_FAMILY, &[("CascadiaMono.ttf", 0), ("consola.ttf", 0)]),
    ];
    let mut loaded: std::collections::HashMap<&str, Vec<String>> = Default::default();
    for (name, family, files) in candidates {
        for (file, index) in files.iter() {
            let Ok(f) = std::fs::File::open(format!("{fonts_dir}{file}")) else { continue };
            let Ok(map) = (unsafe { memmap2::Mmap::map(&f) }) else { continue };
            let map: &'static memmap2::Mmap = Box::leak(Box::new(map));
            let bytes: &'static [u8] = &map[..];
            let mut data = egui::FontData::from_static(bytes);
            data.index = *index;
            defs.font_data.insert(name.to_string(), std::sync::Arc::new(data));
            loaded.entry(family).or_default().push(name.to_string());
            break;
        }
    }
    let text_fonts = loaded.remove("text").unwrap_or_default();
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
    let proportional = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // Icons have no fallback but the text fonts; the others fall back to them after their own.
    let icons = loaded.remove(ICON_FAMILY).unwrap_or_default();
    defs.families.insert(
        FontFamily::Name(ICON_FAMILY.into()),
        if icons.is_empty() { proportional.clone() } else { icons },
    );
    for family in [BOLD_FAMILY, CODE_FAMILY] {
        let mut list = loaded.remove(family).unwrap_or_default();
        if family == CODE_FAMILY {
            // Chinese in code examples still needs YaHei.
            list.extend(text_fonts.iter().filter(|n| *n != "segoe").cloned());
        }
        list.extend(proportional.iter().cloned());
        defs.families.insert(FontFamily::Name(family.into()), list);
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
