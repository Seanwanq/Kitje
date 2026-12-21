//! The glass's drop shadow. DWM's shadow follows the window's rectangle, so around the glass's
//! continuous corners it showed square. kitje turns it off and draws one shaped like the glass.
//!
//! A shadow lies outside its window, where the window cannot draw, so it gets a window of its
//! own: as big as the glass's plus a margin, kept just below it in the z-order and moved,
//! sized, shown and hidden with it (the glass's window is subclassed for that). Input passes
//! through it, and it never takes focus. Like the glass, it is a nine-grid that composition
//! stretches to the window's size, so the launcher's growth needs nothing per frame.

use std::sync::atomic::{AtomicI32, Ordering};

use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionNineGridBrush, CompositionStretch, Compositor, ContainerVisual};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, HTTRANSPARENT, IsIconic, IsWindowVisible, IsZoomed, LWA_ALPHA, RegisterClassW,
    SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, ShowWindow, WM_DESTROY, WM_NCHITTEST,
    WM_WINDOWPOSCHANGED, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Interface, w};
use windows_numerics::Vector2;

use crate::d3d::Gpu;

/// The shadow, in points: Gaussian softness, how far its caster's top edge sits inside the
/// window's and its bottom edge below the window's (the sides line up), and its darkest
/// opacity. Fitted to DWM's shadow of the launcher, which it replaces.
const SIGMA: f32 = 17.0;
const TOP_IN: f32 = 7.5;
const BOTTOM_OUT: f32 = 24.0;
const OPACITY: f32 = 0.34;

/// How far the shadow reaches beyond the window on each side, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Margins {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

pub(crate) fn margins(scale: f32) -> Margins {
    let reach = 3.0 * SIGMA;
    let px = |pt: f32| (pt.max(0.0) * scale).ceil() as u32;
    Margins { left: px(reach), top: px(reach - TOP_IN), right: px(reach), bottom: px(reach + BOTTOM_OUT) }
}

/// The shadow as a nine-grid source for a window `margins` in from each side: black,
/// premultiplied (BGRA), with the nine-grid's insets (left, top, right, bottom).
pub struct ShadowImage {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub insets: [u32; 4],
}

pub fn shadow_image(scale: f32) -> ShadowImage {
    let m = margins(scale);
    let e = crate::glass::corner_extent(crate::glass::RADIUS * scale);
    let (sigma, top_in, bottom_out) = (SIGMA * scale, TOP_IN * scale, BOTTOM_OUT * scale);
    let (ml, mt, mr, mb) = (m.left as usize, m.top as usize, m.right as usize, m.bottom as usize);
    let ec = e.ceil() as usize;
    let cells = [ml + ec, mt + ec, mr + ec, mb + ec];
    let (width, height) = (cells[0] + cells[2] + 2, cells[1] + cells[3] + 2);
    // Drawn first on a canvas where the edges are long enough that the blur around one corner
    // never sees another; the nine-grid keeps the corner cells and the middle of each edge.
    let reach = (3.0 * sigma).ceil() as usize;
    let (gap_x, gap_y) = (reach, reach + top_in.ceil() as usize + bottom_out.ceil() as usize);
    let (cw, ch) = (width + 2 * gap_x, height + 2 * gap_y);
    let (win_w, win_h) = ((cw - ml - mr) as f32, (ch - mt - mb) as f32);
    let window = |x: usize, y: usize| {
        let (px, py) = (x as f32 + 0.5 - ml as f32, y as f32 + 0.5 - mt as f32);
        (crate::glass::depth(px, py, win_w, win_h, e) + 0.5).clamp(0.0, 1.0)
    };
    let caster: Vec<f32> = (0..cw * ch)
        .map(|i| {
            let (px, py) = ((i % cw) as f32 + 0.5 - ml as f32, (i / cw) as f32 + 0.5 - mt as f32 - top_in);
            (crate::glass::depth(px, py, win_w, win_h - top_in + bottom_out, e) + 0.5).clamp(0.0, 1.0)
        })
        .collect();
    let shadow = blur(caster, cw, ch, sigma);

    // Image column/row → canvas: the corner cells as they are, and the two that are stretched
    // between them from right next to each cell, so both ends meet their corner without a step
    // (a soft shadow still feels the corner a little way past it).
    let from = |i: usize, lo: usize, gap: usize| if i <= lo { i } else { i + 2 * gap };
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let (bx, by) = (from(x, cells[0], gap_x), from(y, cells[1], gap_y));
            // Hollow under the glass: its backdrop would otherwise blur the shadow in.
            let a = OPACITY * shadow[by * cw + bx] * (1.0 - window(bx, by));
            pixels.extend_from_slice(&[0, 0, 0, (a * 255.0).round() as u8]);
        }
    }
    ShadowImage { pixels, width: width as u32, height: height as u32, insets: cells.map(|c| c as u32) }
}

/// A Gaussian blur of a `w` × `h` image, made of three box blurs along each axis.
fn blur(mut image: Vec<f32>, w: usize, h: usize, sigma: f32) -> Vec<f32> {
    // Three boxes of width 2r + 1 have the variance of a Gaussian when (2r + 1)² = 4σ² + 1.
    let r = (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).round() as usize;
    let mut out = vec![0.0; w * h];
    for (n, lines, step, line_step) in [(w, h, 1, w), (h, w, w, 1)] {
        for _ in 0..3 {
            for line in 0..lines {
                let at = |i: usize| line * line_step + i * step;
                let mut sum: f32 = (0..=r.min(n - 1)).map(|i| image[at(i)]).sum();
                for i in 0..n {
                    out[at(i)] = sum / (2 * r + 1) as f32;
                    if i + r + 1 < n {
                        sum += image[at(i + r + 1)];
                    }
                    if i >= r {
                        sum -= image[at(i - r)];
                    }
                }
            }
            std::mem::swap(&mut image, &mut out);
        }
    }
    image
}
/// What the subclassed glass window needs to keep its shadow in place (lives as long as kitje).
struct Link {
    owner: isize,
    shadow: isize,
    /// Left, top, right, bottom, in pixels.
    margins: [AtomicI32; 4],
}

pub struct Shadow {
    link: &'static Link,
    _target: DesktopWindowTarget,
    /// Everything in the shadow's window: the shadow, and while the launcher appears or goes
    /// away, a copy of the glass over it (`glass::Ghost`). Scales and fades as one.
    pub(crate) outer: ContainerVisual,
    grid: CompositionNineGridBrush,
    // The picture behind the nine-grid, kept alive.
    image: Option<IDXGISwapChain1>,
}

impl Shadow {
    /// A shadow for the glass window `owner`, drawn with `compositor`. Takes DWM's away.
    pub fn new(compositor: &Compositor, owner: isize) -> windows::core::Result<Shadow> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = w!("kitje-shadow");
            let wc = WNDCLASSW { lpfnWndProc: Some(shadow_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc); // 0 if it already is: CreateWindowExW says whether it can be used
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP;
            let hwnd = CreateWindowExW(ex, class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)?;
            let built = (|| {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
                let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
                let grid = compositor.CreateNineGridBrush()?;
                grid.SetIsCenterHollow(true)?;
                let outer = compositor.CreateContainerVisual()?;
                outer.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
                let sprite = compositor.CreateSpriteVisual()?;
                sprite.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
                sprite.SetBrush(&grid)?;
                outer.Children()?.InsertAtTop(&sprite)?;
                target.SetRoot(&outer)?;
                Ok((target, grid, outer))
            })();
            let (target, grid, outer) = match built {
                Ok(parts) => parts,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            let link: &'static Link = Box::leak(Box::new(Link { owner, shadow: hwnd.0 as isize, margins: Default::default() }));
            if !SetWindowSubclass(HWND(owner as *mut _), Some(follow), 1, link as *const Link as usize).as_bool() {
                let _ = DestroyWindow(hwnd);
                return Err(windows::core::Error::from_win32());
            }
            crate::win::drop_dwm_shadow(owner);
            Ok(Shadow { link, _target: target, outer, grid, image: None })
        }
    }

    /// The shadow's window.
    pub(crate) fn hwnd(&self) -> isize {
        self.link.shadow
    }

    /// How far the shadow's window reaches beyond the glass's: left, top, right, bottom, in pixels.
    pub(crate) fn margins_px(&self) -> [f32; 4] {
        [0, 1, 2, 3].map(|i| self.link.margins[i].load(Ordering::Relaxed) as f32)
    }

    /// Redraw the shadow for the window's scale (pixels per point).
    pub fn set_scale(&mut self, gpu: &Gpu, compositor: &Compositor, scale: f32) -> windows::core::Result<()> {
        let image = shadow_image(scale);
        let swap_chain = gpu.image(&image.pixels, [image.width, image.height])?;
        let surface = unsafe { compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap_chain)? };
        let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        self.grid.SetSource(&brush)?;
        let [l, t, r, b] = image.insets.map(|i| i as f32);
        self.grid.SetInsetsWithValues(l, t, r, b)?;
        self.image = Some(swap_chain);
        let m = margins(scale);
        for (slot, v) in self.link.margins.iter().zip([m.left, m.top, m.right, m.bottom]) {
            slot.store(v as i32, Ordering::Relaxed);
        }
        unsafe { place(self.link) };
        Ok(())
    }
}

unsafe extern "system" fn shadow_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The glass window's subclass: its shadow follows every move, resize, show and hide.
unsafe extern "system" fn follow(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, data: usize) -> LRESULT {
    let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    let link = unsafe { &*(data as *const Link) };
    match msg {
        WM_WINDOWPOSCHANGED => unsafe { place(link) },
        WM_DESTROY => unsafe {
            let _ = DestroyWindow(HWND(link.shadow as *mut _));
        },
        _ => {}
    }
    result
}

/// Put the shadow around and just below the glass window, or hide it with the window (and
/// while it is maximized: then it has no edges to cast one).
unsafe fn place(link: &Link) {
    let (owner, shadow) = (HWND(link.owner as *mut _), HWND(link.shadow as *mut _));
    unsafe {
        if !IsWindowVisible(owner).as_bool() || IsIconic(owner).as_bool() || IsZoomed(owner).as_bool() {
            let _ = ShowWindow(shadow, SW_HIDE);
            return;
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(owner, &mut r);
        let [ml, mt, mr, mb] = [0, 1, 2, 3].map(|i| link.margins[i].load(Ordering::Relaxed));
        let (x, y) = (r.left - ml, r.top - mt);
        let (w, h) = (r.right - r.left + ml + mr, r.bottom - r.top + mt + mb);
        let _ = SetWindowPos(shadow, Some(owner), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The alpha at (x, y), or 0 outside the image.
    fn alpha(img: &ShadowImage, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= img.width as i64 || y >= img.height as i64 {
            return 0;
        }
        img.pixels[((y as usize * img.width as usize + x as usize) * 4) + 3]
    }

    #[test]
    fn shadow_looks_like_the_dwm_shadow_it_replaces() {
        // Darkness on white (255 − red, which is the alpha of black) measured around DWM's
        // shadow of the launcher at 200 %, by pixels out from the window's edge.
        let img = shadow_image(2.0);
        let m = margins(2.0);
        let (col, row) = (img.insets[0] as i64, img.insets[1] as i64); // the stretched middle
        let bottom = img.height as i64 - m.bottom as i64;
        let checks = [
            ("below", 1, 79, alpha(&img, col, bottom)),
            ("below", 16, 68, alpha(&img, col, bottom + 15)),
            ("below", 48, 43, alpha(&img, col, bottom + 47)),
            ("below", 96, 14, alpha(&img, col, bottom + 95)),
            ("above", 1, 28, alpha(&img, col, m.top as i64 - 1)),
            ("above", 16, 15, alpha(&img, col, m.top as i64 - 16)),
            ("beside", 1, 43, alpha(&img, m.left as i64 - 1, row)),
            ("beside", 16, 28, alpha(&img, m.left as i64 - 16, row)),
            ("beside", 32, 15, alpha(&img, m.left as i64 - 32, row)),
        ];
        let off: Vec<_> = checks.iter().filter(|c| (c.3 as i32 - c.2).abs() > 10).collect();
        assert!(off.is_empty(), "(where, px out, DWM, ours): {off:?}");
    }

    #[test]
    fn shadow_reaches_into_the_cut_away_corners() {
        let img = shadow_image(1.0);
        let m = margins(1.0);
        let (l, t, b) = (m.left as i64, m.top as i64, img.height as i64 - m.bottom as i64);
        // The window's own corner pixels lie outside the curve. DWM left them unshadowed, lighter
        // than the shadow just outside the window; here the shadow only fades going outwards.
        let (corner, beyond) = (alpha(&img, l, b - 1), alpha(&img, l - 1, b));
        assert!(corner > beyond && beyond > 0, "bottom-left corner {corner}, then {beyond}");
        let (corner, beyond) = (alpha(&img, l, t), alpha(&img, l - 1, t - 1));
        assert!(corner > 0 && corner >= beyond, "top-left corner {corner}, then {beyond}");
    }

    #[test]
    fn shadow_is_hollow_under_the_glass() {
        let img = shadow_image(1.0);
        let m = margins(1.0);
        let (l, t, col) = (m.left as i64, m.top as i64, img.insets[0] as i64);
        assert_eq!(alpha(&img, col, t + 2), 0, "under the top edge");
        // Past the curve, which cuts about 8 px in along the diagonal.
        assert_eq!(alpha(&img, l + 10, t + 10), 0, "under the corner");
    }

    #[test]
    fn shadow_falls_below_and_fades_out() {
        let img = shadow_image(1.0);
        let m = margins(1.0);
        let (col, row) = (img.insets[0] as i64, img.insets[1] as i64);
        let bottom = img.height as i64 - m.bottom as i64;
        assert!(alpha(&img, col, bottom + 2) > alpha(&img, col, m.top as i64 - 3), "darker below");
        assert!(alpha(&img, col, 0) <= 1, "gone at the top");
        assert!(alpha(&img, col, img.height as i64 - 1) <= 1, "gone at the bottom");
        assert!(alpha(&img, 0, row) <= 1, "gone at the side");
    }

    #[test]
    fn corners_meet_the_stretched_edges_without_a_step() {
        let img = shadow_image(1.0);
        let (cell_x, cell_y) = (img.insets[0] as i64, img.insets[1] as i64);
        for y in 0..img.height as i64 {
            let (corner, edge) = (alpha(&img, cell_x - 1, y), alpha(&img, cell_x, y));
            assert!(corner.abs_diff(edge) <= 2, "row {y}: {corner} then {edge}");
        }
        for x in 0..img.width as i64 {
            let (corner, edge) = (alpha(&img, x, cell_y - 1), alpha(&img, x, cell_y));
            assert!(corner.abs_diff(edge) <= 2, "column {x}: {corner} then {edge}");
        }
    }
}