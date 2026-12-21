//! kitje's own event loop for one window (the launcher, the welcome wizard): what eframe did,
//! with egui drawn by Direct3D 11 into a composition swap chain (`d3d`) instead of OpenGL, on
//! the rounded glass (`glass`) where Windows can do it. Input, the input method, the cursor and
//! the clipboard go through egui-winit as before; the window is made from the same
//! `ViewportBuilder`.
//!
//! Like eframe, a hidden window runs no UI: `win::show` asks for a repaint, which runs it again.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, ViewportBuilder, ViewportCommand, ViewportId, ViewportInfo};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Window, WindowId};

use crate::d3d::{Gpu, Painter, Surface};
use crate::glass::Glass;
use crate::win;

/// kitje's windows clear to fully transparent.
const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
/// The launcher hides or shows itself on its second frame: run that many while hidden.
const STARTUP_FRAMES: u64 = 2;

/// A window's contents.
pub trait GlassApp {
    fn frame(&mut self, ui: &mut egui::Ui);
    /// The glass's tint and border for the current theme.
    fn glass_colors(&self) -> (Color32, Color32);
    /// How the glass should start moving after this frame, if at all (the launcher's
    /// appearing and going away, #60).
    fn take_motion(&mut self) -> Option<crate::glass::Motion> {
        None
    }
}

/// How the window appears.
#[derive(Clone, Copy, PartialEq)]
pub enum Show {
    /// The app shows and hides it (the launcher starts in the tray).
    ByApp,
    /// Centred on its monitor once the first frame is drawn (as eframe's `centered`).
    CentredAfterFirstFrame,
}

pub enum Error {
    /// Direct3D 11 or composition cannot be used here: use eframe's renderer instead.
    Unavailable(String),
    /// Failed after the event loop existed; another renderer cannot start in this process.
    Fatal(String),
}

/// Whether to try this loop at all: `KITJE_RENDERER=glow` keeps eframe's OpenGL renderer.
pub fn wanted() -> bool {
    std::env::var("KITJE_RENDERER").as_deref() != Ok("glow")
}

enum Wake {
    Repaint(Instant),
}

struct Graphics {
    gpu: Gpu,
    painter: Painter,
}

impl Graphics {
    fn new() -> windows::core::Result<Graphics> {
        let gpu = Gpu::new()?;
        let painter = Painter::new(&gpu)?;
        Ok(Graphics { gpu, painter })
    }
}

type MakeApp<A> = Box<dyn FnOnce(&egui::Context, isize) -> A>;

struct Runner<A: GlassApp> {
    /// For the trace: "launcher window", "welcome window".
    name: &'static str,
    graphics: Graphics,
    builder: ViewportBuilder,
    show: Show,
    ctx: egui::Context,
    window: Option<Arc<Window>>,
    surface: Option<Surface>,
    /// The rounded composition glass (#30); without it, DWM's acrylic (`Surface` shows egui).
    glass: Option<Glass>,
    state: Option<egui_winit::State>,
    make: Option<MakeApp<A>>,
    app: Option<A>,
    info: ViewportInfo,
    actions: Vec<egui_winit::ActionRequested>,
    next_paint: Option<Instant>,
    frames: u64,
    error: Option<String>,
}

pub fn run<A: GlassApp + 'static>(
    name: &'static str,
    builder: ViewportBuilder,
    show: Show,
    make: impl FnOnce(&egui::Context, isize) -> A + 'static,
) -> Result<(), Error> {
    // Everything that can fail and still leave eframe as a way out happens before the event
    // loop exists: winit allows one per process.
    let graphics = Graphics::new().map_err(|e| Error::Unavailable(e.to_string()))?;
    let event_loop = EventLoop::<Wake>::with_user_event().build().map_err(|e| Error::Unavailable(e.to_string()))?;
    let ctx = egui::Context::default();
    let proxy = event_loop.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(Wake::Repaint(Instant::now() + info.delay));
    });
    let mut runner = Runner {
        name,
        graphics,
        builder: builder.with_visible(false),
        show,
        ctx,
        window: None,
        surface: None,
        glass: None,
        state: None,
        make: Some(Box::new(make)),
        app: None,
        info: ViewportInfo::default(),
        actions: Vec::new(),
        next_paint: None,
        frames: 0,
        error: None,
    };
    event_loop.run_app(&mut runner).map_err(|e| Error::Fatal(e.to_string()))?;
    match runner.error {
        Some(e) => Err(Error::Fatal(e)),
        None => Ok(()),
    }
}

impl<A: GlassApp> Runner<A> {
    fn trace(&self, what: &str) {
        crate::trace(&format!("{}: {what}", self.name));
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, what: &str, e: impl std::fmt::Display) {
        self.trace(&format!("{what}: {e}"));
        self.error = Some(format!("{what}: {e}"));
        event_loop.exit();
    }

    fn repaint_now(&mut self) {
        self.next_paint = Some(Instant::now());
    }

    fn paint(&mut self, event_loop: &ActiveEventLoop) {
        self.next_paint = None;
        let (Some(window), Some(state), Some(app), Some(surface)) = (self.window.clone(), self.state.as_mut(), self.app.as_mut(), self.surface.as_mut()) else {
            return;
        };
        if !window.is_visible().unwrap_or(true) && self.frames >= STARTUP_FRAMES {
            return;
        }
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &window, false);
        let mut raw_input = state.take_egui_input(&window);
        let entry = raw_input.viewports.entry(ViewportId::ROOT).or_default();
        let native = entry.native_pixels_per_point;
        *entry = self.info.clone();
        entry.native_pixels_per_point = native.or(entry.native_pixels_per_point);
        self.info.events.clear();

        let output = self.ctx.run_ui(raw_input, |ui| app.frame(ui));
        let mut problems = Vec::new();
        let motion = app.take_motion();
        let mut settle_at = None;
        if let Some(glass) = self.glass.as_mut() {
            let scaled = glass.set_scale(&self.graphics.gpu, window.scale_factor() as f32);
            let shaped = scaled.and_then(|()| glass.set_maximized(&self.graphics.gpu, window.is_maximized()));
            if let Err(e) = shaped.and_then(|()| glass.set_colors(app.glass_colors())) {
                problems.push(format!("glass: {e}"));
            }
            match motion.map_or(Ok(()), |m| glass.play(m)).and_then(|()| glass.settle()) {
                Ok(at) => settle_at = at,
                Err(e) => problems.push(format!("glass motion: {e}")),
            }
        }
        state.handle_platform_output(&window, output.platform_output);
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);

        let size = window.inner_size();
        if let Err(e) = surface.resize(&self.graphics.gpu, [size.width, size.height]) {
            problems.push(format!("resize: {e}"));
        }
        let Graphics { gpu, painter } = &mut self.graphics;
        let mut textures = output.textures_delta;
        let painted = painter.paint(gpu, surface, output.pixels_per_point, &primitives, &textures, CLEAR);
        textures.clear(); // applied (or, when the device is lost, rebuilt from scratch)
        for problem in problems {
            self.trace(&problem);
        }
        if !painted {
            self.recover(event_loop);
            return;
        }
        let mut close = false;
        if let Some(viewport) = output.viewport_output.get(&ViewportId::ROOT) {
            close = viewport.commands.iter().any(|c| matches!(c, ViewportCommand::Close));
            egui_winit::process_viewport_commands(&self.ctx, &mut self.info, viewport.commands.iter().cloned(), &window, &mut self.actions);
            self.actions.clear();
        }
        // Paint again when the glass has come in, to show it instead of its ghost.
        if let Some(at) = settle_at {
            self.next_paint = Some(self.next_paint.map_or(at, |next| next.min(at)));
        }
        self.frames += 1;
        if self.frames == 1 && self.show == Show::CentredAfterFirstFrame {
            centre(&window);
            window.set_visible(true);
            window.focus_window();
        }
        if close {
            event_loop.exit();
        }
    }

    /// The graphics device went away (driver update, GPU reset): start it again and redraw.
    /// The font atlas is rebuilt; app icons come back as they are next loaded.
    fn recover(&mut self, event_loop: &ActiveEventLoop) {
        self.trace("graphics device lost, recreating");
        let Some(window) = self.window.clone() else { return };
        let graphics = match Graphics::new() {
            Ok(g) => g,
            Err(e) => return self.fail(event_loop, "recreate graphics", e),
        };
        let size = window.inner_size();
        let host = if self.glass.is_some() { None } else { hwnd_of(&window) };
        let surface = Surface::new(&graphics.gpu, host, [size.width, size.height]).and_then(|surface| match self.glass.as_mut() {
            Some(glass) => glass.rebuild(&graphics.gpu, surface.swap_chain()).map(|()| surface),
            None => Ok(surface),
        });
        match surface {
            Ok(surface) => {
                self.surface = Some(surface);
                self.graphics = graphics;
                crate::style::install_fonts(&self.ctx);
                self.ctx.forget_all_images();
                self.repaint_now();
            }
            Err(e) => self.fail(event_loop, "recreate surface", e),
        }
    }
}

fn hwnd_of(window: &Window) -> Option<isize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// Put the window in the middle of its monitor.
fn centre(window: &Window) {
    let Some(monitor) = window.current_monitor().or_else(|| window.primary_monitor()) else { return };
    let (at, area, size) = (monitor.position(), monitor.size(), window.outer_size());
    let x = at.x + (area.width as i32 - size.width as i32) / 2;
    let y = at.y + (area.height as i32 - size.height as i32) / 2;
    window.set_outer_position(PhysicalPosition::new(x, y));
}

impl<A: GlassApp> ApplicationHandler<Wake> for Runner<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // No redirection bitmap: the window shows only what composition puts in it.
        let attributes = egui_winit::create_winit_window_attributes(&self.ctx, self.builder.clone()).with_no_redirection_bitmap(true);
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Arc::new(w),
            Err(e) => return self.fail(event_loop, "create window", e),
        };
        egui_winit::apply_viewport_builder_to_window(&self.ctx, &window, &self.builder);
        let Some(hwnd) = hwnd_of(&window) else { return self.fail(event_loop, "window handle", "not a Win32 window") };
        let size = [window.inner_size().width, window.inner_size().height];
        // The rounded glass where Windows can do it and "Transparency effects" is on; DWM's
        // acrylic otherwise, or with KITJE_BACKDROP=dwm.
        if std::env::var("KITJE_BACKDROP").as_deref() != Ok("dwm") && win::transparency_enabled() {
            let gpu = &self.graphics.gpu;
            let scale = window.scale_factor() as f32;
            let glass = Surface::new(gpu, None, size)
                .and_then(|surface| Glass::new(gpu, hwnd, surface.swap_chain(), scale).map(|glass| (surface, glass)));
            match glass {
                Ok((surface, glass)) => {
                    win::set_motion(glass.can_move());
                    self.surface = Some(surface);
                    self.glass = Some(glass);
                    win::set_glass(true);
                }
                Err(e) => self.trace(&format!("composition glass unavailable ({e}); using DWM acrylic")),
            }
        }
        if self.surface.is_none() {
            match Surface::new(&self.graphics.gpu, Some(hwnd), size) {
                Ok(surface) => self.surface = Some(surface),
                Err(e) => return self.fail(event_loop, "composition surface", e),
            }
        }
        let state = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(self.graphics.gpu.max_texture_side()),
        );
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &window, true);
        self.state = Some(state);
        if let Some(make) = self.make.take() {
            self.app = Some(make(&self.ctx, hwnd));
        }
        self.window = Some(window);
        self.repaint_now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else { return };
        match &event {
            // As with eframe: closing the window (Alt+F4) ends the loop.
            WindowEvent::CloseRequested => {
                event_loop.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                self.paint(event_loop);
                return;
            }
            // Also while the user drags an edge: Windows' sizing loop delivers redraws, not
            // `about_to_wait`.
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.repaint_now();
                window.request_redraw();
            }
            WindowEvent::Focused(_) => self.repaint_now(),
            _ => {}
        }
        if let Some(state) = self.state.as_mut()
            && state.on_window_event(&window, &event).repaint
        {
            self.repaint_now();
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: Wake) {
        let Wake::Repaint(at) = event;
        self.next_paint = Some(self.next_paint.map_or(at, |next| next.min(at)));
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.next_paint.is_some_and(|at| at <= Instant::now()) {
            self.paint(event_loop);
        }
        event_loop.set_control_flow(match self.next_paint {
            Some(at) => ControlFlow::WaitUntil(at.max(Instant::now() + Duration::from_millis(1))),
            None => ControlFlow::Wait,
        });
    }
}
