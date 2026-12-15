//! The launcher's rounded acrylic (roadmap #30, decision in #10, research in research/glass.md
//! on the research/glass branch): Windows.UI.Composition draws the window instead of DWM's
//! acrylic, so the corners can be 20 px instead of DWM's fixed 8 px.
//!
//! Bottom to top: the host backdrop (what is behind the window, blurred by the system, the same
//! source as system acrylic), a tint, egui's swap chain, and a hairline border. Each layer is
//! sized relative to the window and cut by the same nine-grid mask with rounded corners, so DWM
//! keeps them at the window's size by itself while kitje animates the height; nothing in this
//! tree changes per frame. (The research found that per-frame changes to visual sizes showed up
//! only after the animation had ended; this way there are none.) The acrylic grain is drawn by
//! egui, since composition cannot tile a texture without effects.

use eframe::egui::Color32;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionColorBrush, CompositionNineGridBrush, CompositionStretch, Compositor, ContainerVisual,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl};
use windows::UI::Composition::CompositionEffectSourceParameter;
use windows::Win32::System::WinRT::Graphics::Direct2D::{GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, implement};use windows_numerics::Vector2;

use crate::d3d::Gpu;

/// The corner radius in points (at 100 % scaling).
pub const RADIUS: f32 = 20.0;
/// The grain texture's side in pixels, and how strongly it is laid over the tint (acrylic's
/// noise is at 2 %, which is 5 of 255).
pub const GRAIN_SIDE: usize = 64;
pub const GRAIN_COLOR: Color32 = Color32::from_rgba_premultiplied(5, 5, 5, 5);

/// The window's backdrop as egui draws it: the tint over DWM's acrylic, or on the glass (where
/// the tint is in the composition tree) acrylic's grain. `grain` keeps the texture.
pub fn paint_backdrop(painter: &eframe::egui::Painter, rect: eframe::egui::Rect, tint: Color32, grain: &mut Option<eframe::egui::TextureHandle>) {
    use eframe::egui::{CornerRadius, Mesh, Pos2, Rect};
    if !crate::win::glass() {
        painter.rect_filled(rect, CornerRadius::ZERO, tint);
        return;
    }
    let texture = grain.get_or_insert_with(|| self::grain(painter.ctx()));
    let mut mesh = Mesh::with_texture(texture.id());
    let tiles = rect.size() / GRAIN_SIDE as f32;
    mesh.add_rect_with_uv(rect, Rect::from_min_size(Pos2::ZERO, tiles), GRAIN_COLOR);
    painter.add(mesh);
}

/// Acrylic's grain: grey noise, tiled.
fn grain(ctx: &eframe::egui::Context) -> eframe::egui::TextureHandle {
    let mut state: u32 = 0x9E37_79B9;
    let pixels: Vec<Color32> = (0..GRAIN_SIDE * GRAIN_SIDE)
        .map(|_| {
            // xorshift32: the same grain every time.
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            Color32::from_gray((state >> 24) as u8)
        })
        .collect();
    let image = eframe::egui::ColorImage::new([GRAIN_SIDE, GRAIN_SIDE], pixels);
    ctx.load_texture("kitje-grain", image, eframe::egui::TextureOptions::NEAREST_REPEAT)
}
/// A rounded corner's coverage as a nine-grid source: a square of `side` pixels whose corners
/// are rounded with `radius` pixels, white and premultiplied (BGRA). With `stroke`, only a ring
/// that wide along the edge. The corners are `inset` pixels; the middle stretches.
pub struct MaskImage {
    pub pixels: Vec<u8>,
    pub side: u32,
    pub inset: u32,
}

/// How much of the pixel at (x, y) lies inside a `side`-square with corners rounded by `r`,
/// shrunk by `by` pixels on every side.
fn coverage(x: u32, y: u32, side: f32, r: f32, by: f32) -> f32 {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let (lo, hi) = (by, side - by);
    let r = (r - by).max(0.0);
    // Distance outside the straight edges, then around the corner circle.
    let cx = px.clamp(lo + r, hi - r);
    let cy = py.clamp(lo + r, hi - r);
    let in_corner = (px - cx).abs() > 0.0 && (py - cy).abs() > 0.0;
    let edge = if in_corner {
        r - ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
    } else {
        // Inside a straight edge band: the distance to the nearest edge.
        (px - lo).min(hi - px).min(py - lo).min(hi - py)
    };
    (edge + 0.5).clamp(0.0, 1.0)
}

pub fn mask_image(radius: f32, stroke: Option<f32>) -> MaskImage {
    let inset = radius.ceil().max(1.0) as u32;
    let side = inset * 2 + 2;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let outer = coverage(x, y, side as f32, radius, 0.0);
            let a = match stroke {
                Some(w) => (outer - coverage(x, y, side as f32, radius, w)).max(0.0),
                None => outer,
            };
            let v = (a * 255.0).round() as u8;
            pixels.extend_from_slice(&[v, v, v, v]);
        }
    }
    MaskImage { pixels, side, inset }
}

/// Direct2D's Composite effect in "destination in" mode: the first source, kept where the
/// second is opaque. A mask brush does not take the host backdrop as its source; an effect does
/// (that is how acrylic itself is built).
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct KeepWhere {
    name: std::sync::Mutex<HSTRING>,
    sources: [IGraphicsEffectSource; 2],
}

/// CLSID_D2D1Composite.
const D2D1_COMPOSITE: GUID = GUID::from_u128(0x48fc9f51_f6ac_48f1_8b58_3b28ac46f76d);
const D2D1_COMPOSITE_MODE_DESTINATION_IN: u32 = 3;

impl IGraphicsEffect_Impl for KeepWhere_Impl {
    fn Name(&self) -> windows::core::Result<HSTRING> {
        Ok(self.name.lock().unwrap().clone())
    }

    fn SetName(&self, name: &HSTRING) -> windows::core::Result<()> {
        *self.name.lock().unwrap() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for KeepWhere_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for KeepWhere_Impl {
    fn GetEffectId(&self) -> windows::core::Result<GUID> {
        Ok(D2D1_COMPOSITE)
    }

    fn GetNamedPropertyMapping(&self, _name: &PCWSTR, _index: *mut u32, _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> windows::core::Result<()> {
        // Nothing here is animated by name.
        Err(windows::Win32::Foundation::E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> windows::core::Result<u32> {
        Ok(1)
    }

    fn GetProperty(&self, index: u32) -> windows::core::Result<IPropertyValue> {
        match index {
            0 => PropertyValue::CreateUInt32(D2D1_COMPOSITE_MODE_DESTINATION_IN)?.cast(),
            _ => Err(windows::Win32::Foundation::E_BOUNDS.into()),
        }
    }

    fn GetSource(&self, index: u32) -> windows::core::Result<IGraphicsEffectSource> {
        self.sources.get(index as usize).cloned().ok_or_else(|| windows::Win32::Foundation::E_BOUNDS.into())
    }

    fn GetSourceCount(&self) -> windows::core::Result<u32> {
        Ok(self.sources.len() as u32)
    }
}

fn color(c: Color32) -> Color {
    // Color32 is premultiplied; composition wants straight alpha.
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color { A: a, R: r, G: g, B: b }
}

pub struct Glass {
    _queue: DispatcherQueueController,
    _target: DesktopWindowTarget,
    compositor: Compositor,
    root: ContainerVisual,
    tint: CompositionColorBrush,
    border: CompositionColorBrush,
    fill_mask: CompositionNineGridBrush,
    ring_mask: CompositionNineGridBrush,
    // The pictures behind the masks, kept alive.
    images: Vec<IDXGISwapChain1>,
    content: Option<windows::UI::Composition::SpriteVisual>,
    scale: f32,
    colors: (Color32, Color32),
}

impl Glass {
    /// Put the glass in `hwnd`, with `swap_chain` (egui's picture) on it. Fails where the
    /// system cannot do it (before Windows 11, or composition not starting): the caller keeps
    /// DWM's acrylic then.
    pub fn new(gpu: &Gpu, hwnd: isize, swap_chain: &IDXGISwapChain1, scale: f32) -> windows::core::Result<Glass> {
        if !crate::win::use_host_backdrop(hwnd) {
            return Err(windows::core::Error::new(windows::core::HRESULT(0x80004001u32 as i32), "DWMWA_USE_HOSTBACKDROPBRUSH is not supported"));
        }
        unsafe {
            // Composition needs a dispatcher queue on this thread; winit pumps its messages.
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })?;
            let c = Compositor::new()?;
            let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(windows::Win32::Foundation::HWND(hwnd as *mut _), false)?;
            let root = c.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            target.SetRoot(&root)?;

            let fill_mask = c.CreateNineGridBrush()?;
            let ring_mask = c.CreateNineGridBrush()?;
            ring_mask.SetIsCenterHollow(true)?;
            let tint = c.CreateColorBrush()?;
            let border = c.CreateColorBrush()?;
            let mut glass = Glass {
                _queue: queue,
                _target: target,
                compositor: c.clone(),
                root,
                tint,
                border,
                fill_mask,
                ring_mask,
                images: Vec::new(),
                content: None,
                scale: 0.0,
                colors: (Color32::TRANSPARENT, Color32::TRANSPARENT),
            };
            glass.set_scale(gpu, scale)?;
            glass.add_backdrop()?;
            let tint: CompositionBrush = glass.tint.cast()?;
            glass.add_layer(&tint, false)?;
            glass.set_content(swap_chain)?;
            let border: CompositionBrush = glass.border.cast()?;
            glass.add_layer(&border, true)?;
            Ok(glass)
        }
    }

    /// The blurred backdrop, cut by the rounded mask through an effect.
    fn add_backdrop(&self) -> windows::core::Result<()> {
        let c = &self.compositor;
        let effect: IGraphicsEffect = KeepWhere {
            name: std::sync::Mutex::new(HSTRING::from("RoundedBackdrop")),
            sources: [
                CompositionEffectSourceParameter::Create(&HSTRING::from("backdrop"))?.cast()?,
                CompositionEffectSourceParameter::Create(&HSTRING::from("mask"))?.cast()?,
            ],
        }
        .into();
        let brush = c.CreateEffectFactory(&effect)?.CreateBrush()?;
        brush.SetSourceParameter(&HSTRING::from("backdrop"), &c.CreateHostBackdropBrush()?)?;
        brush.SetSourceParameter(&HSTRING::from("mask"), &self.fill_mask)?;
        let sprite = c.CreateSpriteVisual()?;
        sprite.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        sprite.SetBrush(&brush)?;
        self.root.Children()?.InsertAtTop(&sprite)
    }

    /// A sprite as big as the window, showing `brush` through the rounded mask (or the ring).
    fn add_layer(&self, brush: &CompositionBrush, ring: bool) -> windows::core::Result<windows::UI::Composition::SpriteVisual> {
        let c = &self.compositor;
        let masked = c.CreateMaskBrush()?;
        masked.SetSource(brush)?;
        masked.SetMask(if ring { &self.ring_mask } else { &self.fill_mask })?;
        let sprite = c.CreateSpriteVisual()?;
        sprite.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        sprite.SetBrush(&masked)?;
        self.root.Children()?.InsertAtTop(&sprite)?;
        Ok(sprite)
    }

    /// Show `swap_chain` as egui's layer (again, after the graphics device was recreated).
    pub fn set_content(&mut self, swap_chain: &IDXGISwapChain1) -> windows::core::Result<()> {
        let c = &self.compositor;
        let surface = unsafe { c.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(swap_chain)? };
        let brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        // Drawn at its own size from the top left: while the window grows, the new strip
        // shows the tint until egui's next frame.
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        let brush: CompositionBrush = brush.cast()?;
        let sprite = match self.content.take() {
            Some(old) => {
                let masked = c.CreateMaskBrush()?;
                masked.SetSource(&brush)?;
                masked.SetMask(&self.fill_mask)?;
                old.SetBrush(&masked)?;
                old
            }
            None => self.add_layer(&brush, false)?,
        };
        self.content = Some(sprite);
        Ok(())
    }

    /// After the graphics device was recreated: the masks and egui's layer again.
    pub fn rebuild(&mut self, gpu: &Gpu, swap_chain: &IDXGISwapChain1) -> windows::core::Result<()> {
        let scale = self.scale;
        self.scale = 0.0;
        self.set_scale(gpu, scale)?;
        self.set_content(swap_chain)
    }

    /// Redraw the masks for the window's scale (pixels per point).
    pub fn set_scale(&mut self, gpu: &Gpu, scale: f32) -> windows::core::Result<()> {
        if (scale - self.scale).abs() < 0.01 {
            return Ok(());
        }
        let radius = RADIUS * scale;
        // A hairline one point wide, as DWM draws its border.
        let fill = mask_image(radius, None);
        let ring = mask_image(radius, Some(scale.max(1.0).round()));
        let mut images = Vec::new();
        for (image, grid) in [(fill, &self.fill_mask), (ring, &self.ring_mask)] {
            let swap_chain = gpu.image(&image.pixels, [image.side, image.side])?;
            let surface = unsafe { self.compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap_chain)? };
            let brush = self.compositor.CreateSurfaceBrushWithSurface(&surface)?;
            brush.SetStretch(CompositionStretch::Fill)?;
            grid.SetSource(&brush)?;
            grid.SetInsets(image.inset as f32)?;
            images.push(swap_chain);
        }
        self.images = images;
        self.scale = scale;
        Ok(())
    }

    /// The tint over the backdrop and the border's colour (they follow the theme).
    pub fn set_colors(&mut self, (tint, border): (Color32, Color32)) -> windows::core::Result<()> {
        if (tint, border) == self.colors {
            return Ok(());
        }
        self.tint.SetColor(color(tint))?;
        self.border.SetColor(color(border))?;
        self.colors = (tint, border);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(m: &MaskImage, x: u32, y: u32) -> u8 {
        m.pixels[((y * m.side + x) * 4 + 3) as usize]
    }

    #[test]
    fn mask_rounds_the_corners_and_fills_the_rest() {
        let m = mask_image(20.0, None);
        assert_eq!((m.side, m.inset), (42, 20));
        assert_eq!(alpha(&m, 0, 0), 0, "the very corner is cut away");
        assert_eq!(alpha(&m, m.side - 1, m.side - 1), 0, "every corner");
        assert_eq!(alpha(&m, 0, 21), 255, "the straight edge is solid");
        assert_eq!(alpha(&m, 21, 21), 255, "the middle is solid");
        // On row 10 the curve is 20 - √(20² - 9.5²) ≈ 2.4 px in: pixel 2 is partly covered.
        let soft = alpha(&m, 2, 10);
        assert!(soft > 0 && soft < 255, "anti-aliased edge, got {soft}");
        assert_eq!((alpha(&m, 0, 10), alpha(&m, 4, 10)), (0, 255));
    }

    #[test]
    fn ring_is_a_hairline_along_the_edge() {
        let m = mask_image(20.0, Some(1.0));
        assert_eq!(alpha(&m, 0, 21), 255, "the outer pixel of a straight edge");
        assert_eq!(alpha(&m, 1, 21), 0, "one pixel wide");
        assert_eq!(alpha(&m, 21, 21), 0, "hollow inside");
        assert_eq!(alpha(&m, 0, 0), 0, "nothing outside the corner");
        assert!(alpha(&m, 6, 6) > 0, "follows the curve");
    }
}
