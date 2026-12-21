//! Fonts and colours shared by the launcher and kitje's other windows.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once};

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

/// Windows' default accent (blue) in its seven shades, as `win::accent_shades` gives them.
const DEFAULT_SHADES: [[u8; 3]; 7] =
    [[0x99, 0xEB, 0xFF], [0x4C, 0xC2, 0xFF], [0x00, 0x91, 0xF8], [0x00, 0x78, 0xD4], [0x00, 0x67, 0xC0], [0x00, 0x3E, 0x92], [0x00, 0x1A, 0x68]];

/// The accent's shades, read once and again after Windows' colours change.
static SHADES: Mutex<Option<[[u8; 3]; 7]>> = Mutex::new(None);
/// Counts changes to Windows' colours (`theme_changed`).
static THEME_GENERATION: AtomicU64 = AtomicU64::new(0);
/// Windows that repaint when Windows' colours change.
static FOLLOWERS: Mutex<Vec<egui::Context>> = Mutex::new(Vec::new());
static WATCHING: Once = Once::new();

fn shades() -> [[u8; 3]; 7] {
    let mut cached = SHADES.lock().unwrap_or_else(|e| e.into_inner());
    *cached.get_or_insert_with(|| {
        win::accent_shades().unwrap_or_else(|| match win::accent_color() {
            // Only the accent itself: lighter and darker mixes stand in for Windows' shades.
            Some(base) => {
                let base = Color32::from_rgb(base[0], base[1], base[2]);
                let shade = |to: Color32, t: f32| {
                    let c = mix(base, to, t);
                    [c.r(), c.g(), c.b()]
                };
                [
                    shade(Color32::WHITE, 0.7),
                    shade(Color32::WHITE, 0.45),
                    shade(Color32::WHITE, 0.2),
                    [base.r(), base.g(), base.b()],
                    shade(Color32::BLACK, 0.15),
                    shade(Color32::BLACK, 0.4),
                    shade(Color32::BLACK, 0.65),
                ]
            }
            None => DEFAULT_SHADES,
        })
    })
}

/// The accent colour for a dark or light window: like Windows' own controls, a lighter shade
/// (Light2) on dark and a darker one (Dark1) on light, so it stands out from either.
pub fn accent(dark: bool) -> Color32 {
    let [r, g, b] = shades()[if dark { 1 } else { 4 }];
    Color32::from_rgb(r, g, b)
}

/// Text and glyphs drawn on `accent`: white or black, whichever reads better on it.
pub fn on_accent(accent: Color32) -> Color32 {
    let lin = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let l = 0.2126 * lin(accent.r()) + 0.7152 * lin(accent.g()) + 0.0722 * lin(accent.b());
    // Contrast against white, (1.05) / (l + 0.05), against that of black, (l + 0.05) / 0.05.
    if 1.05 * 0.05 >= (l + 0.05) * (l + 0.05) { Color32::WHITE } else { Color32::BLACK }
}

/// `c` at alpha `a` (0–255), whatever its own alpha.
pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Use `visuals` from now on. egui keeps a light and a dark style and picks one by the system's
/// mode, which can differ from kitje's theme setting: pin the theme, then set its visuals.
pub fn set_visuals(ctx: &egui::Context, visuals: egui::Visuals) {
    let theme = if visuals.dark_mode { egui::Theme::Dark } else { egui::Theme::Light };
    ctx.set_theme(theme);
    ctx.set_visuals_of(theme, visuals);
}

/// Have `ctx` repaint when Windows' accent colour or light/dark mode changes, so the window
/// can follow (`theme_changed`). Watches from the first call on.
pub fn follow_system(ctx: &egui::Context) {
    FOLLOWERS.lock().unwrap_or_else(|e| e.into_inner()).push(ctx.clone());
    WATCHING.call_once(|| {
        win::watch_theme(|| {
            *SHADES.lock().unwrap_or_else(|e| e.into_inner()) = None;
            THEME_GENERATION.fetch_add(1, Ordering::Relaxed);
            for ctx in FOLLOWERS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                ctx.request_repaint();
            }
        })
    });
}

/// How many times Windows' colours have changed so far.
pub fn theme_generation() -> u64 {
    THEME_GENERATION.load(Ordering::Relaxed)
}

/// Whether Windows' colours changed since `seen`, which it then brings up to date.
pub fn theme_changed(seen: &mut u64) -> bool {
    let now = theme_generation();
    std::mem::replace(seen, now) != now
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb([r, g, b]: [u8; 3]) -> Color32 {
        Color32::from_rgb(r, g, b)
    }

    #[test]
    fn text_on_the_default_accent_is_black_on_dark_and_white_on_light() {
        // As on Windows' own accent buttons: Light2 with black text, Dark1 with white.
        assert_eq!(on_accent(rgb(DEFAULT_SHADES[1])), Color32::BLACK);
        assert_eq!(on_accent(rgb(DEFAULT_SHADES[4])), Color32::WHITE);
    }

    #[test]
    fn text_on_a_light_accent_is_black() {
        assert_eq!(on_accent(Color32::from_rgb(255, 185, 0)), Color32::BLACK); // yellow
        assert_eq!(on_accent(Color32::from_rgb(0, 40, 90)), Color32::WHITE); // navy
    }

    #[test]
    fn a_change_is_seen_once() {
        let mut seen = theme_generation();
        assert!(!theme_changed(&mut seen));
        THEME_GENERATION.fetch_add(1, Ordering::Relaxed);
        assert!(theme_changed(&mut seen));
        assert!(!theme_changed(&mut seen));
    }
}
