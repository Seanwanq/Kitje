//! Shell icons (the same ones Explorer shows), loaded on a background thread.
//!
//! Icons are asked for at exactly the size they are drawn in physical pixels, so the shell
//! picks the frame made for small sizes and nothing is scaled on the GPU (issue #8).

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, vec2};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
    HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromIDList, SHCreateItemFromParsingName, SHSimpleIDListFromPath,
    SIIGBF_ICONONLY,
};
use windows::core::HSTRING;

use crate::everything::Kind;

/// Side of a result icon in logical points.
pub const ICON_PT: f32 = 30.0;

/// Side of a result icon in physical pixels at this display scale.
pub fn pixel_size(pixels_per_point: f32) -> u32 {
    (ICON_PT * pixels_per_point).round() as u32
}

/// Where to draw an icon centred near `center`: exactly `pixel_size` physical pixels square,
/// starting on a physical pixel, so the texture maps 1:1 onto the screen.
pub fn icon_rect(center: Pos2, pixels_per_point: f32) -> Rect {
    pixel_rect(center, pixel_size(pixels_per_point), pixels_per_point)
}

/// Where to draw an icon of `px` physical pixels centred near `center`, starting on a physical
/// pixel, so the texture maps 1:1 onto the screen (`icon_rect` for any size).
pub fn pixel_rect(center: Pos2, px: u32, pixels_per_point: f32) -> Rect {
    let side = px as f32 / pixels_per_point;
    let min = center - vec2(side, side) / 2.0;
    let snap = |v: f32| (v * pixels_per_point).round() / pixels_per_point;
    Rect::from_min_size(Pos2::new(snap(min.x), snap(min.y)), vec2(side, side))
}

struct Job {
    key: String,
    path: String,
    /// Ask by file type only (fast, no disk access).
    generic: bool,
    folder: bool,
    /// Side in physical pixels.
    px: u32,
}

enum Slot {
    Pending,
    Ready(TextureHandle),
    Missing,
}

pub struct Icons {
    tx: Sender<Job>,
    rx: Receiver<(String, Option<ColorImage>)>,
    cache: HashMap<String, Slot>,
    /// The size the cache holds; a new display scale empties it.
    px: u32,
}

impl Icons {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, job_rx) = channel::<Job>();
        let (done_tx, rx) = channel();
        std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                }
                while let Ok(job) = job_rx.recv() {
                    let img = load(&job);
                    if done_tx.send((job.key, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("spawn icon thread");
        Self { tx, rx, cache: HashMap::new(), px: 0 }
    }

    /// Pick up icons the worker has finished.
    pub fn poll(&mut self, ctx: &egui::Context) {
        for (key, img) in self.rx.try_iter() {
            // Finished after the display scale changed: not needed any more.
            if !self.cache.contains_key(&key) {
                continue;
            }
            let slot = match img {
                Some(img) => Slot::Ready(ctx.load_texture(&key, img, TextureOptions::LINEAR)),
                None => Slot::Missing,
            };
            self.cache.insert(key, slot);
        }
    }

    /// The icon for a result at `px` physical pixels, or None while it is still loading.
    pub fn get(&mut self, path: &str, kind: Kind, px: u32) -> Option<egui::TextureId> {
        if px != self.px {
            self.cache.clear();
            self.px = px;
        }
        let (key, generic) = key_for(path, kind, px);
        if let Some(slot) = self.cache.get(&key) {
            return match slot {
                Slot::Ready(t) => Some(t.id()),
                _ => None,
            };
        }
        if self.cache.len() > 600 {
            self.cache.retain(|_, s| matches!(s, Slot::Pending));
        }
        self.cache.insert(key.clone(), Slot::Pending);
        let _ = self.tx.send(Job { key, path: path.to_string(), generic, folder: kind == Kind::Folder, px });
        None
    }
}

fn extension(path: &str) -> String {
    let name = path.rsplit('\\').next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

/// Cache key, and whether the icon is just the file type's. Executables, shortcuts and
/// folders have their own icons; other files share their type's icon.
fn key_for(path: &str, kind: Kind, px: u32) -> (String, bool) {
    let ext = extension(path);
    let own = matches!(kind, Kind::App | Kind::Folder)
        || matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "appref-ms" | "msc" | "cpl" | "scr" | "dll");
    if own { (format!("{}@{px}", path.to_lowercase()), false) } else { (format!("*.{ext}@{px}"), true) }
}

/// A shell item to ask for the icon.
fn shell_item(job: &Job) -> Option<IShellItemImageFactory> {
    unsafe {
        if job.path.starts_with("shell:") || job.folder {
            // AppsFolder entries and folders: parse the name (a simple ID list carries no
            // folder attribute, so a folder would get a file's icon).
            return SHCreateItemFromParsingName(&HSTRING::from(job.path.as_str()), None).ok();
        }
        // Files: a simple ID list built from the path, without touching the disk. For a
        // file type any name with its extension will do, even one that doesn't exist.
        let path = if job.generic { format!("C:\\x.{}", extension(&job.path)) } else { job.path.clone() };
        let pidl = SHSimpleIDListFromPath(&HSTRING::from(path.as_str()));
        if pidl.is_null() {
            return None;
        }
        let item = SHCreateItemFromIDList(pidl).ok();
        CoTaskMemFree(Some(pidl as *const c_void));
        item
    }
}

fn load(job: &Job) -> Option<ColorImage> {
    let factory = shell_item(job)?;
    unsafe {
        let n = job.px as i32;
        // No SIIGBF_BIGGERSIZEOK: let the shell pick the frame for this size and scale it.
        let hbm = factory.GetImage(SIZE { cx: n, cy: n }, SIIGBF_ICONONLY).ok()?;
        let pixels = bitmap_pixels(hbm);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        let (w, h, buf) = pixels?;
        // Measured (issue #8): SIIGBF_ICONONLY gives straight alpha, not premultiplied.
        Some(ColorImage::from_rgba_unmultiplied([w, h], &buf))
    }
}

/// 32-bit RGBA pixels of a bitmap; alpha is set opaque if the bitmap has none.
unsafe fn bitmap_pixels(hbm: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(HGDIOBJ(hbm.0), size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut c_void)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, hbm, 0, h as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        let has_alpha = buf.chunks_exact(4).any(|p| p[3] != 0);
        for p in buf.chunks_exact_mut(4) {
            p.swap(0, 2); // BGRA -> RGBA
            if !has_alpha {
                p[3] = 255;
            }
        }
        Some((w as usize, h as usize, buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn asks_for_the_exact_physical_size() {
        assert_eq!(pixel_size(1.0), 30);
        assert_eq!(pixel_size(1.25), 38);
        assert_eq!(pixel_size(1.5), 45);
        assert_eq!(pixel_size(2.0), 60);
    }

    #[test]
    fn icon_rect_covers_whole_physical_pixels() {
        for ppp in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            for center in [pos2(35.0, 98.0), pos2(35.0, 98.2), pos2(35.3, 151.75)] {
                let r = icon_rect(center, ppp);
                let px = pixel_size(ppp) as f32;
                assert!((r.width() * ppp - px).abs() < 1e-3, "width at {ppp}");
                assert!((r.height() * ppp - px).abs() < 1e-3, "height at {ppp}");
                for v in [r.min.x * ppp, r.min.y * ppp] {
                    assert!((v - v.round()).abs() < 1e-3, "{v} not on a pixel at {ppp}");
                }
                // Snapping moves each edge by at most half a physical pixel.
                assert!((r.center() - center).length() < 1.0 / ppp, "moved too far");
            }
        }
    }

    #[test]
    fn pixel_rect_covers_whole_physical_pixels_at_any_size() {
        for ppp in [1.0f32, 1.25, 1.5, 1.75] {
            let px = (72.0 * ppp).round() as u32;
            let r = pixel_rect(pos2(280.0, 123.3), px, ppp);
            assert!((r.width() * ppp - px as f32).abs() < 1e-3, "width at {ppp}");
            for v in [r.min.x * ppp, r.min.y * ppp] {
                assert!((v - v.round()).abs() < 1e-3, "{v} not on a pixel at {ppp}");
            }
        }
    }

    #[test]
    fn cache_keys_depend_on_size() {
        let a = key_for(r"C:\a\report.txt", Kind::File, 30);
        let b = key_for(r"C:\b\notes.TXT", Kind::File, 30);
        let c = key_for(r"C:\a\report.txt", Kind::File, 38);
        assert_eq!(a, b, "plain files share their type's icon");
        assert_ne!(a.0, c.0, "another size is another icon");
        let exe = key_for(r"C:\x\cmd.exe", Kind::File, 30);
        let other_exe = key_for(r"C:\y\git.exe", Kind::File, 30);
        assert_ne!(exe.0, other_exe.0, "programs have their own icons");
        assert!(!exe.1);
    }

    /// Loads real icons from the shell. Run by hand: `cargo test icons -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn loads_real_icons_at_the_requested_size() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let windir = std::env::var("WINDIR").unwrap();
        let start_menu = format!(r"{}\Microsoft\Windows\Start Menu\Programs", std::env::var("ProgramData").unwrap());
        let lnk = std::fs::read_dir(&start_menu)
            .unwrap()
            .flatten()
            .map(|e| e.path().to_string_lossy().to_string())
            .find(|p| p.to_lowercase().ends_with(".lnk"))
            .expect("a shortcut in the Start menu");
        for (path, kind) in [
            (format!(r"{windir}\System32\cmd.exe"), Kind::File),
            ("x.txt".to_string(), Kind::File),
            (windir.clone(), Kind::Folder),
            (lnk, Kind::File),
            ("shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".to_string(), Kind::App),
        ] {
            let (_, generic) = key_for(&path, kind, 30);
            let job = Job { key: String::new(), path: path.clone(), generic, folder: kind == Kind::Folder, px: 38 };
            let t = std::time::Instant::now();
            let img = load(&job).unwrap_or_else(|| panic!("no icon for {path}"));
            println!("{path}: {:?} in {:.2} ms", img.resolution(), t.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(img.resolution(), [38, 38], "{path}");
            assert!(img.pixels().iter().any(|p| p.a() > 0), "{path} is empty");
            if path.ends_with(".lnk") {
                // A simple ID list gives the shortcut the same icon as parsing its name.
                let parsed = load(&Job { folder: true, ..job }).unwrap();
                assert_eq!(img.as_raw(), parsed.as_raw(), "{path}");
            }
        }
    }
}
