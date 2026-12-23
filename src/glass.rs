//! The launcher's rounded acrylic (roadmap #30, decision in #10, research in research/glass.md
//! on the research/glass branch): Windows.UI.Composition draws the window instead of DWM's
//! acrylic, so the corners can be 20 px instead of DWM's fixed 8 px.
//!
//! Bottom to top: the host backdrop (what is behind the window, blurred by the system, the same
//! source as system acrylic) with its colours made more vivid and its brightness smoked toward
//! the theme's (#64), a light tint, egui's swap chain,
//! and a hairline border. Each layer is sized relative to the window and cut by the same
//! nine-grid mask with rounded corners, so DWM keeps them at the window's size by itself while
//! kitje animates the height; nothing in this tree changes per frame. (The research found that
//! per-frame changes to visual sizes showed up only after the animation had ended; this way
//! there are none.)
//!
//! Unlike system acrylic there is no grain and the tint lets most of the backdrop through (#58):
//! clear glass rather than frosted. The saturation keeps that from looking grey.
//!
//! Appearing and going away (#60) are played by a copy of these layers in the shadow's window
//! (`Ghost`), which is big enough for the glass to grow.

use std::time::{Duration, Instant};

use eframe::egui::Color32;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionColorBrush, CompositionEasingFunction, CompositionEffectBrush, CompositionNineGridBrush, CompositionStretch,
    CompositionSurfaceBrush, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl};
use windows::UI::Composition::CompositionEffectSourceParameter;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, implement};
use windows_numerics::{Vector2, Vector3};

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
/// How much of the backdrop's brightness is left, toward black on the dark glass and toward
/// white on the light one (#64): smoked glass. The colours behind stay as vivid, but whatever is
/// behind, the glass stays dark (or light) enough for dim text: over a white window the dark
/// glass is grey 63 instead of 119.
pub const SMOKE: f32 = 0.45;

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

/// The backdrop's colour matrix: saturated by SATURATION, then smoked by SMOKE toward black
/// (`dark`: c × k) or toward white (1 − (1 − c) × k). The effect applies it to straight
/// (unpremultiplied) colours, so the constant row is safe.
pub(crate) fn backdrop_matrix(dark: bool) -> [f32; 20] {
    let mut m = saturation_matrix(SATURATION);
    for row in 0..4 {
        for col in 0..3 {
            m[row * 4 + col] *= SMOKE;
        }
    }
    if !dark {
        for col in 0..3 {
            m[16 + col] += 1.0 - SMOKE;
        }
    }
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
    /// Properties composition can animate, by name ("BlurAmount") and index.
    named: &'static [(&'static str, u32)],
}

/// CLSID_D2D1Composite.
const D2D1_COMPOSITE: GUID = GUID::from_u128(0x48fc9f51_f6ac_48f1_8b58_3b28ac46f76d);
const D2D1_COMPOSITE_MODE_DESTINATION_IN: u32 = 3;
/// CLSID_D2D1ColorMatrix.
const D2D1_COLOR_MATRIX: GUID = GUID::from_u128(0x921f03d6_641c_47df_852d_b4bb6153ae11);
const D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED: u32 = 1;
/// CLSID_D2D1GaussianBlur.
const D2D1_GAUSSIAN_BLUR: GUID = GUID::from_u128(0x1feb6d69_2fe6_4ac9_8c58_1d7f93e7a6a5);
const D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED: u32 = 1;
const D2D1_BORDER_MODE_SOFT: u32 = 0;
/// The ghost's blur, as composition animates it: "<effect name>.<property name>".
const BLUR_AMOUNT: &str = "Blur.BlurAmount";

impl D2dEffect {
    fn effect(name: &str, id: GUID, properties: Vec<IPropertyValue>, sources: Vec<IGraphicsEffectSource>) -> IGraphicsEffect {
        D2dEffect { name: std::sync::Mutex::new(HSTRING::from(name)), id, properties, sources, named: &[] }.into()
    }

    /// `source` blurred, its standard deviation animatable as `BLUR_AMOUNT` (GaussianBlur).
    fn blur(source: IGraphicsEffectSource) -> windows::core::Result<IGraphicsEffect> {
        let properties = vec![
            PropertyValue::CreateSingle(0.0)?.cast()?,
            PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED)?.cast()?,
            PropertyValue::CreateUInt32(D2D1_BORDER_MODE_SOFT)?.cast()?,
        ];
        let name = std::sync::Mutex::new(HSTRING::from("Blur"));
        Ok(D2dEffect { name, id: D2D1_GAUSSIAN_BLUR, properties, sources: vec![source], named: &[("BlurAmount", 0)] }.into())
    }

    /// The first source, kept where the second is opaque (Composite, "destination in").
    fn keep_where(source: IGraphicsEffectSource, mask: IGraphicsEffectSource) -> windows::core::Result<IGraphicsEffect> {
        let mode = PropertyValue::CreateUInt32(D2D1_COMPOSITE_MODE_DESTINATION_IN)?.cast()?;
        Ok(Self::effect("RoundedBackdrop", D2D1_COMPOSITE, vec![mode], vec![source, mask]))
    }

    /// `source` through `matrix` (ColorMatrix).
    fn color_matrix(source: IGraphicsEffectSource, matrix: &[f32; 20]) -> windows::core::Result<IGraphicsEffect> {
        let properties = vec![
            PropertyValue::CreateSingleArray(matrix)?.cast()?,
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

    fn GetNamedPropertyMapping(&self, name: &PCWSTR, index: *mut u32, mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> windows::core::Result<()> {
        let name = unsafe { name.to_string() }.unwrap_or_default();
        let Some(&(_, i)) = self.named.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)) else {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        };
        unsafe {
            *index = i;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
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
    content: Option<SpriteVisual>,
    /// egui's picture as a brush, for the ghost too.
    content_brush: Option<CompositionSurfaceBrush>,
    /// The shadow shaped like the glass; without it, DWM's square one stays.
    shadow: Option<crate::shadow::Shadow>,
    /// The glass again, in the shadow's window, for appearing and going away (#60).
    ghost: Option<Ghost>,
    motion: MotionState,
    hwnd: isize,
    /// Square corners and no border: the window is maximized.
    square: bool,
    /// The backdrop is smoked toward black (else toward white): the tint is dark.
    dark: bool,
    backdrop: Option<SpriteVisual>,
    scale: f32,
    colors: (Color32, Color32),
}

/// How the launcher appears and goes away (#60).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// From a little bigger, see-through and blurred, to the glass as it is.
    In,
    /// The other way, as the launcher goes away (it is hidden once this has played).
    Out,
    /// The glass as it is at once, without moving.
    Rest,
}

/// Where the glass's motion stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MotionState {
    /// The glass itself shows; the ghost is hidden.
    Rest,
    /// The ghost is coming in, until then.
    In(Instant),
    /// The ghost went (or is going) away; the glass shows nothing.
    Out,
}

/// While appearing it is this much bigger, faded out and this blurred (in points).
const GHOST_SCALE: f32 = 1.06;
const GHOST_BLUR: f32 = 8.0;
/// How long appearing and going away take, in seconds.
const IN_S: f32 = 0.2;
const OUT_S: f32 = 0.15;

/// `KITJE_MOTION_SLOW=10` plays appearing and going away ten times slower, to look at them.
fn slow() -> f32 {
    static SLOW: std::sync::LazyLock<f32> =
        std::sync::LazyLock::new(|| std::env::var("KITJE_MOTION_SLOW").ok().and_then(|v| v.parse().ok()).filter(|s: &f32| *s > 0.0).unwrap_or(1.0));
    *SLOW
}

pub fn in_seconds() -> f32 {
    IN_S * slow()
}

pub fn out_seconds() -> f32 {
    OUT_S * slow()
}

/// A copy of the glass's layers in the shadow's window, which is bigger than the glass: a
/// visual cannot draw outside its window, so the glass itself could not grow without being cut
/// off at the window's edges. While the ghost moves, the glass shows nothing; at rest the ghost
/// is hidden and the glass shows.
struct Ghost {
    /// The shadow's window's `outer`: the shadow and the copy, scaled and faded together.
    outer: ContainerVisual,
    /// The copy, inside the shadow's margins.
    copy: ContainerVisual,
    /// Blurs egui's picture.
    blur: CompositionEffectBrush,
    /// The copy's backdrop, smoked for the theme.
    backdrop: SpriteVisual,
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
                content_brush: None,
                shadow,
                ghost: None,
                motion: MotionState::Rest,
                hwnd,
                square: false,
                dark: true,
                backdrop: None,
                scale: 0.0,
                colors: (Color32::TRANSPARENT, Color32::TRANSPARENT),
            };
            glass.set_scale(gpu, scale)?;
            let root = glass.root.clone();
            glass.backdrop = Some(glass.add_sprite(&root, &glass.backdrop_brush(glass.dark)?)?);
            let tint: CompositionBrush = glass.tint.cast()?;
            glass.add_sprite(&root, &glass.masked(&tint, false)?)?;
            glass.set_content(swap_chain)?;
            let border: CompositionBrush = glass.border.cast()?;
            glass.add_sprite(&root, &glass.masked(&border, true)?)?;
            match glass.make_ghost() {
                Ok(ghost) => glass.ghost = ghost,
                Err(e) => crate::trace(&format!("glass: cannot animate appearing ({e})")),
            }
            Ok(glass)
        }
    }

    /// The blurred backdrop, more saturated, smoked for the theme (`backdrop_matrix`) and cut by
    /// the rounded mask, through effects.
    fn backdrop_brush(&self, dark: bool) -> windows::core::Result<CompositionBrush> {
        let c = &self.compositor;
        let backdrop: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(&HSTRING::from("backdrop"))?.cast()?;
        let vivid: IGraphicsEffectSource = D2dEffect::color_matrix(backdrop, &backdrop_matrix(dark))?.cast()?;
        let mask = CompositionEffectSourceParameter::Create(&HSTRING::from("mask"))?.cast()?;
        let effect = D2dEffect::keep_where(vivid, mask)?;
        let brush = c.CreateEffectFactory(&effect)?.CreateBrush()?;
        brush.SetSourceParameter(&HSTRING::from("backdrop"), &c.CreateHostBackdropBrush()?)?;
        brush.SetSourceParameter(&HSTRING::from("mask"), &self.fill_mask)?;
        brush.cast()
    }

    /// `brush` through the rounded mask (or the ring).
    fn masked(&self, brush: &CompositionBrush, ring: bool) -> windows::core::Result<CompositionBrush> {
        let masked = self.compositor.CreateMaskBrush()?;
        masked.SetSource(brush)?;
        masked.SetMask(if ring { &self.ring_mask } else { &self.fill_mask })?;
        masked.cast()
    }

    /// A sprite as big as `parent`, on top of it, showing `brush`.
    fn add_sprite(&self, parent: &ContainerVisual, brush: &CompositionBrush) -> windows::core::Result<SpriteVisual> {
        let sprite = self.compositor.CreateSpriteVisual()?;
        sprite.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        sprite.SetBrush(brush)?;
        parent.Children()?.InsertAtTop(&sprite)?;
        Ok(sprite)
    }

    /// The ghost in the shadow's window, hidden; None without our own shadow.
    fn make_ghost(&self) -> windows::core::Result<Option<Ghost>> {
        let Some(shadow) = self.shadow.as_ref() else { return Ok(None) };
        if !crate::win::use_host_backdrop(shadow.hwnd()) {
            return Err(windows::core::Error::new(windows::core::HRESULT(0x80004001u32 as i32), "no host backdrop in the shadow's window"));
        }
        let c = &self.compositor;
        let copy = c.CreateContainerVisual()?;
        copy.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        copy.SetIsVisible(false)?;
        let backdrop = self.add_sprite(&copy, &self.backdrop_brush(self.dark)?)?;
        let tint: CompositionBrush = self.tint.cast()?;
        self.add_sprite(&copy, &self.masked(&tint, false)?)?;
        // egui's picture, blurred, through the rounded mask.
        let content: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(&HSTRING::from("content"))?.cast()?;
        let blurred: IGraphicsEffectSource = D2dEffect::blur(content)?.cast()?;
        let mask = CompositionEffectSourceParameter::Create(&HSTRING::from("mask"))?.cast()?;
        let effect = D2dEffect::keep_where(blurred, mask)?;
        let animatable = windows_collections::IIterable::<HSTRING>::from(vec![HSTRING::from(BLUR_AMOUNT)]);
        let blur = c.CreateEffectFactoryWithProperties(&effect, &animatable)?.CreateBrush()?;
        blur.SetSourceParameter(&HSTRING::from("mask"), &self.fill_mask)?;
        if let Some(brush) = &self.content_brush {
            blur.SetSourceParameter(&HSTRING::from("content"), brush)?;
        }
        self.add_sprite(&copy, &blur.cast()?)?;
        let border: CompositionBrush = self.border.cast()?;
        self.add_sprite(&copy, &self.masked(&border, true)?)?;
        shadow.outer.Children()?.InsertAtTop(&copy)?;
        let ghost = Ghost { outer: shadow.outer.clone(), copy, blur, backdrop };
        ghost.fit(shadow.margins_px())?;
        Ok(Some(ghost))
    }

    /// Whether the glass can play `Motion::In` and `Motion::Out`.
    pub fn can_move(&self) -> bool {
        self.ghost.is_some()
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
        if let Some(ghost) = &self.ghost {
            ghost.blur.SetSourceParameter(&HSTRING::from("content"), &brush)?;
        }
        self.content_brush = Some(brush.clone());
        let masked = self.masked(&brush.cast()?, false)?;
        let sprite = match self.content.take() {
            Some(old) => {
                old.SetBrush(&masked)?;
                old
            }
            None => self.add_sprite(&self.root.clone(), &masked)?,
        };
        self.content = Some(sprite);
        Ok(())
    }

    /// Start `motion`. In: the ghost comes in over IN_S, from where it is if it was going away,
    /// else from the start; Out: it goes away over OUT_S, from where it is; Rest: the glass
    /// shows at once. Without a ghost, In and Out are Rest.
    pub fn play(&mut self, motion: Motion) -> windows::core::Result<()> {
        crate::trace(&format!("glass: play {motion:?} from {:?}", self.motion));
        let Some(ghost) = self.ghost.as_ref() else { return self.rest() };
        let c = &self.compositor;
        match motion {
            Motion::Rest => return self.rest(),
            Motion::In => {
                if self.motion == MotionState::Rest {
                    // Coming from hidden: start from the beginning.
                    ghost.snap(GHOST_BLUR * self.scale, 0.0, GHOST_SCALE)?;
                }
                self.show_ghost(true)?;
                self.centre_ghost()?;
                let easing = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.1, Y: 0.9 }, Vector2 { X: 0.2, Y: 1.0 })?.cast()?;
                ghost.animate(c, in_seconds(), &easing, 0.0, 1.0, 1.0)?;
                self.motion = MotionState::In(Instant::now() + Duration::from_secs_f32(in_seconds()));
            }
            Motion::Out => {
                self.show_ghost(true)?;
                self.centre_ghost()?;
                let easing = c.CreateCubicBezierEasingFunction(Vector2 { X: 0.7, Y: 0.0 }, Vector2 { X: 1.0, Y: 0.5 })?.cast()?;
                ghost.animate(c, out_seconds(), &easing, GHOST_BLUR * self.scale, 0.0, GHOST_SCALE)?;
                self.motion = MotionState::Out;
            }
        }
        Ok(())
    }

    /// Once the ghost has come in, show the glass itself again. Returns when to call again.
    pub fn settle(&mut self) -> windows::core::Result<Option<Instant>> {
        match self.motion {
            MotionState::In(until) if Instant::now() >= until => self.rest().map(|()| None),
            MotionState::In(until) => Ok(Some(until)),
            _ => Ok(None),
        }
    }

    /// The glass as it is, the ghost hidden (in one commit, so nothing flickers).
    fn rest(&mut self) -> windows::core::Result<()> {
        if let Some(ghost) = &self.ghost {
            ghost.snap(0.0, 1.0, 1.0)?;
        }
        self.show_ghost(false)?;
        self.motion = MotionState::Rest;
        Ok(())
    }

    /// The ghost instead of the glass, or the other way.
    fn show_ghost(&self, ghost: bool) -> windows::core::Result<()> {
        if let Some(g) = &self.ghost {
            g.copy.SetIsVisible(ghost)?;
        }
        self.root.SetOpacity(if ghost { 0.0 } else { 1.0 })
    }

    /// Scale the ghost around the glass's middle, as big as the window is now.
    fn centre_ghost(&self) -> windows::core::Result<()> {
        let (Some(ghost), Some(shadow)) = (&self.ghost, &self.shadow) else { return Ok(()) };
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(windows::Win32::Foundation::HWND(self.hwnd as *mut _), &mut r)? };
        let [left, top, ..] = shadow.margins_px();
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        ghost.outer.SetCenterPoint(Vector3 { X: left + w / 2.0, Y: top + h / 2.0, Z: 0.0 })
    }

    /// After the graphics device was recreated: the masks and egui's layer again.
    pub fn rebuild(&mut self, gpu: &Gpu, swap_chain: &IDXGISwapChain1) -> windows::core::Result<()> {
        let scale = self.scale;
        self.scale = 0.0;
        self.set_scale(gpu, scale)?;
        self.set_content(swap_chain)
    }

    /// Square corners and no border while the window is maximized (#59).
    pub fn set_maximized(&mut self, gpu: &Gpu, maximized: bool) -> windows::core::Result<()> {
        if maximized == self.square {
            return Ok(());
        }
        self.square = maximized;
        self.draw_masks(gpu)?;
        self.border.SetColor(color(if maximized { Color32::TRANSPARENT } else { self.colors.1 }))
    }

    /// Redraw the masks for the window's scale (pixels per point).
    pub fn set_scale(&mut self, gpu: &Gpu, scale: f32) -> windows::core::Result<()> {
        if (scale - self.scale).abs() < 0.01 {
            return Ok(());
        }
        self.scale = scale;
        self.draw_masks(gpu)?;
        if let Some(shadow) = self.shadow.as_mut() {
            shadow.set_scale(gpu, &self.compositor, scale)?;
            if let Some(ghost) = &self.ghost {
                ghost.fit(shadow.margins_px())?;
            }
        }
        Ok(())
    }

    /// The rounded (or, maximized, square) mask and ring at the current scale.
    fn draw_masks(&mut self, gpu: &Gpu) -> windows::core::Result<()> {
        let scale = self.scale;
        let radius = if self.square { 0.0 } else { RADIUS * scale };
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
        Ok(())
    }

    /// The tint over the backdrop and the border's colour (they follow the theme).
    pub fn set_colors(&mut self, (tint, border): (Color32, Color32)) -> windows::core::Result<()> {
        if (tint, border) == self.colors {
            return Ok(());
        }
        self.tint.SetColor(color(tint))?;
        self.border.SetColor(color(if self.square { Color32::TRANSPARENT } else { border }))?;
        self.colors = (tint, border);
        let [r, g, b, _] = tint.to_srgba_unmultiplied();
        let dark = (r as u32 + g as u32 + b as u32) < 3 * 128;
        if dark != self.dark {
            self.dark = dark;
            if let Some(sprite) = &self.backdrop {
                sprite.SetBrush(&self.backdrop_brush(dark)?)?;
            }
            if let Some(ghost) = &self.ghost {
                ghost.backdrop.SetBrush(&self.backdrop_brush(dark)?)?;
            }
        }
        Ok(())
    }
}

impl Ghost {
    /// Lay the copy over the glass: the shadow's window reaches `margins` (left, top, right,
    /// bottom, in pixels) beyond it.
    fn fit(&self, [left, top, right, bottom]: [f32; 4]) -> windows::core::Result<()> {
        self.copy.SetOffset(Vector3 { X: left, Y: top, Z: 0.0 })?;
        self.copy.SetSize(Vector2 { X: -(left + right), Y: -(top + bottom) })
    }

    /// Put the ghost at `blur` pixels, `opacity` and `scale` at once.
    fn snap(&self, blur: f32, opacity: f32, scale: f32) -> windows::core::Result<()> {
        let (opacity_name, scale_name, blur_name) = (HSTRING::from("Opacity"), HSTRING::from("Scale"), HSTRING::from(BLUR_AMOUNT));
        self.outer.StopAnimation(&opacity_name)?;
        self.outer.StopAnimation(&scale_name)?;
        self.blur.StopAnimation(&blur_name)?;
        self.outer.SetOpacity(opacity)?;
        self.outer.SetScale(Vector3 { X: scale, Y: scale, Z: 1.0 })?;
        self.blur.Properties()?.InsertScalar(&blur_name, blur)
    }

    /// Move the ghost from where it is to `blur` pixels, `opacity` and `scale` over `seconds`.
    fn animate(&self, c: &Compositor, seconds: f32, easing: &CompositionEasingFunction, blur: f32, opacity: f32, scale: f32) -> windows::core::Result<()> {
        let duration = windows::Foundation::TimeSpan { Duration: (seconds * 10_000_000.0) as i64 };
        let from = HSTRING::from("this.StartingValue");
        let scalar = |to: f32| -> windows::core::Result<windows::UI::Composition::ScalarKeyFrameAnimation> {
            let a = c.CreateScalarKeyFrameAnimation()?;
            a.InsertExpressionKeyFrame(0.0, &from)?;
            a.InsertKeyFrameWithEasingFunction(1.0, to, easing)?;
            a.SetDuration(duration)?;
            Ok(a)
        };
        let grow = c.CreateVector3KeyFrameAnimation()?;
        grow.InsertExpressionKeyFrame(0.0, &from)?;
        grow.InsertKeyFrameWithEasingFunction(1.0, Vector3 { X: scale, Y: scale, Z: 1.0 }, easing)?;
        grow.SetDuration(duration)?;
        self.outer.StartAnimation(&HSTRING::from("Scale"), &grow)?;
        self.outer.StartAnimation(&HSTRING::from("Opacity"), &scalar(opacity)?)?;
        self.blur.StartAnimation(&HSTRING::from(BLUR_AMOUNT), &scalar(blur)?)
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
    fn smoke_darkens_toward_black_or_lightens_toward_white() {
        let (dark, light) = (backdrop_matrix(true), backdrop_matrix(false));
        let near = |a: [f32; 3], b: f32| a.iter().all(|c| (c - b).abs() < 1e-5);
        assert!(near(apply(&dark, [1.0; 3]), SMOKE), "white behind the dark glass");
        assert!(near(apply(&dark, [0.0; 3]), 0.0), "black stays black");
        assert!(near(apply(&light, [0.0; 3]), 1.0 - SMOKE), "black behind the light glass");
        assert!(near(apply(&light, [1.0; 3]), 1.0), "white stays white");
        let [r, g, _] = apply(&dark, [0.6, 0.4, 0.4]);
        assert!(r - g > 0.2 * SMOKE, "colours keep their saturation, only darker: {r} {g}");
        assert_eq!(dark[15], 1.0, "alpha untouched");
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
