# 为什么应用和文件图标模糊？（issue #8）

调研日期：2026-12-14。对象：`src/icons.rs`、`src/app.rs` 在提交 `7acb5ff` 时的代码，eframe/egui 0.38.0、egui_glow 0.38.0、winit 0.30.13、windows 0.61。

## 结论

1. **主因：kitje 拿到的是 48px 位图，再由 GPU 用双线性、无 mipmap 的方式缩到 30px（比例 0.625）。** 双线性每个输出像素只读 2×2 个源像素，缩小时没有预滤波，细线和小字会糊成一团。更关键的是，这样做丢掉了图标作者为小尺寸（32px）专门调过像素的那一帧。如果直接向 shell 请求 30×30，shell 会从 32px 帧出图，`cmd.exe` 的 `C:\_`、`.txt` 的横线、`.pdf` 的字都清楚得多（见图 1 第 1 列和第 6 列）。
2. **应用（AppsFolder）图标的 alpha 用错了。** `IShellItemImageFactory::GetImage(…, SIIGBF_ICONONLY)` 返回的是**直通（未预乘）alpha**，kitje 却按预乘数据交给 `ColorImage::from_rgba_premultiplied`。结果半透明的抗锯齿边缘被画得过亮：深色主题下边缘发亮、发毛，有锯齿感（见图 2）。这一条不是"糊"，但会让边缘看起来脏、不干净。
3. **非 100% 缩放时还会多糊一层。** 30pt 在 125% 下是 37.5 物理像素，不是整数；行的 y 坐标落在 .25、.75 或 .5 像素上，等于又做了一次亚像素插值（见图 3）。本机所有显示器都是 100%，这一条只能靠模拟验证。

排除的候选：

- `SIIGBF_BIGGERSIZEOK` 返回了别的尺寸：本机 30 个样本全部原样返回所请求的尺寸。
- shell 的 48px 其实是放大的 32px：大多数图标的 48px 与"256 缩到 48"更接近，与"32 放大到 48"差得远，48px 原图（图 1 第 8 列）也有真实的 48px 细节。
- 100% 下的亚像素偏移：按布局算出来的图标矩形都落在整数像素上，只有新行淡入动画（`dy`）那 0.2 秒里会有偏移。

**推荐修复：** 按物理像素向 shell 请求精确尺寸，即 `n = round(30 × pixels_per_point)`。应用和文件都改用 `IShellItemImageFactory::GetImage(n×n, SIIGBF_ICONONLY)`，去掉 `BIGGERSIZEOK`；文件用 `SHSimpleIDListFromPath` 构造 item，速度快。同时把 alpha 改成 `from_rgba_unmultiplied`，把绘制矩形对齐到物理像素，并把缓存键加上 `n`。**不推荐用 mipmap**：它只会更软。

## 环境与方法

- 显示缩放：用 `GetDpiForSystem` 和 `GetDpiForMonitor`（per-monitor-v2 上下文）读取，3 个显示器都是 96 DPI（100%）；注册表 `HKCU\Control Panel\Desktop\WindowMetrics\AppliedDPI = 96`。所以在本机上，30pt = **30 物理像素**。kitje 是 per-monitor-v2 DPI aware 的：winit 0.30.13 在 `platform_impl/windows/dpi.rs` 的 `become_dpi_aware()` 里调用了 `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`。
- 一次性探针程序在 `research/icons/probe/`，原始输出在 `research/icons/probe_output.txt`。它用和 kitje 相同的 API 加载 30 个图标：AppsFolder 里的 15 个应用，`notepad/cmd/regedit/mmc.exe`，一个文件夹，以及 10 种文件类型。然后在 CPU 上**精确模拟** GL 采样，得到各种方案在屏幕上的样子：
  - `GL_LINEAR`（双线性）在像素中心采样，`CLAMP_TO_EDGE`；
  - `GL_LINEAR_MIPMAP_LINEAR`（三线性），mip 链用 2×2 box 生成，等同于 `glGenerateMipmap` 的常见实现。
- 底色用 kitje 深色主题的 `tint` (30,30,33)；浅色主题 (248,248,250) 的对比图也一并生成了。
- 局限：egui_glow 使用 `SRGB8_ALPHA8` 纹理（`egui_glow-0.38.0/src/painter.rs` 第 598 行），真实 GPU 在线性光空间里插值，而模拟是在 sRGB 编码值上插值。两者差别很小，不影响结论。125%/150% 的结果只是模拟，本机没有这样的显示器。
- 文中的"清晰度"判断以对比图的目视为主。梯度均值这类指标在缩小时会把混叠当成"锐利"，可信度不高（数据见 `probe_output.txt`），唯一稳定的信号是 **mipmap 那一列在所有 30 个样本上都比双线性更低（更软）**。

## 现状代码

- 文件图标：`SHGetFileInfoW(SHGFI_SYSICONINDEX)` 取到索引，再从 `SHGetImageList(SHIL_EXTRALARGE)` 里 `GetIcon`，经 `GetIconInfo` 和 `GetDIBits` 得到 48×48 位图，最后 `ColorImage::from_rgba_unmultiplied`（`src/icons.rs:55,116-137,191-201`）。
- 应用图标：`SHCreateItemFromParsingName("shell:AppsFolder\…")`，调用 `GetImage(48×48, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)`，再 `ColorImage::from_rgba_premultiplied`（`src/icons.rs:140-151`）。
- 纹理：`TextureOptions::LINEAR`（`src/icons.rs:72`）。在 epaint 0.38 里它的 `mipmap_mode: None`（`epaint-0.38.0/src/textures.rs:183-188`），egui_glow 据此设置 `GL_LINEAR`、不生成 mipmap（`painter.rs:28-38, 572-576, 637-640`）。
- 绘制：`Rect::from_center_size(pos2(rect.left()+27, rect.center().y+dy), vec2(30,30))`（`src/app.rs:766`）。`Painter::image` 不做任何像素对齐（`egui-0.38.0/src/painter.rs:447-455`）。
- 布局坐标：图标左上角 x = 8+27−15 = 20pt；y = 75 + 28·(分组标题数) + 46·(行数) pt。100% 时这些都是整数。125% 时是 93.75 + 35k + 57.5m，小数部分为 .75 或 .25；150% 时为 .5。

## 证据

### 图 1：100%（30px），8 种方案，4 倍最近邻放大

![100% 对比](icons/detail100_dark_4x.png)

从左到右各列：

1. **现状**：kitje 实际上传的数据，应用图标按预乘解释，48→30 双线性，无 mipmap；
2. 修正 alpha 后，48→30 双线性；
3. 修正 alpha 后，48→30 三线性 mipmap；
4. 48→30，CPU Lanczos3；
5. 256→30，CPU Lanczos3（应用用 `GetImage(256)`，文件用 `SHIL_JUMBO`）；
6. **shell 直接出 30×30**（`GetImage(30×30, SIIGBF_ICONONLY)`）；
7. shell 32px 原尺寸 1:1（如果把图标框改成 32pt）；
8. 参考：48px 原图 1:1。

行依次为 Calculator、Edge、VS Code、Chrome、cmd.exe、*.txt、*.pdf、*.zip。

观察：

- 第 1–4 列里，`cmd.exe` 的 `C:\_` 无法辨认，`.txt` 的横线糊成灰块，`.pdf` 的字母发虚。第 6、7 列明显清楚，因为 shell 选的是为小尺寸设计的帧。
- 第 3 列（mipmap）比第 2 列更软。三线性在 lod≈0.68 时，有 68% 的权重取自 24px 那一级。
- 第 5 列（从 256 缩）反而更差：256 帧和小帧是**不同的美术稿**。`cmd.exe` 的 256 帧没有提示符，`.json/.md` 的 256 帧带 VS Code 角标；大帧上的细线缩小后直接消失。
- Edge、Chrome 这类现代 Fluent 图标本身没有细线，各方案差别较小。差别主要出现在带细节的传统图标和文件类型图标上，而后者正是搜索结果里最常见的。

全部 30 个样本的 1:1 原尺寸对比：[深色](icons/grid100_dark_1x.png)、[浅色](icons/grid100_light_1x.png)。列序同上。

### 图 2：应用图标的 alpha 用错（48px 原图 1:1，4 倍放大；左为现状，右为按直通 alpha 解释）

![alpha 对比（深色）](icons/alpha_dark_4x.png)

浅色主题版本：[alpha_light_4x.png](icons/alpha_light_4x.png)。

数据（`probe_output.txt` 中的 "alpha" 表）：

- 对同一个文件，`GetImage(48, SIIGBF_ICONONLY)` 与 `SHIL_EXTRALARGE` 的 `hbmColor`（图标位图，本来就是直通 alpha）**逐字节相同**，15 个文件全部 `maxdiff 0`。
- 预乘数据中不可能出现 R/G/B > A，但应用图标的半透明像素大量出现这种情况。例如 Paint 156 个半透明像素中有 139 个，VS Code 192 个中有 130 个，Chrome 464 个中有 115 个。注意：探针最终版本把 factory 的输出一律按直通 alpha 解码，所以该表里应用行的"来源"列显示为 imagelist，它们的 `maxdiff` 是 factory 和自身的比较，没有意义；有意义的逐字节比较只看 15 个文件行。

结论：在本机的 Windows 11（10.0.26300）上，`SIIGBF_ICONONLY` 的输出是直通 alpha。Microsoft 文档没有说明 `GetImage` 的 alpha 格式（见来源），代码里"The shell hands out premultiplied alpha here"这句注释没有依据。

### 图 3：125%（30pt = 37.5px，y 偏移 0.75px），4 倍放大

![125% 对比](icons/detail125_dark_4x.png)

从左到右各列：

1. 现状（37.5px，偏移 0.75，双线性）；
2. 修正 alpha；
3. mipmap；
4. 48→38 CPU Lanczos3，整数对齐；
5. **shell 直接出 38×38，整数对齐**；
6. shell 40×40（32pt 方案）。

第 1–3 列在竖直方向明显更糊，`.txt` 的横线完全看不出来；第 4–6 列清晰。1:1 原尺寸版本：[grid125_dark_1x.png](icons/grid125_dark_1x.png)。

另外，按 `SHGetImageList` 的文档，进程 DPI aware 时 `SHIL_EXTRALARGE` 会随 DPI 缩放，所以 125% 下现状拿到的源图很可能已经不是 48px。但它仍然要被非整数比例地缩到 37.5px，问题本质不变。这一点没有在真实的 125% 环境里验证。

### 排除项的数据

- **尺寸**："sizes" 表里，`GetImage` 加或不加 `SIIGBF_BIGGERSIZEOK` 都返回了请求的 30/38/48/256；`SHIL_LARGE/EXTRALARGE/JUMBO` 分别是 32/48/256。
- **256 帧是否只是小图标贴在左上角**：所有样本的 `SHIL_JUMBO` 不透明区域都铺满了 256 画布（"256 bbox" 列），本样本里没有出现这个已知的坑。但只带 32/48 帧的老 exe 仍可能触发，这也是不选"从 256 缩"方案的另一个理由。
- **48 是不是放大的 32**："UPSCALE-CHECK" 行是 48px 与"32 放大到 48"、与"256 缩到 48"的平均绝对差。多数应用的 48 明显更接近后者，例如 Calculator 是 15.4 对 3.1，Outlook 是 14.7 对 3.6。少数文件类型两者都不接近，是因为 256 帧本身是另一张稿，并非 48 由 32 放大而来。

## 方案对比

表中的时间取自本机探针，dev profile、opt-level 2，取第 3 轮的中位数；"应用"一栏的时间包含 `SHCreateItemFromParsingName`。内存按 RGBA8 纹理计算。缓存上限约 600 项（`src/icons.rs:88`）。

| 方案 | 清晰度 | 每图标纹理 | 600 项上限 | 每图标加载时间 | 备注 |
|---|---|---|---|---|---|
| 现状：48 双线性，无 mip | 差 | 9.0 KiB | 5.3 MiB | 文件约 0.18 ms，应用约 2.0–2.8 ms | — |
| 加 mipmap：`TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear))` | **更差（更软）** | 12.0 KiB（+1/3） | 7.0 MiB | +`glGenerateMipmap`，微秒级（CPU 上等价约 20 µs） | 只减少混叠，不增加细节；适合大比例缩小，不适合 0.625 |
| CPU 高质量缩放 48→n（Lanczos3） | 略好于现状 | n²·4（30px 3.5 KiB，38px 5.6 KiB） | 2.1–3.3 MiB | +约 0.09 ms | 仍然丢掉手调的小尺寸帧；需要引入 `image` 或自写滤波器 |
| 256（`SHIL_JUMBO`/`GetImage(256)`）+ CPU 缩放 | 一般，细线会丢 | n²·4，另有 256 KiB 临时内存 | 同上 | 文件约 0.8–1.2 ms + 1.6 ms，应用约 3.4–4.3 ms + 1.6 ms | 大帧是另一张稿；老图标可能只是 48 贴在 256 画布里 |
| **向 shell 请求精确尺寸 n×n**（`GetImage(n, SIIGBF_ICONONLY)`） | **最好** | n²·4（30px 3.5 KiB，38px 5.6 KiB，45px 7.9 KiB，60px 14.1 KiB） | 2.1 / 3.3 / 4.6 / 8.2 MiB | 应用约 2.0–2.4 ms（与现状相同）；文件经 `SHSimpleIDListFromPath` 约 0.29 ms（比现状多 0.1 ms）；文件夹经路径解析约 3 ms | shell 自己挑最合适的帧再缩放 |
| 把矩形对齐到物理像素 | 非 100% 时必需 | 0 | 0 | 0 | 用 `emath::GuiRounding::round_to_pixels` |
| （可选）图标框改成 32pt | 在 100/125/150/200% 下分别正好是 32/40/48/64，都是常见的原生帧尺寸 | 略大 | — | — | 属于设计决定，行高 46pt 放得下 |

补充测量：用 `SHSimpleIDListFromPath` 构造 item，结果与 `SHCreateItemFromParsingName` 对 exe 和各文件类型**逐字节相同**（14/14 `maxdiff 0`），而且对不存在的路径（例如 `C:\…\x.txt`）也能拿到类型图标，正好对应 kitje 的"generic"文件类型路径。**文件夹例外**：简单 PIDL 不带目录属性，拿到的是文件图标（`maxdiff 255`），文件夹要继续用路径解析。`.lnk` 没有测过，实施时需要确认。

## 推荐修复（草图，未改动 src/）

1. **按物理尺寸加载。** `Job` 加上 `px: u32`，缓存键改成 `"{key}@{px}"`；`pixels_per_point` 变化时（窗口拖到另一块屏）清空缓存。
2. **统一走 `IShellItemImageFactory`。** 去掉 `SIIGBF_BIGGERSIZEOK`，让 shell 选帧并缩放。文档说明 shell 的实现会做 GDI stretch blit，但 shell 会优先选最接近的原生帧，实测效果最好。
3. **alpha 改为直通。**
4. **绘制时对齐像素。** 让纹理和物理像素 1:1 对应。此时 `LINEAR` 与 `NEAREST` 结果相同，保留 `LINEAR` 即可。

`Cargo.toml` 的 windows 特性里需要加上 `Win32_UI_Shell_Common`（探针就是这样配置的）。

```rust
// src/icons.rs（草图）
use windows::Win32::UI::Shell::{SHCreateItemFromIDList, SHSimpleIDListFromPath};
use windows::Win32::System::Com::CoTaskMemFree;

struct Job { key: String, path: String, generic: bool, folder: bool, px: u32 }

fn factory(job: &Job) -> Option<IShellItemImageFactory> {
    unsafe {
        if job.path.starts_with("shell:") || job.folder {
            // AppsFolder 条目和文件夹：按名字解析（文件夹不能用简单 PIDL）。
            return SHCreateItemFromParsingName(&HSTRING::from(job.path.as_str()), None).ok();
        }
        // 文件和文件类型：简单 PIDL，不访问磁盘，路径可以不存在（"x.txt"）。
        let p = if job.generic { format!("C:\\x.{}", extension(&job.path)) } else { job.path.clone() };
        let pidl = SHSimpleIDListFromPath(&HSTRING::from(p));
        if pidl.is_null() { return None; }
        let f = SHCreateItemFromIDList(pidl).ok();
        CoTaskMemFree(Some(pidl as *const c_void));
        f
    }
}

fn load(job: &Job) -> Option<ColorImage> {
    let f = factory(job)?;
    unsafe {
        let n = job.px as i32;
        let hbm = f.GetImage(SIZE { cx: n, cy: n }, SIIGBF_ICONONLY).ok()?;
        let px = bitmap_pixels(hbm);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        let (w, h, buf) = px?;
        // 实测：SIIGBF_ICONONLY 给的是直通 alpha，不是预乘。
        Some(ColorImage::from_rgba_unmultiplied([w, h], &buf))
    }
    // 失败时可以退回现有的 SHGetFileInfoW + 图像列表路径。
}
```

```rust
// src/app.rs（草图），替换第 766 行附近
use eframe::egui::emath::GuiRounding as _;

const ICON_PT: f32 = 30.0; // 或 32.0（可选）
let ppp = ctx.pixels_per_point();
let px = (ICON_PT * ppp).round();           // 100%→30, 125%→38, 150%→45
let side = px / ppp;                         // 换回逻辑点，正好覆盖 px 个物理像素
let center = pos2(rect.left() + 27.0, rect.center().y + dy);
let min = (center - vec2(side, side) / 2.0).round_to_pixels(ppp);
let icon_rect = Rect::from_min_size(min, vec2(side, side));
// …
if let Some(tex) = self.icons.get(path, *kind, px as u32) { rp.image(tex, icon_rect, UV, Color32::WHITE); }
```

预期代价：

- 时间：应用图标加载时间与现在相同；文件图标每个多约 0.1 ms，仍在后台线程；文件夹约 3 ms，原因同上，因为它们改走路径解析。
- 内存：100% 下纹理从 9 KiB 降到 3.5 KiB；200% 下是 14 KiB。
- 行为：DPI 改变时要重新加载一次可见的图标。

不推荐 mipmap，也不推荐从 256 缩放（理由见上表）。如果以后要把同一张纹理画成多种尺寸，例如更大的预览图，那时才值得在 CPU 上为每个目标尺寸各做一次高质量缩放。

## 来源

- Microsoft Learn，[SHGetImageList](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shgetimagelist)：SHIL_LARGE 通常 32×32，SHIL_EXTRALARGE 通常 48×48，SHIL_JUMBO 通常 256×256；进程 DPI aware 时前三种随 DPI 缩放，JUMBO 固定 256。
- Microsoft Learn，[IShellItemImageFactory::GetImage](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ishellitemimagefactory-getimage)：`SIIGBF_BIGGERSIZEOK` 适用于"调用方想自己拉伸"的情况，shell 自身的实现做的是 GDI stretch blit；`SIIGBF_RESIZETOFIT` 只在必要时缩小；`SIIGBF_ICONONLY` 只返回图标。页面没有说明位图的 alpha 格式。
- egui 源码（crates.io 0.38.0）：
  - `epaint/src/textures.rs:170-233`（`TextureOptions::LINEAR` 的 `mipmap_mode: None`，`with_mipmap_mode`）；
  - `epaint/src/image.rs:120-148`（`from_rgba_unmultiplied` 与 `from_rgba_premultiplied`）；
  - `egui_glow/src/painter.rs:28-38, 566-640`（过滤模式映射、`SRGB8_ALPHA8`、`generate_mipmap`）；
  - `egui/src/painter.rs:447-455`（`image` 不对齐像素）；
  - `emath/src/gui_rounding.rs:23-54, 175-180`（`round_to_pixels`）。
- winit 0.30.13 源码：`src/platform_impl/windows/dpi.rs:20-26`。
- 本机实测：`research/icons/probe_output.txt`，由 `research/icons/probe/` 生成。复现命令：`cargo run -- <输出目录> <样例文件目录>`，样例目录里放空的 `sample.txt/pdf/zip/rs/json/docx/png/xlsx/md/py` 即可。
