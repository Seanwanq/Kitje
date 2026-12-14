//! Throwaway PoC for research/glass.md (kitje issue #9). Not part of kitje.
//!
//! Question: can kitje keep eframe + glow for its UI and only add a Windows.UI.Composition
//! host-backdrop visual *behind* the GL content, to get a live blurred backdrop with a big,
//! anti-aliased corner radius (instead of DWMWA_SYSTEMBACKDROP_TYPE + DWM's fixed 8 px corners)?
//!
//! Setup: same viewport options as kitje (transparent, undecorated, glow), but no
//! DWMWA_SYSTEMBACKDROP_TYPE. DWM rounding and border are turned off, DWMWA_USE_HOSTBACKDROPBRUSH
//! is on, and a DesktopWindowTarget (isTopmost = false) holds a rounded host-backdrop sprite and a
//! rim stroke. egui clears to transparent and paints a tint + some text. The window height is
//! animated with ViewportCommand::InnerSize like kitje; the composition visuals are resized in the
//! same frame from GetClientRect. The screen area is saved as <prefix>-t*.bmp / <prefix>-end.bmp.
//! The window closes itself after about 2 s. (The striped helper window created before the eframe
//! loop never painted in practice, so the captures show whatever is really behind the window.)
//! Env: TOPMOST=1 creates the DesktopWindowTarget with isTopmost = true; COMMIT=1 calls
//! Compositor::RequestCommitAsync after every resize.
//!
//! Result on Windows 11 build 26300 (see research/glass.md §4.3): the composition visuals are drawn
//! *above* the GL content even with isTopmost = false (as the DirectComposition docs say: window
//! content is the bottom layer), and the visual resize only showed up after the height animation
//! ended, with or without RequestCommitAsync.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, ViewportCommand, pos2, vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionRoundedRectangleGeometry, Compositor, ShapeVisual, SpriteVisual};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, w};
use windows_numerics::Vector2;

const RADIUS: f32 = 26.0; // logical points
const W: f32 = 520.0;
const H0: f32 = 72.0;
const H1: f32 = 300.0;

unsafe extern "system" fn pattern_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let colors = [0x0000_20E0u32, 0x0000_C8FF, 0x0030_B030, 0x00E0_6010, 0x0020_2020, 0x00F0_F0F0];
            for i in 0..80 {
                let brush = CreateSolidBrush(COLORREF(colors[i % colors.len()]));
                let r = RECT { left: i as i32 * 24, top: 0, right: i as i32 * 24 + 24, bottom: 4000 };
                FillRect(dc, &r, brush);
                let _ = DeleteObject(brush.into());
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

fn save_screen_bmp(path: &str, r: RECT) {
    let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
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
        let Ok(bmp) = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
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
        let _ = std::fs::write(path, out);
    }
}

struct Glass {
    _dq: DispatcherQueueController,
    _target: DesktopWindowTarget,
    compositor: Compositor,
    backdrop: SpriteVisual,
    rim: ShapeVisual,
    clip_geom: CompositionRoundedRectangleGeometry,
    rim_geom: CompositionRoundedRectangleGeometry,
}

impl Glass {
    fn new(hwnd: HWND, radius_px: f32) -> windows::core::Result<Self> {
        unsafe {
            let set = |attr: i32, v: u32| {
                DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(attr), &v as *const u32 as *const c_void, 4).is_ok()
            };
            println!("USE_HOSTBACKDROPBRUSH ok: {}", set(17, 1));
            println!("DONOTROUND ok: {}", set(33, 1));
            println!("BORDER_COLOR none ok: {}", set(34, 0xFFFF_FFFE));
            // winit already pumps this thread; composition just needs a DispatcherQueue on it.
            let dq = CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })?;
            let c = Compositor::new()?;
            let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, std::env::var("TOPMOST").is_ok())?;
            let root = c.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            target.SetRoot(&root)?;

            let clip_geom = c.CreateRoundedRectangleGeometry()?;
            clip_geom.SetCornerRadius(Vector2 { X: radius_px, Y: radius_px })?;
            let backdrop = c.CreateSpriteVisual()?;
            backdrop.SetBrush(&c.CreateHostBackdropBrush()?)?;
            backdrop.SetClip(&c.CreateGeometricClipWithGeometry(&clip_geom)?)?;
            root.Children()?.InsertAtTop(&backdrop)?;

            let rim_geom = c.CreateRoundedRectangleGeometry()?;
            rim_geom.SetCornerRadius(Vector2 { X: radius_px - 0.75, Y: radius_px - 0.75 })?;
            rim_geom.SetOffset(Vector2 { X: 0.75, Y: 0.75 })?;
            let grad = c.CreateLinearGradientBrush()?;
            grad.SetEndPoint(Vector2 { X: 0.3, Y: 1.0 })?;
            let stops = grad.ColorStops()?;
            stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, Color { A: 230, R: 255, G: 255, B: 255 })?)?;
            stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.45, Color { A: 30, R: 255, G: 255, B: 255 })?)?;
            stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, Color { A: 130, R: 255, G: 255, B: 255 })?)?;
            let shape = c.CreateSpriteShapeWithGeometry(&rim_geom)?;
            shape.SetStrokeBrush(&grad)?;
            shape.SetStrokeThickness(1.5)?;
            let rim = c.CreateShapeVisual()?;
            rim.Shapes()?.Append(&shape)?;
            root.Children()?.InsertAtTop(&rim)?;
            Ok(Self { _dq: dq, _target: target, compositor: c.clone(), backdrop, rim, clip_geom, rim_geom })
        }
    }

    fn fit(&self, hwnd: HWND) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut r);
        }
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let s = Vector2 { X: w, Y: h };
        let _ = self.backdrop.SetSize(s);
        let _ = self.rim.SetSize(s);
        let _ = self.clip_geom.SetSize(s);
        let _ = self.rim_geom.SetSize(Vector2 { X: w - 1.5, Y: h - 1.5 });
        if std::env::var("COMMIT").is_ok() {
            let _ = self.compositor.RequestCommitAsync();
        }
    }
}

struct App {
    hwnd: HWND,
    glass: Option<Glass>,
    start: Instant,
    prefix: String,
    mid_done: bool,
    end_done: bool,
    shots: u32,
    pattern: HWND,
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.request_repaint();
        let t = self.start.elapsed().as_secs_f32();
        if self.glass.is_none() && t > 0.1 {
            let scale = ctx.pixels_per_point();
            self.glass = Glass::new(self.hwnd, RADIUS * scale).map_err(|e| println!("glass failed: {e:?}")).ok();
        }
        // Height animation, kitje-style: resize the native window every frame.
        let k = ((t - 0.5) / 0.6).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - k).powi(3);
        let h = (H0 + (H1 - H0) * e).round();
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(W, h)));
        if let Some(g) = &self.glass {
            g.fit(self.hwnd);
        }

        // egui content: a light tint inside the same rounded shape, then some text rows.
        let full = ui.max_rect();
        let p = ui.painter();
        p.rect_filled(full, CornerRadius::same(RADIUS as u8), Color32::from_rgba_unmultiplied(250, 250, 252, 40));
        p.text(pos2(26.0, 36.0), egui::Align2::LEFT_CENTER, "kitje · liquid glass PoC", FontId::proportional(22.0), Color32::from_gray(20));
        for i in 0..6 {
            let y = 80.0 + i as f32 * 36.0;
            let row = egui::Rect::from_min_size(pos2(12.0, y), vec2(W - 24.0, 32.0));
            if i == 0 {
                p.rect_filled(row, CornerRadius::same(10), Color32::from_rgba_unmultiplied(10, 132, 255, 200));
            }
            p.text(row.left_center() + vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, format!("Result row {i}"), FontId::proportional(15.0), if i == 0 { Color32::WHITE } else { Color32::from_gray(25) });
        }
        p.line_segment([pos2(0.0, 64.0), pos2(W, 64.0)], Stroke::new(1.0, Color32::from_black_alpha(25)));

        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut wr);
        }
        let pad = RECT { left: wr.left - 8, top: wr.top - 8, right: wr.right + 8, bottom: wr.top + (H1 * ctx.pixels_per_point()) as i32 + 8 };
        for (i, at) in [0.3f32, 0.6, 0.75, 0.9, 1.3].iter().enumerate() {
            if self.shots & (1 << i) == 0 && t > *at {
                self.shots |= 1 << i;
                let mut cr = RECT::default();
                unsafe {
                    let _ = GetClientRect(self.hwnd, &mut cr);
                }
                let mut pr = RECT::default(); unsafe { let _ = GetWindowRect(self.pattern, &mut pr); } println!("t={t:.2} client h={} egui h={:.0} win {:?} pattern vis={} {:?}", cr.bottom, full.height(), (wr.left, wr.top), unsafe { IsWindowVisible(self.pattern).as_bool() }, (pr.left, pr.top, pr.right, pr.bottom));
                save_screen_bmp(&format!("{}-t{}.bmp", self.prefix, (at * 100.0) as i32), pad);
            }
        }
        if !self.mid_done && t > 0.75 {
            self.mid_done = true;
        }
        if !self.end_done && t > 1.8 {
            self.end_done = true;
            save_screen_bmp(&format!("{}-end.bmp", self.prefix), pad);
            println!("saved {}-end.bmp", self.prefix);
        }
        if t > 2.0 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

fn main() {
    let prefix = std::env::args().nth(1).unwrap_or_else(|| "poc".into());
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) } as f32;
    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) } as f32;
    let (px, py) = (sw - (W + 60.0) * scale, sh - (H1 + 160.0) * scale);

    // Striped window behind, so the capture shows what the backdrop really samples.
    let pattern = unsafe {
        let inst = GetModuleHandleW(None).unwrap();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(pattern_proc),
            hInstance: inst.into(),
            lpszClassName: w!("kitje-glass-poc-pattern"),
            ..Default::default()
        });
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("kitje-glass-poc-pattern"),
            w!("pattern"),
            WS_POPUP,
            (px - 30.0 * scale) as i32,
            (py - 30.0 * scale) as i32,
            ((W + 60.0) * scale) as i32,
            ((H1 + 60.0) * scale) as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        h
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("kitje glass poc")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_inner_size([W, H0])
            .with_position([px / scale, py / scale]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let _ = eframe::run_native(
        "kitje-glass-poc",
        options,
        Box::new(move |cc| {
            let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as *mut c_void),
                _ => panic!("no hwnd"),
            };
            Ok(Box::new(App { hwnd, glass: None, start: Instant::now(), prefix, mid_done: false, end_done: false, shots: 0, pattern }))
        }),
    );
    unsafe {
        let _ = DestroyWindow(pattern);
    }
    let _ = Duration::ZERO;
}
