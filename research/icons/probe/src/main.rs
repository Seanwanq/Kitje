//! Throwaway probe for kitje issue #8: dump shell icons the way kitje loads them and
//! simulate how they end up on screen under several sampling strategies.

use std::ffi::c_void;
use std::time::Instant;

use image::{Rgb, RgbImage, RgbaImage, imageops::FilterType};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
    HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItemImageFactory, KF_FLAG_DEFAULT,
    SHCreateItemFromIDList, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW, SHGetImageList, SHGetKnownFolderItem, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE,
    SHSimpleIDListFromPath, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIIGBF, SIIGBF_BIGGERSIZEOK,
    SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
use windows::core::{HSTRING, PWSTR};

// ---------- loading ----------

#[derive(Clone)]
struct Raw {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
    premult: bool,
}

unsafe fn bitmap_raw(hbm: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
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
                biHeight: -h,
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
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        Some((w as usize, h as usize, buf))
    }
}

fn load_list(list: &IImageList, path: &str, folder: bool, generic: bool) -> Option<Raw> {
    unsafe {
        let mut info = SHFILEINFOW::default();
        let mut flags = SHGFI_SYSICONINDEX;
        if generic {
            flags |= SHGFI_USEFILEATTRIBUTES;
        }
        let attrs: FILE_FLAGS_AND_ATTRIBUTES = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
        let p = HSTRING::from(path);
        if SHGetFileInfoW(&p, attrs, Some(&mut info), size_of::<SHFILEINFOW>() as u32, flags) == 0 {
            return None;
        }
        let icon = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0).ok()?;
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let r = bitmap_raw(ii.hbmColor);
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
        let _ = DestroyIcon(icon);
        r.map(|(w, h, rgba)| Raw { w, h, rgba, premult: false })
    }
}

fn factory_for(path: &str) -> Option<IShellItemImageFactory> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None).ok() }
}

/// A shell item for a path that need not exist (for "icon of this file type").
fn factory_simple_pidl(path: &str) -> Option<IShellItemImageFactory> {
    unsafe {
        let pidl = SHSimpleIDListFromPath(&HSTRING::from(path));
        if pidl.is_null() {
            return None;
        }
        let f = SHCreateItemFromIDList(pidl).ok();
        CoTaskMemFree(Some(pidl as *const c_void));
        f
    }
}

fn load_factory(f: &IShellItemImageFactory, size: i32, flags: SIIGBF) -> Option<Raw> {
    unsafe {
        let hbm = f.GetImage(SIZE { cx: size, cy: size }, flags).ok()?;
        let r = bitmap_raw(hbm);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        // Measured: with SIIGBF_ICONONLY this is the icon's own straight-alpha bitmap.
        r.map(|(w, h, rgba)| Raw { w, h, rgba, premult: false })
    }
}

fn take(r: windows::core::Result<PWSTR>) -> Option<String> {
    let p = r.ok()?;
    let s = unsafe { p.to_string().ok() };
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    s
}

fn apps() -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        loop {
            let mut batch: [Option<IShellItem>; 32] = Default::default();
            let mut fetched = 0u32;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            for item in batch.into_iter().take(fetched as usize).flatten() {
                if let (Some(n), Some(id)) =
                    (take(item.GetDisplayName(SIGDN_NORMALDISPLAY)), take(item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)))
                {
                    out.push((n, id));
                }
            }
        }
    }
    out
}

// ---------- image math (premultiplied, 0..1) ----------

#[derive(Clone)]
struct Img {
    w: usize,
    h: usize,
    p: Vec<[f32; 4]>,
}

impl Img {
    fn new(w: usize, h: usize) -> Self {
        Img { w, h, p: vec![[0.0; 4]; w * h] }
    }
    fn from_raw(r: &Raw) -> Self {
        let p = r
            .rgba
            .chunks_exact(4)
            .map(|c| {
                let a = c[3] as f32 / 255.0;
                let k = if r.premult { 1.0 / 255.0 } else { a / 255.0 };
                [c[0] as f32 * k, c[1] as f32 * k, c[2] as f32 * k, a]
            })
            .collect();
        Img { w: r.w, h: r.h, p }
    }
    fn get(&self, x: isize, y: isize) -> [f32; 4] {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.p[y * self.w + x]
    }
    fn bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        let (x0, y0) = (u.floor(), v.floor());
        let (fx, fy) = (u - x0, v - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let mut o = [0.0; 4];
        for (dx, dy, wgt) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
            let s = self.get(x0 + dx, y0 + dy);
            for k in 0..4 {
                o[k] += s[k] * wgt;
            }
        }
        o
    }
    /// What glGenerateMipmap does in practice: a 2x2 box filter.
    fn half(&self) -> Img {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut o = Img::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let mut s = [0.0; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let c = self.get((2 * x + dx) as isize, (2 * y + dy) as isize);
                    for k in 0..4 {
                        s[k] += c[k] / 4.0;
                    }
                }
                o.p[y * w + x] = s;
            }
        }
        o
    }
    fn to_rgba8(&self) -> RgbaImage {
        let mut im = RgbaImage::new(self.w as u32, self.h as u32);
        for (i, px) in im.pixels_mut().enumerate() {
            let c = self.p[i];
            px.0 = [q(c[0]), q(c[1]), q(c[2]), q(c[3])];
        }
        im
    }
    fn from_rgba8(im: &RgbaImage) -> Img {
        let p = im.pixels().map(|px| px.0.map(|v| v as f32 / 255.0)).collect();
        Img { w: im.width() as usize, h: im.height() as usize, p }
    }
    /// Opaque bounding box (alpha > 8%).
    fn bbox(&self) -> (usize, usize, usize, usize) {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for y in 0..self.h {
            for x in 0..self.w {
                if self.p[y * self.w + x][3] > 0.08 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        (x0, y0, x1, y1)
    }
}

fn q(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Emulates GL drawing `src` into the pixel rect [ox, ox+sz) x [oy, oy+sz) of an n x n canvas,
/// sampling at pixel centres, CLAMP_TO_EDGE, LINEAR or LINEAR_MIPMAP_LINEAR.
fn render_gl(src: &Img, n: usize, ox: f32, oy: f32, sz: f32, mip: bool) -> Img {
    let mut levels = vec![src.clone()];
    if mip {
        while levels.last().unwrap().w > 1 {
            let next = levels.last().unwrap().half();
            levels.push(next);
        }
    }
    let lod = (src.w as f32 / sz).log2().max(0.0);
    let mut o = Img::new(n, n);
    for j in 0..n {
        for i in 0..n {
            let (cx, cy) = (i as f32 + 0.5, j as f32 + 0.5);
            if cx < ox || cx >= ox + sz || cy < oy || cy >= oy + sz {
                continue;
            }
            let (s, t) = ((cx - ox) / sz, (cy - oy) / sz);
            let sample = |l: &Img| l.bilinear(s * l.w as f32 - 0.5, t * l.h as f32 - 0.5);
            o.p[j * n + i] = if !mip || lod == 0.0 {
                sample(&levels[0])
            } else {
                let l0 = (lod.floor() as usize).min(levels.len() - 1);
                let l1 = (l0 + 1).min(levels.len() - 1);
                let f = lod.fract();
                let (a, b) = (sample(&levels[l0]), sample(&levels[l1]));
                [0, 1, 2, 3].map(|k| a[k] * (1.0 - f) + b[k] * f)
            };
        }
    }
    o
}

fn cpu_resize(src: &Img, size: u32, filter: FilterType) -> Img {
    Img::from_rgba8(&image::imageops::resize(&src.to_rgba8(), size, size, filter))
}

/// Paste at an integer position, centred in an n x n canvas.
fn place(src: &Img, n: usize) -> Img {
    let mut o = Img::new(n, n);
    let (ox, oy) = ((n - src.w.min(n)) / 2, (n - src.h.min(n)) / 2);
    for y in 0..src.h.min(n) {
        for x in 0..src.w.min(n) {
            o.p[(y + oy) * n + x + ox] = src.p[y * src.w + x];
        }
    }
    o
}

fn over(img: &Img, bg: [u8; 3]) -> RgbImage {
    let mut o = RgbImage::new(img.w as u32, img.h as u32);
    for (i, px) in o.pixels_mut().enumerate() {
        let c = img.p[i];
        px.0 = [0, 1, 2].map(|k| q(c[k] + bg[k] as f32 / 255.0 * (1.0 - c[3])));
    }
    o
}

/// Mean |gradient| of luminance: a crude sharpness number (higher = crisper edges).
fn sharpness(im: &RgbImage) -> f32 {
    let lum = |x: u32, y: u32| {
        let p = im.get_pixel(x, y).0;
        0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32
    };
    let mut s = 0.0;
    let mut n = 0;
    for y in 0..im.height() - 1 {
        for x in 0..im.width() - 1 {
            s += (lum(x + 1, y) - lum(x, y)).abs() + (lum(x, y + 1) - lum(x, y)).abs();
            n += 1;
        }
    }
    s / n as f32
}

// ---------- main ----------

enum Src {
    App(String),
    File { path: String, folder: bool, generic: bool },
}

struct Entry {
    label: String,
    src: Src,
}

impl Entry {
    fn shell_path(&self) -> String {
        match &self.src {
            Src::App(id) => format!("shell:AppsFolder\\{id}"),
            Src::File { path, .. } => path.clone(),
        }
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        println!("GetDpiForSystem = {}", GetDpiForSystem());
    }
    let out_dir = std::env::args().nth(1).expect("out dir");
    let samples = std::env::args().nth(2).expect("samples dir");
    std::fs::create_dir_all(&out_dir).unwrap();

    let l32: IImageList = unsafe { SHGetImageList(SHIL_LARGE as i32).unwrap() };
    let l48: IImageList = unsafe { SHGetImageList(SHIL_EXTRALARGE as i32).unwrap() };
    let l256: IImageList = unsafe { SHGetImageList(SHIL_JUMBO as i32).unwrap() };
    for (name, l) in [("SHIL_LARGE", &l32), ("SHIL_EXTRALARGE", &l48), ("SHIL_JUMBO", &l256)] {
        let (mut cx, mut cy) = (0, 0);
        unsafe { l.GetIconSize(&mut cx, &mut cy).unwrap() };
        println!("{name} icon size = {cx}x{cy}");
    }

    let all = apps();
    println!("AppsFolder entries: {}", all.len());
    let wanted = [
        "calculator", "settings", "notepad", "file explorer", "terminal", "edge", "visual studio code", "paint",
        "snipping", "task manager", "control panel", "outlook", "teams", "everything", "chrome", "firefox",
    ];
    let mut entries = Vec::new();
    for w in wanted {
        if let Some((n, id)) = all.iter().find(|(n, _)| n.to_lowercase().contains(w)) {
            if !entries.iter().any(|e: &Entry| e.label == *n) {
                entries.push(Entry { label: n.clone(), src: Src::App(id.clone()) });
            }
        }
    }
    let win = std::env::var("WINDIR").unwrap_or("C:\\Windows".into());
    for (label, path, folder) in [
        ("notepad.exe", format!("{win}\\System32\\notepad.exe"), false),
        ("cmd.exe", format!("{win}\\System32\\cmd.exe"), false),
        ("regedit.exe", format!("{win}\\regedit.exe"), false),
        ("mmc.exe", format!("{win}\\System32\\mmc.exe"), false),
        ("folder", win.clone(), true),
    ] {
        entries.push(Entry { label: label.into(), src: Src::File { path, folder, generic: false } });
    }
    for ext in ["txt", "pdf", "zip", "rs", "json", "docx", "png", "xlsx", "md", "py"] {
        entries.push(Entry {
            label: format!("*.{ext}"),
            src: Src::File { path: format!("{samples}\\sample.{ext}"), folder: false, generic: true },
        });
    }

    const DARK: [u8; 3] = [30, 30, 33];
    const LIGHT: [u8; 3] = [248, 248, 250];
    const CELL: usize = 56;
    let cols100 = 8;
    let cols125 = 6;
    let napps = entries.iter().filter(|e| matches!(e.src, Src::App(_))).count();
    let mut galpha = Img::new(CELL * 2, CELL * napps);
    let rows = entries.len();
    let mut g100 = [Img::new(CELL * cols100, CELL * rows), Img::new(CELL * cols100, CELL * rows)];
    let mut g125 = Img::new(CELL * cols125, CELL * rows);
    let blit = |g: &mut Img, cell: &Img, col: usize, row: usize| {
        for y in 0..cell.h {
            for x in 0..cell.w {
                g.p[(row * CELL + y) * g.w + col * CELL + x] = cell.p[y * cell.w + x];
            }
        }
    };
    let mut sharp_rows = Vec::new();
    let mut alpha_rows = Vec::new();
    let mut size_rows = Vec::new();

    for (row, e) in entries.iter().enumerate() {
        let path = e.shell_path();
        let fac = factory_for(&path);
        // What kitje loads today.
        let cur = match &e.src {
            Src::App(_) => fac.as_ref().and_then(|f| load_factory(f, 48, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)),
            Src::File { path, folder, generic } => {
                let p = if *generic { format!("x.{}", path.rsplit('.').next().unwrap()) } else { path.clone() };
                load_list(&l48, &p, *folder, *generic)
            }
        };
        let Some(cur) = cur else {
            println!("{}: load failed", e.label);
            continue;
        };
        let s32 = match &e.src {
            Src::App(_) => fac.as_ref().and_then(|f| load_factory(f, 32, SIIGBF_ICONONLY)),
            Src::File { path, folder, generic } => {
                let p = if *generic { format!("x.{}", path.rsplit('.').next().unwrap()) } else { path.clone() };
                load_list(&l32, &p, *folder, *generic)
            }
        };
        let jumbo = match &e.src {
            Src::App(_) => fac.as_ref().and_then(|f| load_factory(f, 256, SIIGBF_ICONONLY)),
            Src::File { path, folder, generic } => {
                let p = if *generic { format!("x.{}", path.rsplit('.').next().unwrap()) } else { path.clone() };
                load_list(&l256, &p, *folder, *generic)
            }
        };
        let ex = |n: i32| fac.as_ref().and_then(|f| load_factory(f, n, SIIGBF_ICONONLY));
        let (e30, e38, e40) = (ex(30), ex(38), ex(40));
        let big30 = fac.as_ref().and_then(|f| load_factory(f, 30, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK));
        let pidl30 = match &e.src {
            Src::File { path, generic: true, .. } => {
                let fake = format!("C:\\__kitje_probe_nonexistent\\x.{}", path.rsplit('.').next().unwrap());
                factory_simple_pidl(&fake).and_then(|f| load_factory(&f, 30, SIIGBF_ICONONLY))
            }
            _ => None,
        };
        let dim = |r: &Option<Raw>| r.as_ref().map(|r| format!("{}x{}", r.w, r.h)).unwrap_or("-".into());
        let jbox = jumbo.as_ref().map(|j| {
            let b = Img::from_raw(j).bbox();
            format!("{}..{} x {}..{}", b.0, b.2, b.1, b.3)
        });
        size_rows.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            e.label,
            dim(&Some(cur.clone())),
            dim(&big30),
            dim(&e30),
            dim(&e38),
            dim(&s32),
            dim(&jumbo),
            jbox.unwrap_or("-".into()),
            dim(&pidl30)
        ));

        // Premultiplication check: in premultiplied data no channel can exceed alpha.
        let viol = |r: &Raw| r.rgba.chunks_exact(4).filter(|c| c[0].max(c[1]).max(c[2]) > c[3].saturating_add(2)).count();
        let semi = |r: &Raw| r.rgba.chunks_exact(4).filter(|c| c[3] > 0 && c[3] < 255).count();
        let fac48 = fac.as_ref().and_then(|f| load_factory(f, 48, SIIGBF_ICONONLY));
        let same = match (&fac48, cur.premult) {
            (Some(f), false) if f.w == cur.w => {
                let d = f.rgba.iter().zip(&cur.rgba).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap_or(0);
                format!("maxdiff {d}")
            }
            _ => "-".into(),
        };
        alpha_rows.push(format!(
            "| {} | {} | {}/{} | {} | {same} |",
            e.label,
            if cur.premult { "factory" } else { "imagelist" },
            viol(&cur),
            semi(&cur),
            fac48.as_ref().map(|r| format!("{}/{}", viol(r), semi(r))).unwrap_or("-".into()),
        ));

        let img = Img::from_raw(&cur);
        // What kitje actually uploads: AppsFolder bitmaps are passed to from_rgba_premultiplied.
        let today = if matches!(e.src, Src::App(_)) { Img::from_raw(&Raw { premult: true, ..cur.clone() }) } else { img.clone() };
        if matches!(e.src, Src::App(_)) {
            blit(&mut galpha, &place(&today, CELL), 0, row);
            blit(&mut galpha, &place(&img, CELL), 1, row);
        }
        // Is the 48 px image just the 32 px one scaled up? Compare 48 with 32 upscaled to 48,
        // and with 256 downscaled to 48 (a genuinely drawn 48 tends to be closer to the latter or to neither).
        let up = s32.as_ref().map(|r| cpu_resize(&Img::from_raw(r), 48, FilterType::CatmullRom));
        let down = jumbo.as_ref().map(|r| cpu_resize(&Img::from_raw(r), 48, FilterType::Lanczos3));
        let mad = |o: &Img| {
            let a = over(&img, DARK);
            let b = over(o, DARK);
            a.as_raw().iter().zip(b.as_raw()).map(|(x, y)| (*x as f32 - *y as f32).abs()).sum::<f32>() / a.as_raw().len() as f32
        };
        println!(
            "UPSCALE-CHECK {} | 48 vs up(32) {:.1} | 48 vs down(256) {:.1}",
            e.label,
            up.as_ref().map(mad).unwrap_or(-1.0),
            down.as_ref().map(mad).unwrap_or(-1.0)
        );
        // Save the raw 48 px bitmap as loaded today.
        img.to_rgba8().save(format!("{out_dir}/raw48_{row:02}.png")).ok();

        // 100 % (30 px): columns
        let c_cur = render_gl(&img, CELL, 13.0, 13.0, 30.0, false);
        let c_mip = render_gl(&img, CELL, 13.0, 13.0, 30.0, true);
        let c_lz = place(&cpu_resize(&img, 30, FilterType::Lanczos3), CELL);
        let c_jumbo = jumbo
            .as_ref()
            .map(|j| place(&cpu_resize(&Img::from_raw(j), 30, FilterType::Lanczos3), CELL))
            .unwrap_or(Img::new(CELL, CELL));
        let c_e30 = e30.as_ref().map(|r| place(&Img::from_raw(r), CELL)).unwrap_or(Img::new(CELL, CELL));
        let c_32 = s32.as_ref().map(|r| place(&Img::from_raw(r), CELL)).unwrap_or(Img::new(CELL, CELL));
        let c_ref = place(&img, CELL);
        let c_today = render_gl(&today, CELL, 13.0, 13.0, 30.0, false);
        let cells = [c_today, c_cur, c_mip, c_lz, c_jumbo, c_e30, c_32, c_ref];
        let mut sh = Vec::new();
        for (col, c) in cells.iter().enumerate() {
            blit(&mut g100[0], c, col, row);
            blit(&mut g100[1], c, col, row);
            sh.push(format!("{:.1}", sharpness(&over(c, DARK))));
        }
        // Half-pixel offset variant (what a non-snapped rect does even at 100 %).
        let c_off = render_gl(&img, CELL, 13.5, 13.5, 30.0, false);
        sh.push(format!("{:.1}", sharpness(&over(&c_off, DARK))));
        sharp_rows.push(format!("| {} | {} |", e.label, sh.join(" | ")));

        // 125 %: 30 pt = 37.5 px; row y lands on .75 px in kitje's layout.
        let k_cur = render_gl(&img, CELL, 9.0, 9.75, 37.5, false);
        let k_mip = render_gl(&img, CELL, 9.0, 9.75, 37.5, true);
        let k_e38 = e38.as_ref().map(|r| place(&Img::from_raw(r), CELL)).unwrap_or(Img::new(CELL, CELL));
        let k_lz = place(&cpu_resize(&img, 38, FilterType::Lanczos3), CELL);
        let k_e40 = e40.as_ref().map(|r| place(&Img::from_raw(r), CELL)).unwrap_or(Img::new(CELL, CELL));
        let k_today = render_gl(&today, CELL, 9.0, 9.75, 37.5, false);
        for (col, c) in [k_today, k_cur, k_mip, k_lz, k_e38, k_e40].iter().enumerate() {
            blit(&mut g125, c, col, row);
        }
        println!("{row:02} {}", e.label);
    }

    let save = |img: &RgbImage, name: &str, scale: u32| {
        let big = image::imageops::resize(img, img.width() * scale, img.height() * scale, FilterType::Nearest);
        big.save(format!("{out_dir}/{name}")).unwrap();
    };
    let d100 = over(&g100[0], DARK);
    let l100 = over(&g100[1], LIGHT);
    save(&d100, "grid100_dark_1x.png", 1);
    save(&l100, "grid100_light_1x.png", 1);
    save(&d100, "grid100_dark_3x.png", 3);
    let d125 = over(&g125, DARK);
    save(&d125, "grid125_dark_1x.png", 1);
    save(&d125, "grid125_dark_3x.png", 3);
    let _ = Rgb([0u8, 0, 0]);
    // A few representative rows at 4x for the write-up.
    let pick = [0usize, 5, 6, 14, 16, 20, 21, 22];
    for (src, name) in [(&d100, "detail100_dark_4x.png"), (&d125, "detail125_dark_4x.png")] {
        let mut crop = RgbImage::new(src.width(), (CELL * pick.len()) as u32);
        for (i, r) in pick.iter().enumerate() {
            let part = image::imageops::crop_imm(src, 0, (r * CELL) as u32, src.width(), CELL as u32).to_image();
            image::imageops::replace(&mut crop, &part, 0, (i * CELL) as i64);
        }
        save(&crop, name, 4);
    }
    save(&over(&galpha, DARK), "alpha_dark_4x.png", 4);
    save(&over(&galpha, LIGHT), "alpha_light_4x.png", 4);
    save(&over(&galpha, DARK), "alpha_dark_1x.png", 1);

    println!("\n## sizes\n| icon | today | 30+BIGGEROK | 30 | 38 | 32 | 256 | 256 bbox | simple-pidl 30 |");
    for r in &size_rows {
        println!("{r}");
    }
    println!("\n## alpha (violations/semi-transparent px)\n| icon | today's source | today | factory 48 |");
    for r in &alpha_rows {
        println!("{r}");
    }
    println!("\n## sharpness (dark bg)\n| icon | today | alpha-fixed bilinear | mip | lanczos48 | lanczos256 | shell30 | shell32@32 | ref48 | cur+0.5px |");
    for r in &sharp_rows {
        println!("{r}");
    }

    // ---------- timing ----------
    println!("\n## timing (median us per icon, 3rd pass)");
    let app_entries: Vec<&Entry> = entries.iter().filter(|e| matches!(e.src, Src::App(_))).collect();
    let file_entries: Vec<&Entry> = entries.iter().filter(|e| !matches!(e.src, Src::App(_))).collect();
    let generic_entries: Vec<&Entry> =
        entries.iter().filter(|e| matches!(e.src, Src::File { generic: true, .. })).collect();
    let bench = |name: &str, set: &[&Entry], f: &dyn Fn(&Entry) -> Option<Raw>| {
        let mut times = Vec::new();
        for pass in 0..3 {
            times.clear();
            for e in set {
                let t = Instant::now();
                let _ = f(e);
                times.push(t.elapsed().as_micros());
            }
            if pass == 0 {
                let mut s = times.clone();
                s.sort();
                print!("{name}: pass1 median {} us; ", s[s.len() / 2]);
            }
        }
        times.sort();
        println!("pass3 median {} us, max {} us", times[times.len() / 2], times[times.len() - 1]);
    };
    let list_path = |e: &Entry| match &e.src {
        Src::File { path, folder, generic } => {
            let p = if *generic { format!("x.{}", path.rsplit('.').next().unwrap()) } else { path.clone() };
            Some((p, *folder, *generic))
        }
        _ => None,
    };
    let fac = |n: i32, fl: SIIGBF| move |e: &Entry| factory_for(&e.shell_path()).and_then(|f| load_factory(&f, n, fl));
    bench("files: imagelist 48 (today)", &file_entries, &|e| list_path(e).and_then(|(p, f, g)| load_list(&l48, &p, f, g)));
    bench("files: imagelist 256", &file_entries, &|e| list_path(e).and_then(|(p, f, g)| load_list(&l256, &p, f, g)));
    bench("files: factory 30 (real path)", &file_entries, &fac(30, SIIGBF_ICONONLY));
    bench("files: factory 38 (real path)", &file_entries, &fac(38, SIIGBF_ICONONLY));
    bench("generic types: factory 30 via SHSimpleIDListFromPath", &generic_entries, &|e| {
        let ext = e.shell_path().rsplit('.').next().unwrap().to_string();
        factory_simple_pidl(&format!("C:\\__kitje_probe_nonexistent\\x.{ext}")).and_then(|f| load_factory(&f, 30, SIIGBF_ICONONLY))
    });
    bench("files: factory 30 via SHSimpleIDListFromPath (real path)", &file_entries, &|e| {
        factory_simple_pidl(&e.shell_path()).and_then(|f| load_factory(&f, 30, SIIGBF_ICONONLY))
    });
    for e in &file_entries {
        let a = factory_for(&e.shell_path()).and_then(|f| load_factory(&f, 30, SIIGBF_ICONONLY));
        let b = factory_simple_pidl(&e.shell_path()).and_then(|f| load_factory(&f, 30, SIIGBF_ICONONLY));
        let d = match (&a, &b) {
            (Some(a), Some(b)) if a.w == b.w => {
                a.rgba.iter().zip(&b.rgba).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap_or(0).to_string()
            }
            _ => "n/a".into(),
        };
        println!("PIDL-VS-PARSE {} maxdiff {d}", e.label);
    }
    bench("apps: factory 48 ICONONLY|BIGGEROK (today)", &app_entries, &fac(48, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK));
    bench("apps: factory 30 ICONONLY", &app_entries, &fac(30, SIIGBF_ICONONLY));
    bench("apps: factory 38 ICONONLY", &app_entries, &fac(38, SIIGBF_ICONONLY));
    bench("apps: factory 256 ICONONLY", &app_entries, &fac(256, SIIGBF_ICONONLY));

    let sample48 = Img::new(48, 48);
    let sample256 = Img::new(256, 256);
    for (name, src, n) in [("lanczos3 48->30", &sample48, 30), ("lanczos3 256->30", &sample256, 30), ("lanczos3 256->38", &sample256, 38)] {
        let t = Instant::now();
        for _ in 0..50 {
            let _ = cpu_resize(src, n, FilterType::Lanczos3);
        }
        println!("{name}: {} us", t.elapsed().as_micros() / 50);
    }
    let t = Instant::now();
    for _ in 0..50 {
        let mut l = sample48.clone();
        while l.w > 1 {
            l = l.half();
        }
    }
    println!("cpu mip chain 48: {} us", t.elapsed().as_micros() / 50);
}
