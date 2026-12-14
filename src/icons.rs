//! Shell icons (the same ones Explorer shows), loaded on a background thread.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
    HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::HSTRING;

use crate::everything::Kind;

struct Job {
    key: String,
    path: String,
    /// Ask by file type only (fast, no disk access).
    generic: bool,
    folder: bool,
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
                let list: Option<IImageList> = unsafe { SHGetImageList(SHIL_EXTRALARGE as i32).ok() };
                while let Ok(job) = job_rx.recv() {
                    let img = list.as_ref().and_then(|l| load(l, &job));
                    if done_tx.send((job.key, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("spawn icon thread");
        Self { tx, rx, cache: HashMap::new() }
    }

    /// Pick up icons the worker has finished.
    pub fn poll(&mut self, ctx: &egui::Context) {
        for (key, img) in self.rx.try_iter() {
            let slot = match img {
                Some(img) => Slot::Ready(ctx.load_texture(&key, img, TextureOptions::LINEAR)),
                None => Slot::Missing,
            };
            self.cache.insert(key, slot);
        }
    }

    /// The icon for a result, or None while it is still loading.
    pub fn get(&mut self, path: &str, kind: Kind) -> Option<egui::TextureId> {
        let (key, generic) = key_for(path, kind);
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
        let path = if generic && kind == Kind::File {
            // Any name with the right extension gives the type's icon.
            format!("x.{}", extension(path))
        } else {
            path.to_string()
        };
        let _ = self.tx.send(Job { key, path, generic, folder: kind == Kind::Folder });
        None
    }
}

fn extension(path: &str) -> String {
    let name = path.rsplit('\\').next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

/// Executables, shortcuts and folders have their own icons; other files share their type's icon.
fn key_for(path: &str, kind: Kind) -> (String, bool) {
    let ext = extension(path);
    let own = matches!(kind, Kind::App | Kind::Folder)
        || matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "appref-ms" | "msc" | "cpl" | "scr" | "dll");
    if own { (path.to_lowercase(), false) } else { (format!("*.{ext}"), true) }
}

fn load(list: &IImageList, job: &Job) -> Option<ColorImage> {
    if job.path.starts_with("shell:") {
        return load_shell_item(&job.path);
    }
    unsafe {
        let mut info = SHFILEINFOW::default();
        let mut flags = SHGFI_SYSICONINDEX;
        if job.generic {
            flags |= SHGFI_USEFILEATTRIBUTES;
        }
        let attrs = if job.folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
        let path = HSTRING::from(job.path.as_str());
        let r = SHGetFileInfoW(&path, attrs, Some(&mut info), size_of::<SHFILEINFOW>() as u32, flags);
        if r == 0 {
            return None;
        }
        let icon = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0).ok()?;
        let img = icon_to_image(icon);
        let _ = DestroyIcon(icon);
        img
    }
}

/// Icon of an AppsFolder entry (Store apps have no file to ask about).
fn load_shell_item(path: &str) -> Option<ColorImage> {
    unsafe {
        let name = HSTRING::from(path);
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&name, None).ok()?;
        let hbm = factory.GetImage(SIZE { cx: 48, cy: 48 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let pixels = bitmap_pixels(hbm);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        // The shell hands out premultiplied alpha here.
        let (w, h, buf) = pixels?;
        Some(ColorImage::from_rgba_premultiplied([w, h], &buf))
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

unsafe fn icon_to_image(icon: HICON) -> Option<ColorImage> {
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let result = bitmap_pixels(ii.hbmColor)
            .map(|(w, h, buf)| ColorImage::from_rgba_unmultiplied([w, h], &buf));
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
        result
    }
}
