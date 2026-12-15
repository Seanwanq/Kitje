//! egui drawn with Direct3D 11 into a swap chain made for composition, shown in the window
//! through DirectComposition (GLOSSARY: none; roadmap #29). The swap chain belongs to kitje,
//! not to a window surface, so later the window can put it into a Windows.UI.Composition
//! tree with a rounded clip and the system backdrop (#30).
//!
//! The painter matches egui_glow, which drew the launcher before: vertex colour times texture
//! in gamma space, premultiplied alpha, the same dithering, plain (not sRGB) RGBA8 textures,
//! and an 8-bit (not sRGB) target.

use std::collections::HashMap;
use std::ffi::c_void;

use eframe::egui::{self, ClippedPrimitive, TextureId, TextureOptions, epaint::Primitive};
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1};
use windows::core::{Interface, PCSTR, s};

/// The Direct3D and DirectComposition devices, made before any window so kitje can fall back
/// to the old renderer when they are not available.
pub struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    dcomp: IDCompositionDevice,
}

impl Gpu {
    pub fn new() -> windows::core::Result<Gpu> {
        unsafe {
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device: ID3D11Device = device.ok_or_else(windows::core::Error::empty)?;
            let context = context.ok_or_else(windows::core::Error::empty)?;
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let gpu = Gpu { device, context, factory, dcomp };
            // A swap chain for composition needs no window: try one now, while kitje can still
            // fall back to the old renderer.
            gpu.factory.CreateSwapChainForComposition(&gpu.device, &swap_chain_desc([1, 1]), None)?;
            Ok(gpu)
        }
    }

    /// A still picture (premultiplied BGRA rows) as a swap chain that composition can show.
    pub fn image(&self, pixels: &[u8], [w, h]: [u32; 2]) -> windows::core::Result<IDXGISwapChain1> {
        unsafe {
            let swap_chain = self.factory.CreateSwapChainForComposition(&self.device, &swap_chain_desc([w, h]), None)?;
            let buffer: ID3D11Texture2D = swap_chain.GetBuffer(0)?;
            self.context.UpdateSubresource(&buffer, 0, None, pixels.as_ptr() as *const c_void, w * 4, 0);
            swap_chain.Present(0, DXGI_PRESENT(0)).ok()?;
            Ok(swap_chain)
        }
    }

    pub fn max_texture_side(&self) -> usize {
        // Feature level 10 allows 8192, 11 allows 16384.
        if unsafe { self.device.GetFeatureLevel() }.0 >= D3D_FEATURE_LEVEL_11_0.0 { 16384 } else { 8192 }
    }
}

/// Two BGRA buffers with premultiplied alpha, flipped in order: what composition expects.
fn swap_chain_desc(size: [u32; 2]) -> DXGI_SWAP_CHAIN_DESC1 {
    DXGI_SWAP_CHAIN_DESC1 {
        Width: size[0],
        Height: size[1],
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        Flags: 0,
        ..Default::default()
    }
}

/// The window's swap chain, and the DirectComposition visual that shows it unless the
/// launcher's glass (`glass`) shows it instead.
pub struct Surface {
    swap_chain: IDXGISwapChain1,
    target_view: Option<ID3D11RenderTargetView>,
    size: [u32; 2],
    // Kept alive: dropping them takes the picture off the window.
    _dcomp: Option<(IDCompositionTarget, IDCompositionVisual)>,
}

impl Surface {
    /// With `hwnd`, DirectComposition puts the swap chain in that window; without, the caller
    /// shows it (`swap_chain`).
    pub fn new(gpu: &Gpu, hwnd: Option<isize>, size: [u32; 2]) -> windows::core::Result<Surface> {
        let size = [size[0].max(1), size[1].max(1)];
        unsafe {
            let swap_chain = gpu.factory.CreateSwapChainForComposition(&gpu.device, &swap_chain_desc(size), None)?;
            let dcomp = match hwnd {
                Some(hwnd) => {
                    let target = gpu.dcomp.CreateTargetForHwnd(HWND(hwnd as *mut c_void), true)?;
                    let visual = gpu.dcomp.CreateVisual()?;
                    visual.SetContent(&swap_chain)?;
                    target.SetRoot(&visual)?;
                    gpu.dcomp.Commit()?;
                    Some((target, visual))
                }
                None => None,
            };
            let mut surface = Surface { swap_chain, target_view: None, size, _dcomp: dcomp };
            surface.create_target_view(gpu)?;
            Ok(surface)
        }
    }

    pub fn swap_chain(&self) -> &IDXGISwapChain1 {
        &self.swap_chain
    }

    fn create_target_view(&mut self, gpu: &Gpu) -> windows::core::Result<()> {
        unsafe {
            let buffer: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
            let mut view = None;
            gpu.device.CreateRenderTargetView(&buffer, None, Some(&mut view))?;
            self.target_view = view;
        }
        Ok(())
    }

    /// Match the window's size in pixels.
    pub fn resize(&mut self, gpu: &Gpu, size: [u32; 2]) -> windows::core::Result<()> {
        let size = [size[0].max(1), size[1].max(1)];
        if size == self.size {
            return Ok(());
        }
        self.target_view = None;
        unsafe {
            gpu.context.OMSetRenderTargets(None, None);
            gpu.context.Flush();
            self.swap_chain.ResizeBuffers(0, size[0], size[1], DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        self.size = size;
        self.create_target_view(gpu)
    }
}

const SHADER: &str = r#"
cbuffer Screen : register(b0) { float2 screen_size; float2 pad; };
struct VsIn { float2 pos : POSITION; float2 uv : TEXCOORD; float4 color : COLOR; };
struct VsOut { float4 pos : SV_Position; float2 uv : TEXCOORD; float4 color : COLOR; };
Texture2D tex : register(t0);
SamplerState samp : register(s0);

VsOut vs_main(VsIn i) {
    VsOut o;
    o.pos = float4(2.0 * i.pos.x / screen_size.x - 1.0, 1.0 - 2.0 * i.pos.y / screen_size.y, 0.0, 1.0);
    o.uv = i.uv;
    o.color = i.color; // sRGB bytes / 255, premultiplied: "in gamma", as in egui_glow
    return o;
}

// egui_glow's dithering (Jimenez 2014, interleaved gradient noise).
float interleaved_gradient_noise(float2 n) {
    float f = 0.06711056 * n.x + 0.00583715 * n.y;
    return frac(52.9829189 * frac(f));
}

float4 ps_main(VsOut i) : SV_Target {
    // Multiplied in gamma space, which is what makes text look right in egui.
    float4 c = i.color * tex.Sample(samp, i.uv);
    float noise = (interleaved_gradient_noise(i.pos.xy) - 0.5) * 0.95;
    c.rgb += noise / 255.0;
    return c;
}
"#;

fn compile(entry: PCSTR, target: PCSTR) -> windows::core::Result<ID3DBlob> {
    unsafe {
        let mut code = None;
        let mut errors = None;
        let result = D3DCompile(SHADER.as_ptr() as *const c_void, SHADER.len(), s!("egui"), None, None, entry, target, 0, 0, &mut code, Some(&mut errors));
        if let Err(e) = result {
            if let Some(errors) = errors {
                let text = std::slice::from_raw_parts(errors.GetBufferPointer() as *const u8, errors.GetBufferSize());
                crate::trace(&format!("shader: {}", String::from_utf8_lossy(text)));
            }
            return Err(e);
        }
        code.ok_or_else(windows::core::Error::empty)
    }
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()) }
}

struct Texture {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    options: TextureOptions,
}

/// Draws egui's meshes into a `Surface`.
pub struct Painter {
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    constants: ID3D11Buffer,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    samplers: HashMap<(bool, bool, u8), ID3D11SamplerState>,
    textures: HashMap<TextureId, Texture>,
    vertices: Option<(ID3D11Buffer, usize)>,
    indices: Option<(ID3D11Buffer, usize)>,
}

impl Painter {
    pub fn new(gpu: &Gpu) -> windows::core::Result<Painter> {
        let vs = compile(s!("vs_main"), s!("vs_4_0"))?;
        let ps = compile(s!("ps_main"), s!("ps_4_0"))?;
        unsafe {
            let d = &gpu.device;
            let mut vertex_shader = None;
            d.CreateVertexShader(blob_bytes(&vs), None, Some(&mut vertex_shader))?;
            let mut pixel_shader = None;
            d.CreatePixelShader(blob_bytes(&ps), None, Some(&mut pixel_shader))?;
            // egui's Vertex: pos (2 × f32), uv (2 × f32), color (4 × u8, premultiplied sRGB).
            let elements = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("POSITION"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 0,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("TEXCOORD"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 8,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("COLOR"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    InputSlot: 0,
                    AlignedByteOffset: 16,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
            ];
            let mut layout = None;
            d.CreateInputLayout(&elements, blob_bytes(&vs), Some(&mut layout))?;
            let mut constants = None;
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            d.CreateBuffer(&desc, None, Some(&mut constants))?;
            // egui outputs premultiplied alpha; the alpha channel blends as in egui_glow so
            // the window's own transparency comes out right.
            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_INV_DEST_ALPHA,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            d.CreateBlendState(&blend_desc, Some(&mut blend))?;
            let raster_desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                ScissorEnable: true.into(),
                DepthClipEnable: false.into(),
                ..Default::default()
            };
            let mut raster = None;
            d.CreateRasterizerState(&raster_desc, Some(&mut raster))?;
            let missing = windows::core::Error::empty;
            Ok(Painter {
                vertex_shader: vertex_shader.ok_or_else(missing)?,
                pixel_shader: pixel_shader.ok_or_else(missing)?,
                layout: layout.ok_or_else(missing)?,
                constants: constants.ok_or_else(missing)?,
                blend: blend.ok_or_else(missing)?,
                raster: raster.ok_or_else(missing)?,
                samplers: HashMap::new(),
                textures: HashMap::new(),
                vertices: None,
                indices: None,
            })
        }
    }

    fn sampler(&mut self, gpu: &Gpu, options: TextureOptions) -> Option<ID3D11SamplerState> {
        let linear = |f: egui::TextureFilter| f == egui::TextureFilter::Linear;
        let wrap = match options.wrap_mode {
            egui::TextureWrapMode::ClampToEdge => 0,
            egui::TextureWrapMode::Repeat => 1,
            egui::TextureWrapMode::MirroredRepeat => 2,
        };
        let key = (linear(options.magnification), linear(options.minification), wrap);
        if let Some(s) = self.samplers.get(&key) {
            return Some(s.clone());
        }
        let filter = match (key.1, key.0) {
            (false, false) => D3D11_FILTER_MIN_MAG_MIP_POINT,
            (false, true) => D3D11_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT,
            (true, false) => D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT,
            (true, true) => D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
        };
        let address = [D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_WRAP, D3D11_TEXTURE_ADDRESS_MIRROR][wrap as usize];
        let desc = D3D11_SAMPLER_DESC {
            Filter: filter,
            AddressU: address,
            AddressV: address,
            AddressW: address,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut sampler = None;
        unsafe { gpu.device.CreateSamplerState(&desc, Some(&mut sampler)) }.ok()?;
        let sampler = sampler?;
        self.samplers.insert(key, sampler.clone());
        Some(sampler)
    }

    fn set_texture(&mut self, gpu: &Gpu, id: TextureId, delta: &egui::epaint::ImageDelta) {
        let egui::ImageData::Color(image) = &delta.image;
        let [w, h] = image.resolution();
        let data: &[u8] = bytemuck::cast_slice(image.pixels());
        unsafe {
            if let (Some([x, y]), Some(tex)) = (delta.pos, self.textures.get_mut(&id)) {
                let region = D3D11_BOX { left: x as u32, top: y as u32, front: 0, right: (x + w) as u32, bottom: (y + h) as u32, back: 1 };
                gpu.context.UpdateSubresource(&tex.texture, 0, Some(&region), data.as_ptr() as *const c_void, (w * 4) as u32, 0);
                tex.options = delta.options;
                return;
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w as u32,
                Height: h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let initial = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as *const c_void, SysMemPitch: (w * 4) as u32, SysMemSlicePitch: 0 };
            let mut texture = None;
            if gpu.device.CreateTexture2D(&desc, Some(&initial), Some(&mut texture)).is_err() {
                return;
            }
            let Some(texture) = texture else { return };
            let mut view = None;
            if gpu.device.CreateShaderResourceView(&texture, None, Some(&mut view)).is_err() {
                return;
            }
            let Some(view) = view else { return };
            self.textures.insert(id, Texture { texture, view, options: delta.options });
        }
    }

    /// A dynamic buffer at least `bytes` long, grown when needed.
    fn buffer(gpu: &Gpu, slot: &mut Option<(ID3D11Buffer, usize)>, bytes: usize, bind: D3D11_BIND_FLAG) -> Option<ID3D11Buffer> {
        if slot.as_ref().is_none_or(|(_, size)| *size < bytes) {
            let size = bytes.next_power_of_two().max(4096);
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: size as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: bind.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            let mut buffer = None;
            unsafe { gpu.device.CreateBuffer(&desc, None, Some(&mut buffer)) }.ok()?;
            *slot = Some((buffer?, size));
        }
        slot.as_ref().map(|(b, _)| b.clone())
    }

    fn write(gpu: &Gpu, buffer: &ID3D11Buffer, bytes: &[u8]) -> bool {
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            if gpu.context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)).is_err() {
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.pData as *mut u8, bytes.len());
            gpu.context.Unmap(buffer, 0);
        }
        true
    }

    fn set_textures(&mut self, gpu: &Gpu, textures: &egui::TexturesDelta) {
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.set_texture(gpu, *id, delta);
            }
        }
    }

    fn free_textures(&mut self, textures: &egui::TexturesDelta) {
        for id in &textures.free {
            self.textures.remove(id);
        }
    }

    /// Upload texture changes, draw the frame and present it. Returns false when the device
    /// is gone (driver update, GPU reset).
    pub fn paint(
        &mut self,
        gpu: &Gpu,
        surface: &Surface,
        pixels_per_point: f32,
        primitives: &[ClippedPrimitive],
        textures: &egui::TexturesDelta,
        clear: [f32; 4],
    ) -> bool {
        self.set_textures(gpu, textures);
        if let Some(target) = &surface.target_view {
            self.render(gpu, target, surface.size, pixels_per_point, primitives, clear);
        }
        self.free_textures(textures);
        let hr = unsafe { surface.swap_chain.Present(1, DXGI_PRESENT(0)) };
        !(hr == windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED || hr == windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_RESET)
    }

    /// Clear `target` and draw the meshes into it.
    fn render(&mut self, gpu: &Gpu, target: &ID3D11RenderTargetView, [w, h]: [u32; 2], ppp: f32, primitives: &[ClippedPrimitive], clear: [f32; 4]) {
        let ctx = &gpu.context;
        // All meshes in one vertex and one index buffer.
        let mut vertices: Vec<u8> = Vec::new();
        let mut indices: Vec<u8> = Vec::new();
        let mut draws = Vec::new();
        let (mut vertex_at, mut index_at) = (0usize, 0usize);
        for p in primitives {
            if let Primitive::Mesh(mesh) = &p.primitive {
                if mesh.indices.is_empty() {
                    continue;
                }
                vertices.extend_from_slice(bytemuck::cast_slice(&mesh.vertices));
                indices.extend_from_slice(bytemuck::cast_slice(&mesh.indices));
                draws.push((p.clip_rect, mesh.texture_id, index_at, mesh.indices.len(), vertex_at));
                vertex_at += mesh.vertices.len();
                index_at += mesh.indices.len();
            }
        }
        unsafe {
            ctx.ClearRenderTargetView(target, &clear);
            ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            if !draws.is_empty() {
                let (Some(vb), Some(ib)) = (
                    Self::buffer(gpu, &mut self.vertices, vertices.len(), D3D11_BIND_VERTEX_BUFFER),
                    Self::buffer(gpu, &mut self.indices, indices.len(), D3D11_BIND_INDEX_BUFFER),
                ) else {
                    return;
                };
                let screen = [w as f32 / ppp, h as f32 / ppp, 0.0, 0.0];
                if !(Self::write(gpu, &vb, &vertices) && Self::write(gpu, &ib, &indices) && Self::write(gpu, &self.constants, bytemuck::cast_slice(&screen))) {
                    return;
                }
                let stride = std::mem::size_of::<egui::epaint::Vertex>() as u32;
                let offset = 0u32;
                ctx.IASetVertexBuffers(0, 1, Some(&Some(vb)), Some(&stride), Some(&offset));
                ctx.IASetIndexBuffer(&ib, DXGI_FORMAT_R32_UINT, 0);
                ctx.IASetInputLayout(&self.layout);
                ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                ctx.VSSetShader(&self.vertex_shader, None);
                ctx.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
                ctx.PSSetShader(&self.pixel_shader, None);
                ctx.OMSetBlendState(&self.blend, None, 0xffff_ffff);
                ctx.RSSetState(&self.raster);
                for (clip, texture_id, first_index, count, base_vertex) in draws {
                    // The clip rectangle in whole pixels, as egui_glow rounds it.
                    let x0 = (clip.min.x * ppp).round().clamp(0.0, w as f32) as i32;
                    let y0 = (clip.min.y * ppp).round().clamp(0.0, h as f32) as i32;
                    let x1 = (clip.max.x * ppp).round().clamp(x0 as f32, w as f32) as i32;
                    let y1 = (clip.max.y * ppp).round().clamp(y0 as f32, h as f32) as i32;
                    if x1 <= x0 || y1 <= y0 {
                        continue;
                    }
                    let Some((view, options)) = self.textures.get(&texture_id).map(|t| (t.view.clone(), t.options)) else { continue };
                    let Some(sampler) = self.sampler(gpu, options) else { continue };
                    ctx.RSSetScissorRects(Some(&[RECT { left: x0, top: y0, right: x1, bottom: y1 }]));
                    ctx.PSSetShaderResources(0, Some(&[Some(view)]));
                    ctx.PSSetSamplers(0, Some(&[Some(sampler)]));
                    ctx.DrawIndexed(count as u32, first_index as u32, base_vertex as i32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, FontId, LayerId, Pos2, RawInput, Rect, pos2, vec2};

    const W: u32 = 120;
    const H: u32 = 40;

    /// Draw one egui frame off screen and read the pixels back, as BGRA bytes.
    fn draw(paint: impl FnMut(&egui::Painter)) -> Option<Vec<u8>> {
        let Ok(gpu) = Gpu::new() else {
            eprintln!("no Direct3D 11 hardware device here; skipped");
            return None;
        };
        let mut painter = Painter::new(&gpu).expect("shaders compile");
        let ctx = egui::Context::default();
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32))), ..Default::default() };
        let mut paint = paint;
        let output = ctx.run_ui(input, |ui| paint(&ui.ctx().layer_painter(LayerId::background())));
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut textures = output.textures_delta;
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: W,
                Height: H,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let mut target = None;
            gpu.device.CreateTexture2D(&desc, None, Some(&mut target)).unwrap();
            let target = target.unwrap();
            let mut view = None;
            gpu.device.CreateRenderTargetView(&target, None, Some(&mut view)).unwrap();
            painter.set_textures(&gpu, &textures);
            painter.render(&gpu, &view.unwrap(), [W, H], output.pixels_per_point, &primitives, [0.0; 4]);
            painter.free_textures(&textures);
            textures.clear();

            let staging_desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..desc
            };
            let mut staging = None;
            gpu.device.CreateTexture2D(&staging_desc, None, Some(&mut staging)).unwrap();
            let staging = staging.unwrap();
            gpu.context.CopyResource(&staging, &target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).unwrap();
            let mut pixels = Vec::with_capacity((W * H * 4) as usize);
            for y in 0..H as usize {
                let row = std::slice::from_raw_parts((mapped.pData as *const u8).add(y * mapped.RowPitch as usize), (W * 4) as usize);
                pixels.extend_from_slice(row);
            }
            gpu.context.Unmap(&staging, 0);
            Some(pixels)
        }
    }

    fn at(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * W + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }

    #[test]
    fn draws_egui_shapes_with_premultiplied_alpha() {
        let Some(pixels) = draw(|p| {
            p.rect_filled(Rect::from_min_max(pos2(0.0, 0.0), pos2(50.0, 40.0)), 0.0, Color32::from_rgb(200, 100, 50));
            p.rect_filled(Rect::from_min_max(pos2(50.0, 0.0), pos2(100.0, 20.0)), 0.0, Color32::from_rgba_premultiplied(0, 0, 128, 128));
            p.text(pos2(52.0, 21.0), egui::Align2::LEFT_TOP, "kitje", FontId::proportional(16.0), Color32::WHITE);
            // Clipped to its top half.
            p.with_clip_rect(Rect::from_min_max(pos2(100.0, 0.0), pos2(120.0, 20.0)))
                .rect_filled(Rect::from_min_max(pos2(100.0, 0.0), pos2(120.0, 40.0)), 0.0, Color32::from_rgb(0, 255, 0));
        }) else {
            return;
        };
        // BGRA bytes.
        assert_eq!(at(&pixels, 10, 10), [50, 100, 200, 255], "opaque colour");
        assert_eq!(at(&pixels, 75, 10), [128, 0, 0, 128], "half-transparent blue stays premultiplied");
        assert_eq!(at(&pixels, 110, 10), [0, 255, 0, 255], "inside the clip");
        assert_eq!(at(&pixels, 110, 30), [0, 0, 0, 0], "outside the clip stays clear");
        let text = (50..100).flat_map(|x| (20..40).map(move |y| (x, y))).filter(|&(x, y)| at(&pixels, x, y)[3] > 200).count();
        assert!(text > 20, "the text is drawn from the font texture ({text} solid pixels)");
    }
}