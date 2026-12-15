//! The launcher's own event loop: what eframe did for its one window, with egui drawn by
//! Direct3D 11 into a composition swap chain (`d3d`) instead of OpenGL. Input, the input
//! method, the cursor and the clipboard go through egui-winit as before; the window is made
//! from the same `ViewportBuilder`, so it keeps its DWM acrylic and corners.
//!
//! Like eframe, a hidden window runs no UI: `win::show` asks for a repaint, which runs it again.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, ViewportBuilder, ViewportId, ViewportInfo};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Window, WindowId};

use crate::app::Kitje;
use crate::d3d::{Gpu, Painter, Surface};
use crate::glass::Glass;
use crate::win;

/// The launcher clears to fully transparent, as before.
const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
/// The launcher hides or shows itself on its second frame: run that many while hidden.
const STARTUP_FRAMES: u64 = 2;

pub enum Error {
    /// Direct3D 11 or composition cannot be used here: use eframe's renderer instead.
    Unavailable(String),
    /// Failed after the event loop existed; another renderer cannot start in this process.
    Fatal(String),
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

struct Runner {
    graphics: Graphics,
    builder: ViewportBuilder,
    ctx: egui::Context,
    window: Option<Arc<Window>>,
    surface: Option<Surface>,
    /// The rounded composition glass (#30); without it, DWM's acrylic (`Surface` shows egui).
    glass: Option<Glass>,
    state: Option<egui_winit::State>,
    app: Option<Kitje>,
    info: ViewportInfo,
    actions: Vec<egui_winit::ActionRequested>,
    next_paint: Option<Instant>,
    frames: u64,
    error: Option<String>,
}

pub fn run(builder: ViewportBuilder) -> Result<(), Error> {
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
        graphics,
        builder: builder.with_visible(false),
        ctx,
        window: None,
        surface: None,
        glass: None,
        state: None,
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

impl Runner {
    fn fail(&mut self, event_loop: &ActiveEventLoop, what: &str, e: impl std::fmt::Display) {
        crate::trace(&format!("launcher window: {what}: {e}"));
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
        if let Some(glass) = self.glass.as_mut() {
            let scaled = glass.set_scale(&self.graphics.gpu, window.scale_factor() as f32);
            if let Err(e) = scaled.and_then(|()| glass.set_colors(app.glass_colors())) {
                crate::trace(&format!("launcher window: glass: {e}"));
            }
        }
        state.handle_platform_output(&window, output.platform_output);
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);

        let size = window.inner_size();
        if let Err(e) = surface.resize(&self.graphics.gpu, [size.width, size.height]) {
            crate::trace(&format!("launcher window: resize: {e}"));
        }
        let Graphics { gpu, painter } = &mut self.graphics;
        let mut textures = output.textures_delta;
        let painted = painter.paint(gpu, surface, output.pixels_per_point, &primitives, &textures, CLEAR);
        textures.clear(); // applied (or, when the device is lost, rebuilt from scratch)
        if !painted {
            self.recover(event_loop);
            return;
        }
        if let Some(viewport) = output.viewport_output.get(&ViewportId::ROOT) {
            egui_winit::process_viewport_commands(&self.ctx, &mut self.info, viewport.commands.iter().cloned(), &window, &mut self.actions);
            self.actions.clear();
        }
        self.frames += 1;
    }

    /// The graphics device went away (driver update, GPU reset): start it again and redraw.
    /// The font atlas is rebuilt; app icons come back as they are next loaded.
    fn recover(&mut self, event_loop: &ActiveEventLoop) {
        crate::trace("launcher window: graphics device lost, recreating");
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

impl ApplicationHandler<Wake> for Runner {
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
                    self.surface = Some(surface);
                    self.glass = Some(glass);
                    win::set_glass(true);
                }
                Err(e) => crate::trace(&format!("launcher window: composition glass unavailable ({e}); using DWM acrylic")),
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
        self.app = Some(Kitje::new(&self.ctx, Some(hwnd)));
        self.window = Some(window);
        self.repaint_now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else { return };
        match &event {
            // As with eframe: closing the launcher window (Alt+F4) ends kitje.
            WindowEvent::CloseRequested => {
                event_loop.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                self.paint(event_loop);
                return;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.repaint_now(),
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
