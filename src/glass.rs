//! The launcher's rounded acrylic (roadmap #30, decision in #10, research in research/glass.md
//! on the research/glass branch): Windows.UI.Composition draws the window instead of DWM's
//! acrylic, so the corners can be 20 px instead of DWM's fixed 8 px.
//!
//! Bottom to top: the host backdrop (what is behind the window, blurred by the system, the same
//! source as system acrylic) with its colours made more vivid, a light tint, egui's swap chain,
//! and a hairline border. Each layer is sized relative to the window and cut by the same
//! nine-grid mask with rounded corners, so DWM keeps them at the window's size by itself while
//! kitje animates the height; nothing in this tree changes per frame. (The research found that
//! per-frame changes to visual sizes showed up only after the animation had ended; this way
//! there are none.)
//!
//! Unlike system acrylic there is no grain and the tint lets most of the backdrop through (#58):
//! clear glass rather than frosted. The saturation keeps that from looking grey.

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

/// The corners' size in points (at 100 % scaling): as big as a circular corner of this radius.
pub const RADIUS: f32 = 20.0;
/// The corners are continuous (curvature rises from zero where they leave the straight edges,
/// like iOS's), not circular: a quarter superellipse |x|³ + |y|³ = e³ whose extent `e` along
/// each edge is 1.4 × RADIUS. At 45° it cuts in as far as the circle would (≈ 0.29 e = 0.41 r),
/// so it looks the same size. 1.4 × 20 = 28 also fits the 60 pt collapsed launcher (≤ 30).
const SMOOTH_EXTENT: f32 = 1.4;
const SMOOTH_POWER: f32 = 3.0;
/// How much more saturated the blurred backdrop is drawn than it is (1 = as it is).
pub const SATURATION: f32 = 1.7;

/// The window's backdrop as egui draws it: the tint over DWM's acrylic; nothing on the glass,
/// where the tint is in the composition tree.
pub fn paint_backdrop(painter: &eframe::egui::Painter, rect: eframe::egui::Rect, tint: Color32) {
    if !crate::win::glass() {
        painter.rect_filled(rect, eframe::egui::CornerRadius::ZERO, tint);
    }
}

/// The colour matrix that scales saturation by `s` around Rec. 709 luminance, as Direct2D's
/// D2D1_MATRIX_5X4_F (row by row: what R, G, B, A and a constant add to R, G, B, A). Greys stay
/// as they are, so it works on premultiplied colours too.
pub(crate) fn saturation_matrix(s: f32) -> [f32; 20] {
    let (r, g, b) = (0.2126 * (1.0 - s), 0.7152 * (1.0 - s), 0.0722 * (1.0 - s));
    #[rustfmt::skip]
    let m = [
        r + s, r,     r,     0.0,
        g,     g + s, g,     0.0,
        b,     b,     b + s, 0.0,
        0.0,   0.0,   0.0,   1.0,
        0.0,   0.0,   0.0,   0.0,
    ];
    m
}
/// A rounded corner's coverage as a nine-grid source: a square of `side` pixels whose corners
/// are rounded with `radius` pixels, white and premultiplied (BGRA). With `stroke`, only a ring
/// that wide along the edge. The corners are `inset` pixels; the middle stretches.
pub struct MaskImage {
    pub pixels: Vec<u8>,
    pub side: u32,
    pub inset: u32,
}

/// How far inside the edge of a `w` × `h` rectangle with continuous corners of extent `e` the
/// point (px, py) is (negative outside), in pixels.
pub(crate) fn depth(px: f32, py: f32, w: f32, h: f32, e: f32) -> f32 {
    let (dx, dy) = ((e - px).max(px - (w - e)), (e - py).max(py - (h - e)));
    if dx <= 0.0 || dy <= 0.0 {
        // Along a straight edge: the distance to the nearest edge.
        return px.min(w - px).min(py).min(h - py);
    }
    // In a corner: the superellipse's implicit value over its gradient's length, which is the
    // distance to the curve to first order (exact on the straight edges and the diagonal's
    // direction, within a few hundredths of a pixel near the curve).
    let n = SMOOTH_POWER;
    let g = (dx.powf(n) + dy.powf(n)).powf(1.0 / n);
    let grad = (dx.powf(n - 1.0).powi(2) + dy.powf(n - 1.0).powi(2)).sqrt() / g.powf(n - 1.0);
    (e - g) / grad
}

/// How much of the pixel at (x, y) lies at least `by` pixels inside the shape.
fn coverage(x: u32, y: u32, side: f32, e: f32, by: f32) -> f32 {
    (depth(x as f32 + 0.5, y as f32 + 0.5, side, side, e) - by + 0.5).clamp(0.0, 1.0)
}

/// How far along each edge a corner as big as a circular one of `radius` pixels reaches.
pub(crate) fn corner_extent(radius: f32) -> f32 {
    radius * SMOOTH_EXTENT
}

/// The mask for corners as big as circular ones of `radius` pixels (see `SMOOTH_EXTENT`).
pub fn mask_image(radius: f32, stroke: Option<f32>) -> MaskImage {
    let radius = corner_extent(radius);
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

/// A Direct2D effect described for composition, which builds it from the effect's id, its
/// properties by index and its sources. A mask brush does not take the host backdrop as its
/// source; an effect does (that is how acrylic itself is built).
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct D2dEffect {
    name: std::sync::Mutex<HSTRING>,
    id: GUID,
    properties: Vec<IPropertyValue>,
    sources: Vec<IGraphicsEffectSource>,
}

/// CLSID_D2D1Composite.
const D2D1_COMPOSITE: GUID = GUID::from_u128(0x48fc9f51_f6ac_48f1_8b58_3b28ac46f76d);
const D2D1_COMPOSITE_MODE_DESTINATION_IN: u32 = 3;
/// CLSID_D2D1ColorMatrix.
const D2D1_COLOR_MATRIX: GUID = GUID::from_u128(0x921f03d6_641c_47df_852d_b4bb6153ae11);
const D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED: u32 = 1;

impl D2dEffect {
    fn effect(name: &str, id: GUID, properties: Vec<IPropertyValue>, sources: Vec<IGraphicsEffectSource>) -> IGraphicsEffect {
        D2dEffect { name: std::sync::Mutex::new(HSTRING::from(name)), id, properties, sources }.into()
    }

    /// The first source, kept where the second is opaque (Composite, "destination in").
    fn keep_where(source: IGraphicsEffectSource, mask: IGraphicsEffectSource) -> windows::core::Result<IGraphicsEffect> {
        let mode = PropertyValue::CreateUInt32(D2D1_COMPOSITE_MODE_DESTINATION_IN)?.cast()?;
        Ok(Self::effect("RoundedBackdrop", D2D1_COMPOSITE, vec![mode], vec![source, mask]))
    }

    /// `source` with its saturation scaled by `s` (ColorMatrix).
    fn saturate(source: IGraphicsEffectSource, s: f32) -> windows::core::Result<IGraphicsEffect> {
        let properties = vec![
            PropertyValue::CreateSingleArray(&saturation_matrix(s))?.cast()?,
            PropertyValue::CreateUInt32(D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED)?.cast()?,
            // Clamp: more saturation must not push channels past 1.
            PropertyValue::CreateBoolean(true)?.cast()?,
        ];
        Ok(Self::effect("Vivid", D2D1_COLOR_MATRIX, properties, vec![source]))
    }
}

impl IGraphicsEffect_Impl for D2dEffect_Impl {
    fn Name(&self) -> windows::core::Result<HSTRING> {
        Ok(self.name.lock().unwrap().clone())
    }

    fn SetName(&self, name: &HSTRING) -> windows::core::Result<()> {
        *self.name.lock().unwrap() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for D2dEffect_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for D2dEffect_Impl {
    fn GetEffectId(&self) -> windows::core::Result<GUID> {
        Ok(self.id)
    }

    fn GetNamedPropertyMapping(&self, _name: &PCWSTR, _index: *mut u32, _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> windows::core::Result<()> {
        // Nothing here is animated by name.
        Err(windows::Win32::Foundation::E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> windows::core::Result<u32> {
        Ok(self.properties.len() as u32)
    }

    fn GetProperty(&self, index: u32) -> windows::core::Result<IPropertyValue> {
        self.properties.get(index as usize).cloned().ok_or_else(|| windows::Win32::Foundation::E_BOUNDS.into())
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
    /// The shadow shaped like the glass; without it, DWM's square one stays.
    shadow: Option<crate::shadow::Shadow>,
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
            let shadow = crate::shadow::Shadow::new(&c, hwnd)
                .map_err(|e| crate::trace(&format!("glass: own shadow unavailable ({e}); keeping DWM's")))
                .ok();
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
                shadow,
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

    /// The blurred backdrop, more saturated and cut by the rounded mask, through effects.
    fn add_backdrop(&self) -> windows::core::Result<()> {
        let c = &self.compositor;
        let backdrop: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(&HSTRING::from("backdrop"))?.cast()?;
        let vivid: IGraphicsEffectSource = D2dEffect::saturate(backdrop, SATURATION)?.cast()?;
        let mask = CompositionEffectSourceParameter::Create(&HSTRING::from("mask"))?.cast()?;
        let effect = D2dEffect::keep_where(vivid, mask)?;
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
        if let Some(shadow) = self.shadow.as_mut() {
            shadow.set_scale(gpu, &self.compositor, scale)?;
        }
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
        let mid = m.side / 2;
        assert_eq!(alpha(&m, 0, 0), 0, "the very corner is cut away");
        assert_eq!(alpha(&m, m.side - 1, m.side - 1), 0, "every corner");
        assert_eq!(alpha(&m, 0, mid), 255, "the straight edge is solid");
        assert_eq!(alpha(&m, mid, mid), 255, "the middle is solid");
        // On row 10 the curve is 28 - ∛(28³ - 17.5³) ≈ 2.5 px in: pixel 2 is partly covered.
        let soft = alpha(&m, 2, 10);
        assert!(soft > 0 && soft < 255, "anti-aliased edge, got {soft}");
        assert_eq!((alpha(&m, 0, 10), alpha(&m, 4, 10)), (0, 255));
    }

    #[test]
    fn corner_eases_into_the_straight_edge() {
        let m = mask_image(20.0, None);
        // A circular 20 px corner is straight again by row 20; a continuous one still curves in
        // there (by about 0.2 px), so the edge's first pixel is only partly covered.
        let a = alpha(&m, 0, 20);
        assert!(a > 0 && a < 255, "row 20 still curving, got {a}");
        // Yet it looks as big as the circle: along the diagonal it cuts in about 20·(√2−1) ≈ 8.3 px,
        // so the pixel 4 in on the diagonal (centre ≈ 6.4 px from the corner) is outside.
        assert_eq!(alpha(&m, 4, 4), 0, "diagonal cut");
        assert_eq!(alpha(&m, 7, 7), 255, "inside past the cut");
    }

    /// `rgb` through a D2D1_MATRIX_5X4_F (a row vector times the matrix).
    fn apply(m: &[f32; 20], rgb: [f32; 3]) -> [f32; 3] {
        let v = [rgb[0], rgb[1], rgb[2], 1.0];
        std::array::from_fn(|col| (0..4).map(|row| v[row] * m[row * 4 + col]).sum::<f32>() + m[16 + col])
    }

    #[test]
    fn saturation_keeps_greys_and_pushes_colours_apart() {
        let m = saturation_matrix(SATURATION);
        for grey in [0.0, 0.3, 1.0] {
            let out = apply(&m, [grey; 3]);
            assert!(out.iter().all(|c| (c - grey).abs() < 1e-5), "{grey} became {out:?}");
        }
        let [r, g, b] = apply(&m, [0.6, 0.4, 0.4]);
        assert!(r > 0.6 && g < 0.4 && b < 0.4, "a reddish grey gets redder: {r} {g} {b}");
        assert_eq!(m[15], 1.0, "alpha untouched");
    }

    #[test]
    fn saturation_one_changes_nothing() {
        let m = saturation_matrix(1.0);
        let out = apply(&m, [0.2, 0.5, 0.9]);
        assert!(out.iter().zip([0.2, 0.5, 0.9]).all(|(a, b)| (a - b).abs() < 1e-6), "{out:?}");
    }

    #[test]
    fn ring_is_a_hairline_along_the_edge() {
        let m = mask_image(20.0, Some(1.0));
        let mid = m.side / 2;
        assert_eq!(alpha(&m, 0, mid), 255, "the outer pixel of a straight edge");
        assert_eq!(alpha(&m, 1, mid), 0, "one pixel wide");
        assert_eq!(alpha(&m, mid, mid), 0, "hollow inside");
        assert_eq!(alpha(&m, 0, 0), 0, "nothing outside the corner");
        assert!(alpha(&m, 6, 6) > 0, "follows the curve");
    }
}
