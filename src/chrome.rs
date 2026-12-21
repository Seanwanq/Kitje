//! kitje's own title bar for its windows on the glass (the settings window and the Everything
//! troubleshooter, #59): no system title bar, but the same behaviour.
//!
//! winit's undecorated windows make the whole window client area and keep the caption and
//! sizing styles, so snapping still works, but answer no hit tests. Here a subclass answers
//! them: the edges resize, the title bar's empty part is the caption (Windows drags it,
//! maximizes on a double click, snaps it and shows the system menu on a right click), and the
//! maximize button is the system's maximize button, so hovering it opens Windows 11's snap
//! layouts. That button then gets non-client mouse messages instead of egui, so the subclass
//! tracks its hover and click; egui draws all three buttons and handles minimize and close.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Ui, ViewportCommand, pos2, vec2};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTMAXBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed,
    SW_MAXIMIZE, SW_RESTORE, ShowWindow, WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE,
};

use crate::item::glyph;
use crate::style::icon_font;

/// The title bar's height and a caption button's width, in points (as Windows 11's).
pub const TITLE_H: f32 = 32.0;
const BUTTON_W: f32 = 46.0;
/// How far in from the window's edge resizing starts, in points.
const RESIZE_BORDER: f32 = 6.0;

/// What the subclass needs to answer hit tests, in client pixels; written by egui each frame.
struct Shared {
    ctx: egui::Context,
    resizable: bool,
    caption_h: AtomicI32,
    /// Where the caption buttons start (they are not caption).
    buttons_left: AtomicI32,
    /// The maximize button: left, right (it is as tall as the caption); 0, 0 without one.
    max_left: AtomicI32,
    max_right: AtomicI32,
    max_hover: AtomicBool,
    max_down: AtomicBool,
}

/// A window's title bar; `install` once the window exists.
pub struct Chrome {
    shared: &'static Shared,
    maximizable: bool,
}

/// The colours the title bar draws with.
pub struct ChromeColors {
    pub text: Color32,
    pub dark: bool,
}

impl Chrome {
    /// Take over `hwnd`'s hit tests. If Windows refuses the subclass, the window cannot be
    /// dragged or resized, but the buttons still work.
    pub fn install(hwnd: isize, ctx: &egui::Context, maximizable: bool, resizable: bool) -> Chrome {
        let shared: &'static Shared = Box::leak(Box::new(Shared {
            ctx: ctx.clone(),
            resizable,
            caption_h: AtomicI32::new(0),
            buttons_left: AtomicI32::new(i32::MAX),
            max_left: AtomicI32::new(0),
            max_right: AtomicI32::new(0),
            max_hover: AtomicBool::new(false),
            max_down: AtomicBool::new(false),
        }));
        let ok = unsafe { SetWindowSubclass(HWND(hwnd as *mut _), Some(subclass), 2, shared as *const Shared as usize) }.as_bool();
        if !ok {
            crate::trace("chrome: subclass refused");
        }
        Chrome { shared, maximizable }
    }

    /// Draw the caption buttons at the top right of `ui`'s rect (the caption is the rest of the
    /// top TITLE_H points, drawn by the caller) and act on minimize and close.
    pub fn title_bar(&self, ui: &mut Ui, c: &ChromeColors) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let ppp = ctx.pixels_per_point();
        let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
        let count = if self.maximizable { 3.0 } else { 2.0 };
        let left = full.right() - BUTTON_W * count;
        let px = |pt: f32| (pt * ppp).round() as i32;
        let s = self.shared;
        s.caption_h.store(px(TITLE_H), Ordering::Relaxed);
        s.buttons_left.store(px(left - full.left()), Ordering::Relaxed);

        let hover_fill = if c.dark { Color32::from_white_alpha(15) } else { Color32::from_black_alpha(10) };
        let down_fill = if c.dark { Color32::from_white_alpha(10) } else { Color32::from_black_alpha(6) };
        let mut x = left;
        let mut button = |glyph: char, id: &str, own_state: Option<(bool, bool)>, close: bool| -> bool {
            let r = Rect::from_min_size(pos2(x, full.top()), vec2(BUTTON_W, TITLE_H));
            x += BUTTON_W;
            let (hovered, down, clicked) = match own_state {
                Some((hovered, down)) => (hovered, down, false),
                None => {
                    let resp = ui.interact(r, egui::Id::unique("kitje-chrome").with(id), Sense::click());
                    (resp.hovered(), resp.is_pointer_button_down_on(), resp.clicked())
                }
            };
            let (fill, fg) = match (close, hovered, down) {
                (true, true, false) => (Color32::from_rgb(196, 43, 28), Color32::WHITE),
                (true, true, true) => (Color32::from_rgb(200, 64, 50), Color32::from_white_alpha(220)),
                (false, true, false) => (hover_fill, c.text),
                (false, true, true) => (down_fill, c.text.gamma_multiply(0.8)),
                _ => (Color32::TRANSPARENT, c.text),
            };
            ui.painter().rect_filled(r, CornerRadius::ZERO, fill);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, icon_font(10.0), fg);
            clicked
        };
        if button(glyph::CHROME_MINIMIZE, "min", None, false) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if self.maximizable {
            // Right after minimize.
            let max_left = left + BUTTON_W;
            s.max_left.store(px(max_left - full.left()), Ordering::Relaxed);
            s.max_right.store(px(max_left + BUTTON_W - full.left()), Ordering::Relaxed);
            let state = (s.max_hover.load(Ordering::Relaxed), s.max_down.load(Ordering::Relaxed));
            button(if maximized { glyph::CHROME_RESTORE } else { glyph::CHROME_MAXIMIZE }, "max", Some(state), false);
        }
        if button(glyph::CHROME_CLOSE, "close", None, true) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// What the point (x, y) in client pixels of a `w` × `h` window is: an edge to resize by, the
/// maximize button, the caption, or client area.
#[allow(clippy::too_many_arguments)]
fn hit(x: i32, y: i32, w: i32, h: i32, border: i32, resizable: bool, caption_h: i32, buttons_left: i32, max: (i32, i32)) -> u32 {
    if resizable {
        let (l, r, t, b) = (x < border, x >= w - border, y < border, y >= h - border);
        match (l, r, t, b) {
            (true, _, true, _) => return HTTOPLEFT,
            (_, true, true, _) => return HTTOPRIGHT,
            (true, _, _, true) => return HTBOTTOMLEFT,
            (_, true, _, true) => return HTBOTTOMRIGHT,
            (true, ..) => return HTLEFT,
            (_, true, ..) => return HTRIGHT,
            (_, _, true, _) => return HTTOP,
            (.., true) => return HTBOTTOM,
            _ => {}
        }
    }
    if y < caption_h {
        if max.1 > max.0 && x >= max.0 && x < max.1 {
            return HTMAXBUTTON;
        }
        if x < buttons_left {
            return HTCAPTION;
        }
    }
    HTCLIENT
}

unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, data: usize) -> LRESULT {
    let s = unsafe { &*(data as *const Shared) };
    let point = || {
        let mut p = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
        let _ = unsafe { ScreenToClient(hwnd, &mut p) };
        p
    };
    let set_hover = |on: bool| {
        if s.max_hover.swap(on, Ordering::Relaxed) != on {
            s.ctx.request_repaint();
        }
    };
    match msg {
        WM_NCHITTEST => {
            let p = point();
            let mut r = windows::Win32::Foundation::RECT::default();
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r) };
            let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
            let border = (RESIZE_BORDER * unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0).round() as i32;
            let max = (s.max_left.load(Ordering::Relaxed), s.max_right.load(Ordering::Relaxed));
            let at = hit(
                p.x,
                p.y,
                r.right,
                r.bottom,
                border,
                s.resizable && !zoomed,
                s.caption_h.load(Ordering::Relaxed),
                s.buttons_left.load(Ordering::Relaxed),
                max,
            );
            return LRESULT(at as isize);
        }
        WM_NCMOUSEMOVE => {
            let on = wparam.0 as u32 == HTMAXBUTTON;
            set_hover(on);
            if on {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = unsafe { TrackMouseEvent(&mut track) };
            }
        }
        // WM_NCMOUSELEAVE (0x2A2), and the pointer coming back into the client area.
        0x02A2 | WM_MOUSELEAVE | WM_MOUSEMOVE => {
            set_hover(false);
            if msg == 0x02A2 {
                s.max_down.store(false, Ordering::Relaxed);
            }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam.0 as u32 == HTMAXBUTTON => {
            s.max_down.store(true, Ordering::Relaxed);
            s.ctx.request_repaint();
            return LRESULT(0);
        }
        WM_NCLBUTTONUP if wparam.0 as u32 == HTMAXBUTTON => {
            if s.max_down.swap(false, Ordering::Relaxed) {
                let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
                let _ = unsafe { ShowWindow(hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE }) };
            }
            s.ctx.request_repaint();
            return LRESULT(0);
        }
        WM_NCLBUTTONUP => {
            s.max_down.store(false, Ordering::Relaxed);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 800 × 600 window with a 6 px border, a 32 px caption, buttons from x = 662, maximize
    /// at 708–754.
    fn at(x: i32, y: i32, resizable: bool) -> u32 {
        hit(x, y, 800, 600, 6, resizable, 32, 662, (708, 754))
    }

    #[test]
    fn edges_resize_when_resizable() {
        assert_eq!(at(2, 300, true), HTLEFT);
        assert_eq!(at(797, 300, true), HTRIGHT);
        assert_eq!(at(400, 1, true), HTTOP);
        assert_eq!(at(400, 598, true), HTBOTTOM);
        assert_eq!(at(1, 1, true), HTTOPLEFT);
        assert_eq!(at(799, 599, true), HTBOTTOMRIGHT);
        assert_eq!(at(2, 300, false), HTCLIENT, "maximized or fixed: no resizing");
    }

    #[test]
    fn the_title_bar_drags_except_on_its_buttons() {
        assert_eq!(at(300, 16, true), HTCAPTION);
        assert_eq!(at(680, 16, true), HTCLIENT, "minimize is egui's");
        assert_eq!(at(720, 16, true), HTMAXBUTTON, "maximize is the system's, for snap layouts");
        assert_eq!(at(780, 16, true), HTCLIENT, "close is egui's");
        assert_eq!(at(300, 40, true), HTCLIENT, "below the title bar");
    }

    #[test]
    fn no_maximize_button_without_one() {
        assert_eq!(hit(720, 16, 800, 600, 6, true, 32, 708, (0, 0)), HTCLIENT);
    }
}
