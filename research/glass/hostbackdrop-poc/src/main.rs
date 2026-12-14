//! Throwaway PoC for research/glass.md (kitje issue #9). Not part of kitje.
//!
//! Question: can a plain Win32 + Rust (`windows` crate) app get a *live, system-blurred* backdrop
//! with an arbitrary, anti-aliased corner radius, without WinAppSDK?
//!
//! Recipe tested here:
//!   HWND (WS_EX_NOREDIRECTIONBITMAP, DWM rounding off, DWM border off)
//!   + DwmSetWindowAttribute(DWMWA_USE_HOSTBACKDROPBRUSH = 17, TRUE)
//!   + Windows.UI.Composition Compositor -> ICompositorDesktopInterop::CreateDesktopWindowTarget
//!   + SpriteVisual(brush = Compositor::CreateHostBackdropBrush, clip = rounded CompositionGeometricClip)
//!   + a tint sprite and a ShapeVisual gradient stroke as a fake "specular rim".
//! The window height is then animated by resizing the HWND every frame (as kitje does), and the
//! screen area of the window is saved as a BMP so the result can be inspected.
//!
//! Usage: hostbackdrop-poc.exe <out-prefix>   (writes <out-prefix>-mid.bmp and <out-prefix>-end.bmp)
//! The window is non-activating, lives about 2 s, then is destroyed. A striped window is placed
//! behind it so the capture shows what the backdrop samples.
//! RGN=1 runs the comparison instead: DWMSBT_TRANSIENTWINDOW + DwmExtendFrameIntoClientArea(-1) +
//! a CreateRoundRectRgn window region, no composition.
//!
//! Result on Windows 11 build 26300: see research/glass/img/ and research/glass.md.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows_numerics::{Vector2, Vector3};
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionGeometricClip, CompositionRoundedRectangleGeometry, Compositor, ContainerVisual, ShapeVisual, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, Result, w};

const W: i32 = 520;
const H_MIN: i32 = 96;
const H_MAX: i32 = 300;
const RADIUS: f32 = 28.0;

unsafe extern "system" fn wndproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// A high-contrast striped window placed *behind* the glass, so the capture shows whether the
/// backdrop is really the live, blurred content behind the window.
unsafe extern "system" fn pattern_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let colors = [0x0000_20E0u32, 0x0000_C8FF, 0x0030_B030, 0x00E0_6010, 0x0020_2020, 0x00F0_F0F0];
            for i in 0..40 {
                let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(colors[i % colors.len()]));
                let r = windows::Win32::Foundation::RECT { left: i as i32 * 18, top: 0, right: i as i32 * 18 + 18, bottom: 2000 };
                FillRect(dc, &r, brush);
                let _ = DeleteObject(brush.into());
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn pump_for(d: Duration) {
    let t = Instant::now();
    while t.elapsed() < d {
        pump();
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn dwm_set(h: HWND, attr: i32, value: u32) -> bool {
    unsafe {
        DwmSetWindowAttribute(h, DWMWINDOWATTRIBUTE(attr), &value as *const u32 as *const c_void, 4).is_ok()
    }
}

struct Glass {
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    rim: ShapeVisual,
    clip_geom: CompositionRoundedRectangleGeometry,
    rim_geom: CompositionRoundedRectangleGeometry,
}

impl Glass {
    fn new(c: &Compositor, root: &ContainerVisual) -> Result<Self> {
        let clip_geom = c.CreateRoundedRectangleGeometry()?;
        clip_geom.SetCornerRadius(Vector2 { X: RADIUS, Y: RADIUS })?;
        let clip: CompositionGeometricClip = c.CreateGeometricClipWithGeometry(&clip_geom)?;

        // 1. live blurred desktop behind the window (blur is baked in by the shell)
        let backdrop = c.CreateSpriteVisual()?;
        backdrop.SetBrush(&c.CreateHostBackdropBrush()?)?;
        backdrop.SetClip(&clip)?;
        root.Children()?.InsertAtTop(&backdrop)?;

        // 2. tint layer (what kitje's egui tint does today)
        let tint = c.CreateSpriteVisual()?;
        tint.SetBrush(&c.CreateColorBrushWithColor(Color { A: 70, R: 245, G: 245, B: 250 })?)?;
        tint.SetClip(&c.CreateGeometricClipWithGeometry(&clip_geom)?)?;
        root.Children()?.InsertAtTop(&tint)?;

        // 3. "specular rim": vector stroke, gradient bright at top, faint in the middle
        let rim_geom = c.CreateRoundedRectangleGeometry()?;
        rim_geom.SetCornerRadius(Vector2 { X: RADIUS - 0.75, Y: RADIUS - 0.75 })?;
        rim_geom.SetOffset(Vector2 { X: 0.75, Y: 0.75 })?;
        let grad = c.CreateLinearGradientBrush()?;
        grad.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        grad.SetEndPoint(Vector2 { X: 0.3, Y: 1.0 })?;
        let stops = grad.ColorStops()?;
        stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, Color { A: 230, R: 255, G: 255, B: 255 })?)?;
        stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.45, Color { A: 40, R: 255, G: 255, B: 255 })?)?;
        stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, Color { A: 140, R: 255, G: 255, B: 255 })?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&rim_geom)?;
        shape.SetStrokeBrush(&grad)?;
        shape.SetStrokeThickness(1.5)?;
        let rim = c.CreateShapeVisual()?;
        rim.Shapes()?.Append(&shape)?;
        root.Children()?.InsertAtTop(&rim)?;

        Ok(Self { backdrop, tint, rim, clip_geom, rim_geom })
    }

    fn resize(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.backdrop.SetSize(s)?;
        self.tint.SetSize(s)?;
        self.rim.SetSize(s)?;
        self.clip_geom.SetSize(s)?;
        self.rim_geom.SetSize(Vector2 { X: w - 1.5, Y: h - 1.5 })?;
        Ok(())
    }
}

fn save_screen_bmp(path: &str, x: i32, y: i32, w: i32, h: i32) -> std::io::Result<()> {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).expect("dib");
        let old = SelectObject(mem, bmp.into());
        let _ = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
        let len = (w * h * 4) as usize;
        let pixels = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);

        let mut out = Vec::with_capacity(54 + len);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((54 + len) as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&(-h).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&[0u8; 24]);
        out.extend_from_slice(&pixels);
        std::fs::write(path, out)
    }
}

fn main() -> Result<()> {
    let prefix = std::env::args().nth(1).unwrap_or_else(|| "poc".into());
    unsafe {
        // Windows.UI.Composition on a Win32 thread needs a DispatcherQueue on that thread.
        let _dq = CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?;

        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: w!("kitje-glass-poc"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let (x, y) = (sw - W - 40, sh - H_MAX - 120);

        let pc = WNDCLASSW {
            lpfnWndProc: Some(pattern_proc),
            hInstance: inst.into(),
            lpszClassName: w!("kitje-glass-poc-pattern"),
            ..Default::default()
        };
        RegisterClassW(&pc);
        let pattern = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("kitje-glass-poc-pattern"),
            w!("pattern"),
            WS_POPUP,
            x - 30,
            y - 30,
            W + 60,
            H_MAX + 60,
            None,
            None,
            Some(inst.into()),
            None,
        )?;
        let _ = ShowWindow(pattern, SW_SHOWNOACTIVATE);
        pump_for(Duration::from_millis(150));
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("kitje-glass-poc"),
            w!("kitje glass poc"),
            WS_POPUP,
            x,
            y,
            W,
            H_MIN,
            None,
            None,
            Some(inst.into()),
            None,
        )?;

        println!("DWMWA_USE_HOSTBACKDROPBRUSH(17)=1 ok: {}", dwm_set(hwnd, 17, 1));
        println!("DWMWA_WINDOW_CORNER_PREFERENCE(33)=DONOTROUND ok: {}", dwm_set(hwnd, 33, 1));
        println!("DWMWA_BORDER_COLOR(34)=NONE ok: {}", dwm_set(hwnd, 34, 0xFFFF_FFFE));

        // RGN=1: comparison route 1 -- no composition; DWM acrylic (DWMSBT_TRANSIENTWINDOW) on the
        // whole window, cut to a custom radius with a GDI window region (SetWindowRgn).
        let rgn_mode = std::env::var("RGN").is_ok();
        let set_rgn = |h: i32| {
            if rgn_mode {
                let r = CreateRoundRectRgn(0, 0, W + 1, h + 1, (RADIUS * 2.0) as i32, (RADIUS * 2.0) as i32);
                let ok = SetWindowRgn(hwnd, Some(r), true); // the system owns the region now
                if h == H_MIN {
                    let probe = CreateRectRgn(0, 0, 0, 0);
                    let kind = GetWindowRgn(hwnd, probe);
                    let mut bx = windows::Win32::Foundation::RECT::default();
                    GetRgnBox(probe, &mut bx);
                    println!("SetWindowRgn ret={ok} GetWindowRgn kind={kind:?} box={:?}", (bx.left, bx.top, bx.right, bx.bottom));
                    let _ = DeleteObject(probe.into());
                }
            }
        };
        let (_target, glass) = if rgn_mode {
            println!("DWMWA_SYSTEMBACKDROP_TYPE(38)=3 ok: {}", dwm_set(hwnd, 38, 3));
            let m = windows::Win32::UI::Controls::MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
            println!("DwmExtendFrameIntoClientArea ok: {}", windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(hwnd, &m).is_ok());
            set_rgn(H_MIN);
            (None, None)
        } else {
            let compositor = Compositor::new()?;
            let interop: ICompositorDesktopInterop = compositor.cast()?;
            let target = interop.CreateDesktopWindowTarget(hwnd, false)?;
            let root = compositor.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            target.SetRoot(&root)?;
            let glass = Glass::new(&compositor, &root)?;
            glass.resize(W as f32, H_MIN as f32)?;
            let _ = glass.backdrop.SetOffset(Vector3 { X: 0.0, Y: 0.0, Z: 0.0 });
            (Some(target), Some(glass))
        };

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        pump_for(Duration::from_millis(300));

        // Animate the window height by resizing the HWND every frame (kitje's current approach),
        // resizing the visuals in the same frame.
        let frames = 30;
        let mut worst = Duration::ZERO;
        for i in 0..=frames {
            let t = i as f32 / frames as f32;
            let e = 1.0 - (1.0 - t).powi(3);
            let h = H_MIN + ((H_MAX - H_MIN) as f32 * e) as i32;
            let t0 = Instant::now();
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, W, h, SWP_NOACTIVATE);
            if let Some(g) = &glass {
                g.resize(W as f32, h as f32)?;
            }
            set_rgn(h);
            worst = worst.max(t0.elapsed());
            pump_for(Duration::from_millis(16));
            if i == frames / 3 {
                let _ = save_screen_bmp(&format!("{prefix}-mid.bmp"), x - 10, y - 10, W + 20, H_MAX + 20);
            }
        }
        println!("worst SetWindowPos+visual resize call time: {worst:?}");
        pump_for(Duration::from_millis(400));
        match save_screen_bmp(&format!("{prefix}-end.bmp"), x - 10, y - 10, W + 20, H_MAX + 20) {
            Ok(()) => println!("saved {prefix}-end.bmp"),
            Err(e) => println!("save failed: {e}"),
        }

        drop(glass);
        let _ = DestroyWindow(hwnd);
        let _ = DestroyWindow(pattern);
        pump();
    }
    Ok(())
}
