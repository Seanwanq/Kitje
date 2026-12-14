# Windows 11 上能做到怎样的圆角和液态玻璃效果？（#9 调研）

调研日期：2026-12-14。测试机：Windows 11 Pro，build 26300，三屏，100% 缩放。kitje 当前代码基于提交 `7acb5ff`。

## 结论先行

- **只用 DWM 做不出更大的圆角。** DWM 只提供两档预设圆角：`DWMWCP_ROUND`（约 8 px）和 `DWMWCP_ROUNDSMALL`（约 4 px），没有任何半径参数。用窗口区域（`SetWindowRgn`）也不行，原因有三：
  - 区域边缘是锯齿的；
  - 官方文档明确说，带窗口区域或逐像素 alpha 分层的窗口"永远不会被圆角化"；
  - 本机实测：系统背景（acrylic 的回退色）根本不按区域裁剪。
- **想要"大圆角 + 真实实时模糊"，最实际的做法是 Windows.UI.Composition。** 具体组合是：
  - 用 `DWMWA_USE_HOSTBACKDROPBRUSH` 和 `Compositor::CreateHostBackdropBrush` 拿到系统已经模糊好的窗口背后内容；
  - 用 `CompositionGeometricClip` 加圆角矩形几何裁剪，半径任意，边缘抗锯齿；
  - 再叠上自绘的高光描边、色调和光照。

  本机用 Rust 的 `windows` 0.61 crate 实测可行，**不需要** WinAppSDK（见第 4 节和 `research/glass/img/`）。
- **代价：egui 的渲染必须搬进同一棵 visual tree。** composition 内容总是画在窗口自身内容（GL/DX present）**之上**。本机实测 eframe+glow 的文字会被 backdrop 盖住。这意味着要么放弃 eframe 自带的 glow 呈现，改成 D3D11 或 wgpu 的 composition swapchain，要么想别的办法分层。这是本路线的主要工作量。
- **真正的"液态玻璃折射"（背景在边缘被弯曲、放大）** 需要读到窗口背后的像素。系统 backdrop 不让应用读像素，composition 也不支持位移贴图效果。唯一可行的是 Windows.Graphics.Capture 屏幕捕获，加上 `WDA_EXCLUDEFROMCAPTURE`，再写自己的 shader。这条路的代价很高：常驻抓屏、功耗、至少 1 帧延迟，而且 kitje 会从用户的截图和录屏里消失、可能出现黄色捕获边框。**不建议进 1.0。**
- **1.0 推荐：** Windows.UI.Composition host backdrop，配合自定义圆角（建议 16–24 px）、边缘高光描边和可选的点光源高光，egui 改用 composition swapchain 呈现。当前的 DWM 路径保留作回退。"真折射"只做 kitje 自己内容的折射（例如列表滚到玻璃搜索栏下面时被弯曲），或者留到 1.x 再试验。具体见第 7 节。

---

## 1. 路线一：只用 DWM

### 1.1 能用的属性

| 属性 | 值 | 作用 | 最低版本 |
| --- | --- | --- | --- |
| `DWMWA_WINDOW_CORNER_PREFERENCE` (33) | `DEFAULT / DONOTROUND / ROUND / ROUNDSMALL` | 只能从预设里选，**没有半径参数** | 22000 |
| `DWMWA_BORDER_COLOR` (34) | COLORREF；`DWMWA_COLOR_NONE` = `0xFFFFFFFE` | 去掉或改色 1 px 系统描边，"rounded window with no border" | 22000 |
| `DWMWA_SYSTEMBACKDROP_TYPE` (38) | `MAINWINDOW`(Mica) / `TRANSIENTWINDOW`(Desktop Acrylic) / `TABBEDWINDOW`(Mica Alt) | 整窗系统材质 | 22621 |
| `DWMWA_USE_HOSTBACKDROPBRUSH` (17) | BOOL | 允许 Win32 窗口在 Windows.UI.Composition 里用 host backdrop brush（第 4 节要用） | 22000 |
| `DWMWA_REDIRECTIONBITMAP_ALPHA` | BOOL | 重定向位图按预乘 alpha 处理 | 26100 |
| `DWMWA_BORDER_MARGINS` | FRAME_MARGIN | 覆盖边框位置，"Window contents covered by or outside the border are clipped" | "upcoming update to 26100" |

来源：
- [DWMWINDOWATTRIBUTE](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute)
- [DWM_WINDOW_CORNER_PREFERENCE](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwm_window_corner_preference)
- [DWM_SYSTEMBACKDROP_TYPE](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwm_systembackdrop_type)

### 1.2 能做到什么

- **圆角半径固定。** 微软的 [Apply rounded corners](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-rounded-corners) 文档只给了"round"和"round with a small radius"两档，而且说这个 API 只是给系统的提示（"a hint to the system and does not guarantee rounding"）。8 px 和 4 px 是 Windows 11 设计规范里的数值，文档本身没写具体像素。
- **"永远不能圆角化"的情况。** 同一篇文档写明，下面两种窗口"cannot be rounded"：
  - Per-pixel alpha layering（逐像素 alpha 分层窗口）
  - Window regions（窗口区域）

  另外，最大化、贴靠、虚拟机、AVD 下也不圆角。
- **边缘平滑度。** DWM 自己画的圆角带抗锯齿，看起来就是系统窗口的样子。
- **实时模糊。** 有，就是系统 acrylic。它的观感由系统决定，模糊半径、噪点和亮度层都改不了。kitje 现在是在它上面再叠 egui 的半透明色调。
- **已知行为：窗口非激活时退化为纯色。** 本机实测：`WS_EX_NOACTIVATE` 窗口加 `DWMSBT_TRANSIENTWINDOW` 后，截图是一块纯灰色（`research/glass/img/dwm-acrylic-setwindowrgn.png`）。kitje 一失焦就隐藏，所以影响不大。

### 1.3 DWM 背景 + `SetWindowRgn` 能否得到自定义半径？

不能。我在 PoC 里加了 `RGN=1` 模式（`research/glass/hostbackdrop-poc`）来测：
- 设置：`DWMSBT_TRANSIENTWINDOW`、`DwmExtendFrameIntoClientArea(-1)`，再 `SetWindowRgn(CreateRoundRectRgn(..., 56, 56))`。
- 结果：`GetWindowRgn` 返回 COMPLEXREGION，说明区域确实设上了；但截图里的系统背景仍然是**直角整矩形**（`img/dwm-acrylic-setwindowrgn-corner-8x.png`）。也就是说，系统背景不按窗口区域裁剪。
- 局限：这次只测了非激活窗口的回退色。为了不抢用户焦点，没有测激活状态。
- 即使裁剪生效，GDI 区域也是整像素集合，没有抗锯齿；而且文档说带区域的窗口 DWM 不再给它圆角。

所以这条路最多能做到：保留 DWM 的 8 px 圆角，在 egui 里把内部元素的半径和描边调得更协调。

### 1.4 代价与 Rust 工作量

- **运行代价：** 几乎为零。模糊由 DWM 合成，kitje 进程不额外占 GPU。
- **和逐帧高度动画的关系：** 现在的做法（每帧 `ViewportCommand::InnerSize`）可以继续用，DWM 会跟着窗口大小画背景和圆角。
- **工作量：** 已经做完。小幅打磨大约 20–50 行，例如 `DWMWA_BORDER_COLOR` 跟随主题、egui 里加一圈 1 px 渐变"高光描边"。

---

## 2. 路线二：逐像素 alpha 窗口，自己画圆角

### 2.1 两种做法

1. **`WS_EX_LAYERED` + `UpdateLayeredWindow`。** 每帧把一张预乘 alpha 的 32 位位图交给系统。用 GL/D3D 渲染时，需要每帧把画面读回 CPU 再交出去。
2. **透明 swapchain。** 有三种实现：
   - winit 的 `with_transparent(true)`，也就是 kitje 现在的做法。winit 0.30 会对窗口调用 `DwmEnableBlurBehindWindow`，传一个空区域 `CreateRectRgn(0,0,-1,-1)`，让 DWM 尊重 GL 输出的 alpha。见 [winit 0.30.13 window.rs L1231-L1242](https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/window.rs#L1231-L1242)。
   - DXGI `CreateSwapChainForComposition` 加 DirectComposition，使用 `DXGI_ALPHA_MODE_PREMULTIPLIED`。见 [CreateSwapChainForComposition](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/nf-dxgi1_2-idxgifactory2-createswapchainforcomposition)。
   - wgpu 的 `Dx12SwapchainKind::DxgiFromVisual`（官方文档说支持透明）。见 [wgpu Dx12SwapchainKind](https://wgpu.rs/doc/wgpu/enum.Dx12SwapchainKind.html)。

### 2.2 能做到什么

- **圆角平滑度：** 最好。半径任意，抗锯齿由我们自己的 shader 或 egui 的 feathering 决定。
- **系统背景能否共存：** 基本不能。
  - DWM 的系统背景画在**整个窗口矩形**后面，不看我们输出的 alpha。所以透明的角会露出直角的 acrylic，这正是 kitje 现在必须开 DWM 圆角的原因。
  - 逐像素分层窗口按文档"cannot be rounded"。
  - `DwmEnableBlurBehindWindow` 从 Windows 8 起不再模糊，只保留 alpha 透明。见 [DwmEnableBlurBehindWindow Remarks](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmenableblurbehindwindow)，原文："Beginning with Windows 8, calling this function doesn't result in the blur effect"。
- **结论：** 单独走这条路，要么没有模糊（只有半透明色），要么模糊得自己做，自己做又需要第 3 节的抓屏。

### 2.3 代价

- `UpdateLayeredWindow` 每帧要做 GPU→CPU 读回再上传。kitje 窗口大约 0.5 MB/帧，可以接受，但比现在多一次拷贝和 1 帧延迟。
- 逐帧改高度时，`UpdateLayeredWindow` 能在同一次调用里原子地更新大小和内容，这一点比普通窗口好。
- Rust 工作量：自己画圆角很简单，egui 一个 `rect_filled` 就够。难的是模糊，单独这条路拿不到模糊。

---

## 3. 路线三：拿到窗口背后的像素，自己模糊和折射

### 3.1 Windows.Graphics.Capture（WGC）+ `WDA_EXCLUDEFROMCAPTURE`

- **做法：**
  1. `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`（Windows 10 2004 起）把自己从捕获里排除。文档原文："The window is displayed only on a monitor. Everywhere else, the window does not appear at all."（[SetWindowDisplayAffinity](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity)）
  2. 用 `IGraphicsCaptureItemInterop::CreateForMonitor` 抓整块显示器，从 `Direct3D11CaptureFramePool` 取帧。
  3. 裁出窗口背后的区域，跑自己的模糊、折射、高光 shader。
- **开源先例：** [ShaderGlass](https://github.com/mausimus/ShaderGlass/blob/12599475101dc4e64eef11469f33efd653586ba2/ShaderGlass/ShaderWindow.cpp#L1311-L1331) 就是这样做的：WGC + `WDA_EXCLUDEFROMCAPTURE` + `IsBorderRequired(false)`。
- **能做到什么：** 这是**唯一**能做出 Apple 式真折射的路线：边缘透镜、色散、厚玻璃的位移。圆角也完全自定。
- **代价和风险：**
  - **一直在抓屏。** 窗口可见期间，每帧都要抓整块显示器（每屏一份 GPU 纹理，1080p 约 8 MB），再跑一遍多 pass 的模糊。耗电和 GPU 占用比 DWM acrylic 明显高。
  - **背景比屏幕慢 1 帧以上。** 窗口后面在播视频时能看出来。
  - **捕获黄框。** 要关掉黄框，必须 `RequestAccessAsync(Borderless)` 弹窗征得用户同意，而且要在**包清单**里声明 `graphicsCaptureWithoutBorder` capability（见 [IsBorderRequired](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession.isborderrequired)）。kitje 现在没有打包，需要做 sparse package 才能拿到包身份。这一点未在本机验证。
  - **副作用：** `WDA_EXCLUDEFROMCAPTURE` 会让 kitje **从用户自己的截图、录屏、Teams 共享里消失**。
  - **隐私观感：** 一个启动器常驻抓屏，用户和杀软都可能不舒服。
  - **和逐帧高度动画的关系：** 可以配合。捕获的是整块显示器，窗口变高只是裁剪区域变化。
- **Rust 工作量：** 大，估计 1500 行以上。`windows` crate 有 `Graphics_Capture` 和 `Win32_System_WinRT_Graphics_Capture` 绑定，但还要自建 D3D11 渲染管线、多 pass 模糊、折射 shader，以及 egui 的 D3D11 渲染。

### 3.2 DXGI Desktop Duplication

- **做法：** `IDXGIOutputDuplication::AcquireNextFrame` 拿到整块输出的 B8G8R8A8 纹理，附带 dirty/move rect。见 [Desktop Duplication API](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api)。
- **缺点：**
  - 文档没写会排除 `WDA_EXCLUDEFROMCAPTURE` 窗口。按 affinity 文档"Everywhere else ... does not appear"推断应该会排除，但**未验证**。
  - 只在画面变化时才给帧。
  - 按显卡输出划分，遇到受保护内容或安全桌面会失效。
- **结论：** 比 WGC 更底层，没有黄框问题，但相对 WGC 没有优势。

### 3.3 `SetWindowCompositionAttribute`（`ACCENT_ENABLE_ACRYLICBLURBEHIND` = 4）

- **状况：** 未公开 API（user32 导出，`WCA_ACCENT_POLICY` = 19）。
- **开源用法：**
  - ExplorerBlurMica v1 在 22500 之前的系统上用它做模糊（[HookDef.cpp L271-L308](https://github.com/Maplespe/ExplorerBlurMica/blob/79c0ef4d017e32890e107ff98113507f831608b6/ExplorerBlurMica/HookDef.cpp#L271-L308)）。
  - MicaForEveryone 的"blur behind"选项也用它（[RuleService.cs L219-L284](https://github.com/MicaForEveryone/MicaForEveryone/blob/79e700c07d48d7c0645cdbfcda209ac4919bab0b/MicaForEveryone.App/Services/RuleService.cs#L219-L284)）。
- **限制：**
  - 模糊半径不可调，只有 GradientColor（AABBGGRR）色调。
  - 同样作用于整个窗口矩形，想要自定义圆角只能靠 `SetWindowRgn`，边缘锯齿。
  - 社区普遍报告 1903 以后拖动或改大小时有卡顿（**二手来源，未验证**）。
- **结论：** 在 22621+ 上，它相对 `DWMWA_SYSTEMBACKDROP_TYPE` 没有优势，反而有未公开 API 的风险。不推荐。

### 3.4 `DwmEnableBlurBehindWindow` + 区域

如 2.2 所述，Windows 8 起不再模糊，只剩"让 alpha 生效"的作用，winit 正是拿它做这件事。区域参数只控制哪部分透明，同样没有抗锯齿。不可用于模糊。

---

## 4. 路线四：Windows.UI.Composition / DirectComposition（**推荐**）

### 4.1 原理

- **只用系统自带的 WinRT API（不需要 WinAppSDK）。** 步骤：
  1. 在 UI 线程上 `CreateDispatcherQueueController`（`DQTYPE_THREAD_CURRENT`）。
  2. 创建 `Compositor`，转成 `ICompositorDesktopInterop`，再 `CreateDesktopWindowTarget(hwnd, isTopmost)`。见 [ICompositorDesktopInterop（windows-rs）](https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/System/WinRT/Composition/struct.ICompositorDesktopInterop.html) 和 [DesktopWindowTarget](https://learn.microsoft.com/en-us/uwp/api/windows.ui.composition.desktop.desktopwindowtarget)。
  3. 对窗口设置 `DWMWA_USE_HOSTBACKDROPBRUSH = TRUE`。文档原文："Enables a non-UWP window to use host backdrop brushes ... a Win32 app that calls Windows::UI::Composition APIs can build transparency effects using the host backdrop brush"（22000 起）。
  4. 用 `Compositor::CreateHostBackdropBrush()` 创建画刷，它"samples from the area behind the visual, before the window is drawn"。文档还说："The app cannot read the pixel data back"，以及"The transparency of the host backdrop brush is a property the user can control from Settings or by using power policies"。见 [CreateHostBackdropBrush](https://learn.microsoft.com/en-us/uwp/api/windows.ui.composition.compositor.createhostbackdropbrush)。
  5. 把这个画刷放进 `SpriteVisual`，`Clip` 设为 `CreateGeometricClipWithGeometry(CreateRoundedRectangleGeometry())`，半径任意。见 [CompositionGeometricClip](https://learn.microsoft.com/en-us/uwp/api/windows.ui.composition.compositiongeometricclip)。
- **模糊是系统做好的。** WinUI 2 的 AcrylicBrush 在 HostBackdrop 模式下**不再**额外加高斯模糊，源码注释写着"the shell baked the blur into the backdrop brush"（[microsoft-ui-xaml winui2 AcrylicBrush.cpp L608-L617](https://github.com/microsoft/microsoft-ui-xaml/blob/ac1341314cc895c23cee47e941ca6ad387ef9907/dev/Materials/Acrylic/AcrylicBrush.cpp#L608-L617)）。因此我们只需要叠色调、亮度、噪点。
- **自定义效果图。**
  - 效果通过 `IGraphicsEffect` 描述，在 Rust 里要自己用 `#[implement]` 实现 `IGraphicsEffect` + `IGraphicsEffectSource` + `IGraphicsEffectD2D1Interop`。`windows` 0.61 里三者都有：`windows::Graphics::Effects`，以及 `windows::Win32::System::WinRT::Graphics::Direct2D::IGraphicsEffectD2D1Interop`。
  - 可用效果有限：仿射变换、算术合成、Blend、ColorSource、Composite、对比度、曝光、灰度、Gamma、色相、反相、饱和度、色温等（[Composition effects](https://learn.microsoft.com/en-us/windows/apps/develop/composition/composition-effects)）。Win2D 的 GaussianBlurEffect 没有标 NoComposition，可以用；**DisplacementMapEffect 标了 "[NoComposition]"**（[Win2D 文档](https://microsoft.github.io/Win2D/WinUI2/html/T_Microsoft_Graphics_Canvas_Effects_DisplacementMapEffect.htm)），也就是**不能做像素级折射**。
  - **不能写自定义像素 shader。**
- **高光和"厚玻璃"能做到的部分：**
  - `ShapeVisual` + `CompositionSpriteShape` 画矢量渐变描边，PoC 里已经做出来了；
  - `CompositionMaskBrush` 和 `CompositionNineGridBrush` 可以做内阴影、斜面；
  - `PointLight`/`SpotLight`，以及 [SceneLightingEffect](https://learn.microsoft.com/en-us/uwp/api/windows.ui.composition.effects.scenelightingeffect) 配法线贴图，可以做出随鼠标移动的镜面高光。

### 4.2 PoC 1：纯 Win32 + composition（`research/glass/hostbackdrop-poc`）

- **设置：**
  - 窗口是 `WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOPMOST` 的 `WS_POPUP`，设置 `DONOTROUND` 和 `BORDER_COLOR = NONE`。
  - 视觉层：host backdrop sprite，r = 28 px 的圆角几何裁剪；一层白色 α70 色调；一条 1.5 px 线性渐变描边当"高光边"。
  - 窗口后面放一个彩色条纹窗口，这样截图能看出 backdrop 采样的到底是什么。
- **结果（build 26300）：**
  - 背后的条纹被实时模糊（`img/hostbackdrop-r28.png`）。说明 host backdrop 是**真实、实时、已模糊**的窗口背后内容，而且**非激活窗口也照样生效**，不像 DWM acrylic 那样退化为纯色。
  - 圆角边缘抗锯齿，放大 8 倍可以看到过渡像素（`img/hostbackdrop-r28-corner-8x.png`）。
  - 每帧 `SetWindowPos` 改高度并同步改 visual 尺寸，单帧调用耗时约 1.2–1.5 ms。动画中途截图的圆角和高度都对（`img/hostbackdrop-r28-mid-animation.png`）。这个 PoC 用的是自己的消息循环。
  - 三个 `DwmSetWindowAttribute` 都返回成功。

![host backdrop r=28](glass/img/hostbackdrop-r28.png)
![corner 8x](glass/img/hostbackdrop-r28-corner-8x.png)

### 4.3 PoC 2：在 kitje 现有的 eframe + glow 窗口上直接叠 composition（`research/glass/egui-composition-poc`）

- **做法：** 窗口选项和 kitje 一样（透明、无边框、glow），关掉 DWM 背景，改成 `DesktopWindowTarget(isTopmost = false)` 的 host backdrop。
- **结果：不可行。**
  1. **backdrop 盖在 egui 内容之上。** egui 的标题文字在 backdrop 区域里完全看不见。这和 DirectComposition 文档一致："the content is always composed on top of whatever is drawn directly to that window through ... GetDC ... or by calls to DirectX Present methods"。`isTopmost` 只决定 visual tree 在**子窗口**的上面还是下面（[CreateTargetForHwnd](https://learn.microsoft.com/en-us/windows/win32/api/dcomp/nf-dcomp-idcompositiondesktopdevice-createtargetforhwnd)）。
  2. **visual 尺寸跟不上动画。** 在 winit 的事件循环里，每帧改的 visual 尺寸直到高度动画结束后才显示出来，滞后约 0.5 s。每帧调用 `Compositor::RequestCommitAsync` 也一样。原因未查明。PoC 1 用自己的消息循环时没有这个问题。
- （这个 PoC 的截图包含用户屏幕内容，没有提交，只保留了代码。）

### 4.4 所以 egui 要进 visual tree：可选方案

| 方案 | 做法 | 评价 |
| --- | --- | --- |
| A. D3D11 composition swapchain | 自己建 D3D11 设备 → `CreateSwapChainForComposition`（预乘 alpha）→ `ICompositorInterop::CreateCompositionSurfaceForSwapChain` → 作为 SpriteVisual 放在 backdrop 之上。egui 用 [egui-directx11](https://github.com/Nekomaru-PKU/egui-directx11) 渲染 | 全部在一棵 WUC 树里，最干净。egui-directx11 目前跟到 egui 0.35，kitje 用的是 0.38，需要升级或 fork。需要换掉 eframe：自建 winit 循环 + egui-winit |
| B. wgpu DX12 + `SurfaceTargetUnsafe::CompositionVisual` | wgpu 把 swapchain 挂在 `IDCompositionVisual`（DirectComposition）上 | DComp 和 WUC 是两套 API。一个 HWND 最多两个 target（topmost 和非 topmost 各一个），可以让 WUC backdrop 用非 topmost、DComp 内容用 topmost，**未验证**。wgpu 体积和空闲内存比 glow 大 |
| C. 保留 glow，每帧读回 | egui_glow 画到 FBO → `glReadPixels` → `CompositionDrawingSurface`（D2D/D3D11 `BeginDraw`） | 改动最少，但多一次 GPU→CPU→GPU，延迟 +1 帧，比较 hacky |
| D. `WGL_NV_DX_interop2` | GL 直接渲染到 D3D11 composition 纹理 | 主流驱动都支持，但调试困难 |
| E. 子窗口分层 | egui 放进子 HWND，WUC 用 `isTopmost = false` 放在子窗口下面 | 需要透明的 GL 子窗口，eframe 不支持建子窗口，**未验证** |

推荐 A。

### 4.5 与逐帧高度动画

推荐改成**"HWND 一次定大，动画在 composition 里做"**：
- 显示时把 HWND 设成本次需要的最大高度，或者在动画开始时一次性放大；
- 圆角裁剪几何、backdrop 尺寸、egui swapchain 的可见区域都在 composition 里动画，可以用 `ScalarKeyFrameAnimation`，由 DWM 按刷新率驱动，不占我们的帧；
- 动画结束时再把 HWND 缩到实际高度；
- 多出来的透明区域用矩形 `SetWindowRgn` 或 `WM_NCHITTEST` 处理点击。矩形区域没有锯齿问题；按 DComp 文档，所有层都会被可见区域裁剪。

如果坚持每帧改 HWND 大小，就要像 PoC 1 那样自己掌控消息循环和提交时机，并接受 swapchain resize 和 composition 提交之间可能有 1 帧的错位。

### 4.6 代价与风险

- **GPU 和功耗：** 模糊由 DWM 完成，和现在的 acrylic 同级。我们只多画一层 egui，效果图也由 DWM 合成。
- **内存：** 多一个 Compositor、DispatcherQueue 和 D3D11 设备。kitje 空闲时约 2 MB 工作集（隐藏后会 trim），**需要实测**。
- **延迟：** 与现在相同。
- **系统要求：** `DWMWA_USE_HOSTBACKDROPBRUSH` 需要 22000+。用户在"设置"里关掉透明效果或进入省电模式时，host backdrop 由系统降级。我们需要检测并给出纯色回退，见第 6 节问题 5。
- **阴影：** 无边框、`DONOTROUND` 的窗口没有 DWM 阴影（PoC 截图里确实没有）。想要阴影，可以用 `DropShadow` 自绘，HWND 要预留阴影边距。
- **风险：**
  - 第 4.3 节的提交时机问题；
  - DPI 切换时，composition 用物理像素，要自己换算；
  - 多屏拖动；
  - egui 渲染后端要换，eframe 的便利（窗口、剪贴板、IME 集成）需要自己接 egui-winit，IME 尤其要小心。
- **Rust 工作量：** 中到大，估计 800–1500 行。
  - composition 部分：PoC 1 大约 300 行已经跑通；
  - 主要工作是把 eframe 换成 winit + egui-winit + D3D11 渲染，并在新后端上把 kitje 现有的 IME、焦点、托盘、热键逻辑重新验证一遍。

### 4.7 WinAppSDK 方案（PowerToys Command Palette 的做法）

- **做法：**
  - 窗口本身用全透明的 `TransparentTintBackdrop`，并设 `DWMWCP_DONOTROUND` 和 `BORDER_COLOR = NONE`（[MainWindow.xaml.cs L744-L774](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/modules/cmdpal/Microsoft.CmdPal.UI/MainWindow.xaml.cs#L744-L774)）；
  - 真正的材质是 `DesktopAcrylicController`，挂到带 `CornerRadius` 的 XAML `SystemBackdropElement` 上（[TintedBackdrops.cs L480-L528](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/modules/cmdpal/Microsoft.CmdPal.UI/Controls/TintedBackdrops.cs#L480-L528)，[CmdPalMainControl.xaml L26-L38](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/modules/cmdpal/Microsoft.CmdPal.UI/Controls/CmdPalMainControl.xaml#L26-L38)，默认半径 8）；
  - `SystemBackdropElement` 需要 WinAppSDK 2.0+（[System backdrops](https://learn.microsoft.com/en-us/windows/apps/develop/ui/system-backdrops)）。
- **对 kitje：** 这是"系统 acrylic + 任意圆角"的官方组合，证明了效果可行。但 Rust 用它要引入 Windows App Runtime（bootstrap 加 `Microsoft.UI.*` winmd 绑定），依赖很重。上面的 host backdrop 方案用的是同一份系统模糊，色调和亮度我们自己合成，WinUI 2 的 AcrylicBrush 就是这样做的。因此不推荐 WinAppSDK。

---

## 5. 现有项目怎么做（源码核实）

| 项目 | 背景/模糊 | 圆角 | 模糊与自定义半径能否共存 |
| --- | --- | --- | --- |
| Flow Launcher（WPF） | `DwmExtendFrameIntoClientArea(-1)` + `DWMWA_SYSTEMBACKDROP_TYPE`（[Win32Helper.cs L55-L79](https://github.com/Flow-Launcher/Flow.Launcher/blob/dafec438df03255be62b8ce5a8722f77e2de27b5/Flow.Launcher.Infrastructure/Win32Helper.cs#L55-L79)） | 开模糊时把主题的 WPF `CornerRadius` 强制设为 0，改用 `DWMWCP_ROUND`（[Theme.cs L698-L723](https://github.com/Flow-Launcher/Flow.Launcher/blob/dafec438df03255be62b8ce5a8722f77e2de27b5/Flow.Launcher.Core/Resource/Theme.cs#L698-L723)） | **不能**，只能二选一（Theme.cs L832 的注释说改 DWM 圆角会 "rendering issues"） |
| PowerToys Command Palette（WinUI 3） | WinAppSDK `DesktopAcrylicController`（可调 Tint/Luminosity），挂到 `SystemBackdropElement` | XAML `CornerRadius`（默认 8），DWM 不圆角 | **能**（见 4.7） |
| PowerToys Run（WPF） | 无模糊 | `DWMWCP_ROUND`（[MainWindow.xaml.cs L196-L209](https://github.com/microsoft/PowerToys/blob/5a4817ccb42529b0b2f8e1b9a5f82af8f6a34cf6/src/modules/launcher/PowerLauncher/MainWindow.xaml.cs#L196-L209)） | 不涉及 |
| Raycast for Windows | 官方博客：C# .NET 8 + WPF 外壳 + WebView2 的 React UI，提到 "acrylic blur-behind effects"（[技术博客](https://www.raycast.com/blog/a-technical-deep-dive-into-the-new-raycast)） | 未公开 | 用了哪个 API、什么半径：**未知**（闭源） |
| ExplorerBlurMica | 注入 Explorer。v1 在 22500+ 用 `DWMSBT_TRANSIENTWINDOW` 或 `SetWindowCompositionAttribute`（3/4），Mica 用未公开属性 1029（[Helper.cpp L92-L123](https://github.com/Maplespe/ExplorerBlurMica/blob/79c0ef4d017e32890e107ff98113507f831608b6/ExplorerBlurMica/Helper.cpp#L92-L123)）。v2 仓库只有头文件，**未核实** | 无半径控制 | 不涉及 |
| MicaForEveryone | `DWMWA_SYSTEMBACKDROP_TYPE`（回退到 1029），可选 `DwmEnableBlurBehindWindow` + accent blur | 只提供 `DWMWA_WINDOW_CORNER_PREFERENCE` 的四个选项 | 无自定义半径 |
| ShaderGlass（C++/D3D11） | WGC 抓屏 + `WDA_EXCLUDEFROMCAPTURE` + 自己的 shader | 自定 | 能，代价见 3.1 |
| Disyamee/GlassUI（ImGui + D3D11） | 边缘位移"折射"shader，但只作用于**自己 backbuffer 的副本**（[glass_effect.h L56-L75](https://github.com/Disyamee/GlassUI/blob/38dbfbc066517d090bd8219ba8b9ee399c957a0c/GlassUI/glass_effect.h#L56-L75)） | 自定 | 只折射自己的内容，不折射桌面 |
| Web 液态玻璃 demo | [liquid-glass-react](https://github.com/rdev/liquid-glass-react/blob/ac48eab18d1f7f444ae30002d240cae29c863a21/src/index.tsx#L55-L97)：SVG `feDisplacementMap`（分通道色散）+ `backdrop-filter: blur() saturate()`。[shuding/liquid-glass](https://github.com/shuding/liquid-glass/blob/a2d2e847f793430e3409a52927af815a23f4d372/liquid-glass.js#L70-L110)：`backdrop-filter: url(#svg)` 位移，仅 Chromium。liquidGL：WebGL 折射页面自己重渲染的 DOM | — | 浏览器里能做，是因为浏览器拥有"背后"的像素。桌面窗口没有这个条件 |

**规律：** 没找到任何生产级的开源 Windows 桌面程序对**桌面**做实时折射。能折射的，要么是抓屏（ShaderGlass），要么只折射自己的内容（GlassUI、liquidGL）。"系统模糊 + 任意圆角"的生产级实现只有 Command Palette 一家，用的是 composition 层的 backdrop。

---

## 6. 路线对比

| 路线 | 能长什么样 | 圆角平滑度 | 实时背景模糊 | GPU / 内存 / 延迟 / 功耗 | 与逐帧改高度 | 主要风险 | Rust 工作量 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1. 只用 DWM（现状） | 系统 acrylic + egui 色调，可加 egui 高光描边 | 抗锯齿，但只有 8 或 4 px | 有（系统 acrylic，不可调；非激活时变纯色） | 最低 | 天然支持 | 半径改不了；`SetWindowRgn` 无效且锯齿 | 已完成，打磨 20–50 行 |
| 2. 逐像素 alpha 自绘 | 任意形状，但只有半透明色，**没有**模糊 | 最好，自己抗锯齿 | 无（系统背景画在整个矩形后面；`DwmEnableBlurBehind` 自 Win8 起不模糊） | `UpdateLayeredWindow` 每帧读回，+1 帧 | layered 能原子更新尺寸和内容 | 没有模糊就不是"玻璃" | 小，但达不到目标 |
| 3. 抓屏 + 自己的 shader | **完整液态玻璃**：模糊、折射、色散、高光 | 最好 | 有（自己算，滞后 ≥1 帧） | 高：每帧抓整屏加多 pass，耗电明显 | 可以 | 黄框或需包身份；kitje 从截图和录屏中消失；隐私观感 | 大（1500+ 行，自建 D3D11 管线） |
| 3'. `SetWindowCompositionAttribute` | 和 1 差不多 | 只能用区域，锯齿 | 有（不可调） | 低 | 可以 | 未公开 API；据报拖动卡顿 | 小，但无收益 |
| 4. Windows.UI.Composition host backdrop（**推荐**） | 系统级实时模糊 + **任意半径** + 矢量高光描边 + 光照和遮罩做出的厚度感，**没有**像素级折射 | 抗锯齿，半径任意（PoC 测了 28 px） | 有（与系统 acrylic 同源，非激活也有效） | 低：DWM 合成，多一个 D3D11 设备 | 建议 HWND 一次定大、在 composition 里做动画 | egui 要进 visual tree（换掉 eframe 的 glow 呈现）；winit 循环下的提交时机；IME 回归 | 中到大（800–1500 行） |
| 4'. WinAppSDK `SystemBackdropElement` / `DesktopAcrylicController` | 同 4，官方 acrylic 配方 | 同 4 | 有 | 低，但要带 Windows App Runtime | 同 4 | 依赖重，Rust 绑定麻烦 | 大 |

---

## 7. kitje 1.0 推荐

1. **主路线：4（Windows.UI.Composition host backdrop）。**
   - 圆角建议 16–24 px（逻辑像素，乘 DPI），用 `CompositionGeometricClip` + `CompositionRoundedRectangleGeometry` 实现。
   - 叠加层：亮/暗两套色调和亮度；1–1.5 px 的渐变"高光边"（上亮下暗）；可选随指针移动的 `PointLight` 镜面高光；用 `DropShadow` 或预留边距的方式做柔和阴影。
   - egui 改用 D3D11 composition swapchain 呈现（4.4 的方案 A），作为 visual tree 最上层的 SpriteVisual。
   - 高度动画改为在 composition 里做（4.5）。
2. **回退：保留现在的 DWM 路径。** 以下情况走回退：22000 以下系统、关闭透明效果、省电模式、远程桌面、composition 初始化失败。
3. **"折射"在 1.0 里只做 kitje 自己的内容。** 例如列表滚到搜索栏下面时，在我们的 D3D11 shader 里做位移和色散。这样不用抓屏。**桌面背景的真折射（路线 3）不进 1.0**，可以作为 1.x 的实验开关，前提是用户能接受第 3.1 节列出的代价。
4. **落地顺序：**
   1. 先做原型票"kitje 的液态玻璃长什么样？"：在 PoC 1 基础上加 egui-directx11 渲染、IME 输入框、高度动画，测量空闲内存、GPU 占用和延迟；
   2. 和用户定下第 8 节的视觉参数；
   3. 再替换 eframe 的运行器。

   如果原型发现 egui 的 composition 呈现成本过高，1.0 就退回路线 1：DWM 的 8 px 圆角，加 egui 里的高光描边打磨。大圆角推迟到 1.x。

## 8. 留给原型票"kitje 的液态玻璃长什么样？"和用户确认的问题

1. **圆角半径。** 12、16、20、24 还是 28 px（100% 缩放）？只做窗口外圆角，还是内部的选中行、按键帽也同步放大？
2. **玻璃的"厚度"和通透度。** host backdrop 的模糊强度**不可调**。可以调的是色调（颜色和不透明度）、亮度层、饱和度、噪点。浅色和深色各要什么值？要更"透"（像 Apple Clear）还是更"磨砂"（像现在的 acrylic）？
3. **边缘高光。** 静态渐变描边就够了，还是要随鼠标或时间移动的镜面高光？要不要"内侧斜面"（内阴影加高光两条边）？
4. **是否必须有真折射。** 背景在边缘被弯曲放大，必须靠抓屏，代价是：耗电；kitje 不出现在截图和录屏里；可能有黄色捕获边框或授权弹窗；需要打包身份。还是只让 kitje 自己的内容（列表、图标）在玻璃边缘产生折射就够了？
5. **回退样式。** 关闭透明效果、省电模式、远程桌面时显示什么：纯色、Mica 式的不透明色，还是保留 DWM acrylic？
6. **阴影。** 要不要阴影？多大、多深？现在的 DWM 阴影在新路线下会消失。
7. **高度动画。** 保持现在"跟随列表伸缩"的手感即可，还是要更"果冻"的弹性动画？composition 动画可以做到刷新率级别的顺滑。
8. **资源预算。** 空闲工作集现在约 2 MB（隐藏后），可以接受增加多少？显示时的 GPU 占用和耗电有没有上限？
9. **系统范围。** 1.0 是否只支持 Windows 11 22000+（host backdrop 需要）或 22621+（DWM backdrop 回退需要）？Windows 10 是否完全放弃？
10. **设置窗口。** 设置窗口要不要同一套玻璃外观，还是保持现在的样子？

## 附：PoC 怎么跑

两个 PoC 都是独立 crate（各自带 `[workspace]`），不影响 kitje 的构建：

```powershell
cargo run --manifest-path research/glass/hostbackdrop-poc/Cargo.toml -- $env:TEMP\glass          # 组合层 host backdrop
$env:RGN = "1"; cargo run --manifest-path research/glass/hostbackdrop-poc/Cargo.toml -- $env:TEMP\rgn  # DWM acrylic + SetWindowRgn 对照
cargo run --manifest-path research/glass/egui-composition-poc/Cargo.toml -- $env:TEMP\egui       # eframe/glow + composition 分层测试
```

每个 PoC 会在屏幕右下角显示一个不抢焦点的置顶窗口，持续约 2 秒，然后把窗口区域截图存成 BMP，并自行关闭。
