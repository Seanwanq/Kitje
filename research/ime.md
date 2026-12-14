# 输入法打字时前一个字母消失（issue #7）

> 研究对象：kitje @ `7acb5ff`，eframe/egui/egui-winit 0.38.0，winit 0.30.13，glow 渲染器，Windows 11（build 26300）。
> 文中 crate 路径都相对于 `~/.cargo/registry/src/index.crates.io-*/`。

## 真机验证（2026-12-14）：推翻了第 6 条的推断，找到真正原因

> 这一节写在最后、放在最前。下文「结论速览」和第 6 条里「Windows 给输入法发布局通知导致丢字」的推断**不成立**；第 4 条里"logic-only pass 会摘掉 IMC"才是关键，只是触发它的不是 UI 卡顿。

### 原因（有真机日志证实）

是 **eframe 0.38 在 Windows 上的一个 bug**：

1. kitje 的高度动画每帧发 `InnerSize`。窗口改大小后，`WindowEvent::Resized` 让 eframe 返回 `RepaintNow`（`eframe-0.38.0/src/native/glow_integration.rs:1052-1069`）。在 Windows 上，`handle_event_result` 收到 `RepaintNow` 会**当场**跑一帧完整的 `run_ui_and_paint`（`run.rs:128-139`），不经过 `RedrawRequested`。
2. 与此同时，`check_redraw_requests` 每次调用 `window.request_redraw()` 时，都会用 `or_insert(now + 250 ms)` 记下一个"等 `RedrawRequested` 的截止时间"（`run.rs:237-240`）。这个截止时间**只有** `RedrawRequested` 到达时才会被清掉（`run.rs:440`），第 1 步的当场重绘不会清。由于用的是 `or_insert`，截止时间也不会随新的请求往后推。
3. 所以，只要窗口连续调整大小超过 250 ms，期间一直靠第 1 步重绘、没等到 `RedrawRequested`，截止时间就会到期。eframe 于是跑一次 `PassMode::LogicOnly`（`run.rs:271-289`）。这个机制原本是为 Wayland 加的（[egui#8631](https://github.com/emilk/egui/pull/8631)）。
4. logic-only pass 的输出里 `ime` 为 `None`，egui-winit 就调用 `set_ime_allowed(false)`，也就是 `ImmAssociateContextEx(hwnd, NULL)`，把 IMC 摘掉。微软拼音的组字随之以空结果结束（`WM_IME_ENDCOMPOSITION result=""`）。下一帧 IMC 再挂回来。
5. 之后就是上文「机制」一节描述的过程：egui 仍把 `s` 当作预编辑文本，用户按 `i` 时输入法发来 `Preedit("i")`，`s` 被替换掉。

上游 master（截至 2026-12-14，`run.rs` 最后一次改动是 [egui#8938](https://github.com/emilk/egui/pull/8938)）这段代码没有变化，也没有找到相关 issue，**升级 egui 解决不了**。

### 真机实验

为这次实验临时加了插桩，没有提交；kitje 用 `KITJE_HOME` 作为独立实例运行，测试者用真实键盘和微软拼音打字。

| 轮次 | 条件 | 结果 |
|---|---|---|
| A | `--show` 启动后直接显示，用默认设置，过了约 38 s 才打字，没加修复 | **没复现**。打完 `s` 后的高度动画持续约 243 ms，刚好没到 250 ms。组字期间窗口调整了约 30 次大小，组字照样完成（`s` → `si` → `si'w` → `si'wa` → 上屏「丝袜」）。这直接否定了第 6 条的推断。 |
| C | 待在托盘里，按 Alt+Space 呼出后马上打字，用测试者自己的设置和使用记录，没加修复 | **复现了 3 次**。每次都是在 `Preedit("s")` 之后 285～295 ms 出现 logic-only pass，紧接着 `imc=NULL`，然后 `WM_IME_ENDCOMPOSITION result=""`。 |
| D | 同 C，加上方案 A（组字期间冻结窗口高度） | **没复现**。`s` → `si` → `si'w` → `si'wa` 全程没断，「可以」也正常上屏。组字期间没有出现 logic-only pass；仍出现了 2 次，都在组字之外（上屏后窗口长高时），不影响输入。 |

C 轮日志摘录：

```
362928.1 in     Ime(Preedit { text: "s", .. })
362930.6 output ime=Some(interrupt=false) InnerSize(141)
   …… 约 25 帧，每帧都是 WM_SIZE → logic → ui → output InnerSize(…)，imc=set ……
363209.2 ui     imc=set query="s" composing=true height=676
363222.7 logic  imc=set                    ← 只有 logic，后面没有 ui：logic-only pass
363223.5 wndproc WM_IME_NOTIFY wp=0x4 imc=NULL
363227.3 wndproc WM_IME_ENDCOMPOSITION result="<0>" imc=NULL
363234.3 wndproc WM_IME_SETCONTEXT  imc=set ← 下一帧又挂回来
363471.9 wndproc WM_IME_STARTCOMPOSITION    ← 按 i，输入法重新开始组字
363487.7 in     Ime(Preedit { text: "i", .. })
```

### 修复建议（更新）

- **kitje 里用方案 A**（下文的候选补丁）：组字期间窗口不改大小，上屏后再长高。已在 D 轮真机验证。它之所以有效，是因为组字期间没有了连续的 `RepaintNow`，而不是因为少了布局通知。
- **可选：给 egui 报告这个问题。** 修法应该只要一行：在 `run.rs:128-139` 的 Windows `RepaintNow` 分支里，也执行 `self.windows_redraw_deadlines.remove(&window_id)`。这个 bug 在组字之外也会触发多余的 logic-only pass（D 轮出现了 2 次），只是不影响输入。
- 用户临时绕开的办法：`animations = false`。窗口大小一步到位，就不会出现连续 250 ms 的调整。

## 结论速览（最初的调查，第 6 条已被上文推翻）

| 问题 | 结论 | 把握 |
|---|---|---|
| `s` 是怎么"消失"的 | 输入法那边的组字被重置了，egui 的 `TextEdit` 还把 `s` 当作未上屏的预编辑文本（preedit）。按 `i` 时输入法新开一次组字，发来 `Preedit("i")`，`TextEdit` 先删掉旧预编辑区间（就是 `s`）再插入 `i`。 | 高（读代码可确认） |
| 是不是 kitje 的 `request_focus`、`on_show` 全选、`consume_key`、egui 的 `should_interrupt_composition` 或隐藏窗口打断了组字 | 不是。实测整个组字期间，每一帧的 `ime` 输出都是 `Some(interrupt=false)`，窗口的输入上下文（IMC）一直挂着，也没有出现 logic-only pass。 | 高（有实测） |
| 是什么重置了输入法的组字 | 最可能的原因：kitje 在**组字进行中**调整窗口高度。第一个字母一出来，结果列表随之出现，高度动画在约 300 ms 内发出约 30 次 `InnerSize`。每一次 resize，Windows 都会给输入法发一轮版面变更通知（`IMN_SETCOMPOSITIONWINDOW`、`IMN_SETCANDIDATEPOS`、`IMR_QUERYCHARPOSITION`）。egui 自带的 demo 窗口不会这样 resize，所以那里测不出问题。 | 中（约六成）：通知风暴已实测确认；"微软拼音因此丢掉组字"尚未在真机上验证 |
| egui 0.38 内能不能修 | 能。kitje 自己就能修：组字期间冻结窗口尺寸，上屏之后再长高。升级 egui 或 winit 没用：winit 在 Windows 上仍然只走 IMM32（见 [winit#4843](https://github.com/rust-windowing/winit/issues/4843)）。 | — |

建议的做法：先合入下面的**候选修复**（改动约 20 行，风险低），再请用户用真实的微软拼音按「验证步骤」打一次 `si`。如果修复后仍然丢字，用同一份诊断补丁抓 `WM_IME_*` 日志，就能看出组字是被谁结束的。

## 症状

在搜索框里用微软拼音打"四"：按 `s`，再按 `i`，`s` 就不见了，拼音组字没法完成。见 issue #7。

## 机制：为什么表现为"前一个字母消失"

egui 0.38 的 `TextEdit` 会把预编辑文本直接写进文本缓冲区，也就是 kitje 的 `self.query`，并记住它所在的区间：

- `egui-0.38.0/src/widgets/text_edit/builder.rs:1476-1494`：收到 `ImeEvent::Preedit { text }` 时，先执行 `clear_preedit_text(text, &cursor_range)`，删除当前的预编辑区间，再插入新的 `text`，然后把光标区间设为新的预编辑区间（`CursorMutation::ImeComposition`）。
- `builder.rs:1434-1439`：`clear_preedit_text` 就是 `delete_selected(preedit_range)`。
- `builder.rs:1457-1466`：空的 `Preedit("")` 或 `Commit("")` 只在"正在组字"时才会清掉预编辑文本。

正常情况下 winit 发给 egui 的序列是 `Preedit("s")` → `Preedit("si")` → … → `Preedit("")` → `Commit("四")`。egui-winit 自己在 Windows 11 微软拼音上测过这组序列，见 `egui-winit-0.38.0/src/lib.rs:744-770` 的表格。这时第二步会把 `s` 换成 `si`，一切正常。

要是输入法在 `s` 之后把组字丢了，而 egui 没收到 `Commit`，或者只收到它不在意的 `Ime::Disabled`，`TextEdit` 仍会把 `[0..1)` 当作预编辑区间。用户再按 `i`，输入法新开一次组字，发来的是 `Preedit("i")` 而不是 `Preedit("si")`，`TextEdit` 于是删掉 `s`、写入 `i`。这正是 issue 里描述的现象。

winit 在这种情况下确实可能什么都不报。`WM_IME_COMPOSITION` 只在 `ime_allowed && ime_state != Disabled` 时才处理（`winit-0.30.13/src/platform_impl/windows/event_loop.rs:1527-1579`）。`WM_IME_ENDCOMPOSITION` 会尝试读取结果串，再发 `Ime::Disabled`（`event_loop.rs:1581-1612`），而 egui-winit 对 `Disabled` 不做任何处理（`egui-winit-0.38.0/src/lib.rs:798`）。

所以"前一个字母消失"只是表象，真正的问题是：**输入法在第一个字母之后结束或重置了组字。**

## 排查：逐个核对怀疑点

### 1. 每帧 `request_focus()`：不是

- kitje 的调用只在"没有任何控件有焦点"时触发：`src/app.rs:656-658`。
- egui 0.38 的 `Memory::request_focus` 只在焦点**真正换到另一个控件**时才调用 `interrupt_ime()`：`egui-0.38.0/src/memory/mod.rs:944-953`。这是 [egui#8885](https://github.com/emilk/egui/pull/8885)（修复 [egui#8813](https://github.com/emilk/egui/issues/8813)）带来的改动，已经包含在 0.38 里。
- 实测（见下文「实验」）：打完 `s` 之后每一帧都是 `focused=true`、`ime=Some(interrupt=false)`。

### 2. `on_query_changed` 重建列表：本身不是

重建列表只改 kitje 自己的数据，不碰 `TextEdit` 的状态（`src/app.rs:241-280`、`314-467`）。不过它会改变 `desired_height()`，从而引出第 6 条。

### 3. `on_show` 全选旧文本：不是

`src/app.rs:228-238` 只在每次显示窗口时执行一次。全选的区间会被第一个 `Preedit` 整体替换掉（`builder.rs:1480`），这正是"打字替换上次搜索"想要的效果。显示窗口时的那一次 `request_focus` 会产生 `interrupt=true`，但同一帧里 IME 正好从关闭切换到开启（`egui-winit-0.38.0/src/lib.rs:1271-1298`，`!is_toggling_ime` 分支被跳过），而且这发生在用户开始打字之前。

### 4. 隐藏窗口的处理：打字期间不是

隐藏时 eframe 只跑 logic-only pass（`eframe-0.38.0/src/native/glow_integration.rs:715-747`），这一轮的输出 `ime` 为 `None`（`egui-0.38.0/src/context.rs:1202-1230`）。egui-winit 因此调用 `set_ime_allowed(false)`，也就是 `ImmAssociateContextEx(hwnd, NULL, IACE_CHILDREN)`，把 IMC 从窗口上摘掉（`winit-0.30.13/src/platform_impl/windows/ime.rs:141-151`）。实测：隐藏期间 `imc=NULL`，显示后的第一帧恢复为 `imc=set`。

窗口可见时还有一条路径会走到 logic-only：`RedrawRequested` 超过 250 ms 没来（`eframe-0.38.0/src/native/run.rs:29-36`、`271-289`）。这条路径同样会摘掉 IMC。这是我最初的头号怀疑，但实测打字和高度动画期间一次都没有出现。它仍值得留意：只要 UI 线程卡顿超过 250 ms，就会打断组字。

### 5. `handle_keys` 里的 `consume_key`：不是

组字期间按下的键在 Windows 上是 `VK_PROCESSKEY`。egui-winit 在 `allow_ime` 为真时就把这些键过滤掉了（`egui-winit-0.38.0/src/lib.rs:661-729`，对应 [winit#4508](https://github.com/rust-windowing/winit/issues/4508)）。kitje 消费的只有方向键、Tab、Enter、Esc 和 Ctrl+Shift+C（`src/app.rs:540-551`），而且只在组字之外才会收到这些键。

### 6. 每帧 `ViewportCommand::InnerSize`：最可能的触发点

- kitje 每帧都向目标高度逼近一点，并发一次 `InnerSize`（`src/app.rs:982-996`）。目标高度由列表决定（`desired_height`，`src/app.rs:582-587`），而列表在**第一个拼音字母**一进入 `query` 时就出现了，因为预编辑文本就在 `query` 里。
- winit 把 `request_inner_size` 实现为 `SetWindowPos(SWP_ASYNCWINDOWPOS | SWP_NOMOVE | …)`（`winit-0.30.13/src/platform_impl/windows/window.rs:236-255`、`window_state.rs:465-479`）。
- **实测**：每次 resize 之后，窗口都会立刻收到 `WM_IME_NOTIFY(IMN_SETCOMPOSITIONWINDOW=0xb)`、`WM_IME_REQUEST(IMR_QUERYCHARPOSITION=6)`、`WM_IME_NOTIFY(IMN_SETCANDIDATEPOS=9)` 和 `WM_IME_REQUEST(6)`。动画期间 egui 给出的 IME 光标矩形始终不变（日志里 `cursor=[[55.8 14.5] - [58.8 46.8]]` 一直相同），egui-winit 只在矩形变化时才调用 `set_ime_cursor_area`（`egui-winit-0.38.0/src/lib.rs:1305-1323`）。所以这些通知不是 egui-winit 发的，而是系统的 IMM/CUAS 层在响应窗口尺寸变化。窗口静止的帧里没有出现这些消息。
- 这类消息的含义见微软文档：组字窗口的样式或位置更新时会发 [`IMN_SETCOMPOSITIONWINDOW`](https://learn.microsoft.com/en-us/windows/win32/intl/imn-setcompositionwindow)；输入法向应用询问组字串里字符的坐标时会发 [`IMR_QUERYCHARPOSITION`](https://learn.microsoft.com/en-us/windows/win32/intl/imr-querycharposition)。winit 不处理后者，交给 `DefWindowProc`，返回 0。
- 结论：第一个字母之后，输入法在约 300 ms 内收到约 30 轮版面变化通知；之后结果分批到达，每一批又会触发一轮。这在 egui demo 之类窗口尺寸固定的程序里不会发生，是 kitje 独有的条件，而且时间点正好卡在第一个字母上。
- 尚未确认的一环：**新版微软拼音收到这些通知后是否真的会结束或重置组字。** 我没能在不动用户键盘的前提下驱动真实的输入法，下文给出了验证办法。

### 7. egui 自身的 `Event::Ime` 处理：机制如上，本身没有 bug

前提是 winit 报来的事件完整，`TextEdit` 的处理才是对的。它的弱点在于：输入法悄悄重置组字时，它没法区分"旧预编辑区间"和"已经确认的文字"。这就是第一节描述的机制。

### 8. winit 的 `set_ime_allowed` / `set_ime_cursor_area`

- `set_ime_allowed` 就是 `ImmAssociateContextEx`（`winit-0.30.13/src/platform_impl/windows/ime.rs:141-151`）。打字期间它没有被调用（实测 `imc=set` 一直保持）。相关的已知问题：[winit#2569](https://github.com/rust-windowing/winit/issues/2569)，反复开关 IME 后微软日语输入法的候选窗位置会出错；该 issue 注明微软拼音不受影响。
- `set_ime_cursor_area` 就是 `ImmSetCompositionWindow(CFS_POINT)` 加 `ImmSetCandidateWindow(CFS_EXCLUDE)`（`ime.rs:115-139`）。egui-winit 只在光标矩形变化、`Ime::Enabled`、窗口获得焦点、开关 IME 时调用它（`egui-winit-0.38.0/src/lib.rs:498-499`、`793-797`、`1287`、`1305-1323`），频率和任何 egui 程序一样。
- winit 在 Windows 上只用 IMM32，不支持 TSF，所以不能像浏览器那样通过 `ITextStoreACPSink::OnLayoutChange` 礼貌地告诉输入法"版面变了"，见 [winit#4843](https://github.com/rust-windowing/winit/issues/4843)。

### 9. 已知的 egui/winit 上游 issue

- [egui#8813](https://github.com/emilk/egui/issues/8813)（重复 `request_focus` 打断组字）：已由 [egui#8885](https://github.com/emilk/egui/pull/8885) 在 0.38 修复，kitje 不受影响。
- [winit#4508](https://github.com/rust-windowing/winit/issues/4508)（Windows 上组字期间仍会发 `KeyboardInput`）：egui-winit 已经绕开。
- [winit#4843](https://github.com/rust-windowing/winit/issues/4843)（Windows 上没有 TSF）：仍为 open，所以升级 winit 救不了这个问题。
- 没有找到"窗口在组字期间 resize 导致微软拼音丢字"的现成上游报告。

## 实验

### 方法

在本分支上临时加了插桩（已回退，补丁见附录 A），用 `KITJE_HOME` 指向临时目录，作为独立实例运行。设置 `KITJE_IMELOG` 时，不注册托盘和热键。设置 `KITJE_IMESCRIPT` 时，窗口在屏幕外显示，不抢前台。为了不碰用户的键盘，按微软拼音在 Windows 上经 egui-winit 实际产生的序列（`egui-winit-0.38.0/src/lib.rs:744-770`），在 `raw_input_hook` 里定时注入：600 ms 注入 `Preedit("s")`，1600 ms 注入 `Preedit("si")`，2600 ms 注入 `Preedit("")` 和 `Commit("四")`。同时记录：

- 每帧的 `ImmGetContext(hwnd)`，即 IMC 是否挂着；
- `output_hook` 里的 `platform_output.ime`，以及 `InnerSize` 命令；
- `App::logic` 调用后是否跟着 `ui`，用来识别 logic-only pass；
- 用 `SetWindowSubclass` 记录原始的 `WM_IME_*`、`WM_SIZE`、焦点和激活消息。

注意：eframe 在启动后的第一帧会显示并激活窗口，kitje 原本的启动流程也是这样。所以测试实例启动时会短暂拿到前台（日志开头的 `WM_ACTIVATE`）。

### 结果（未修复）

```
   950.5 inject [Ime(Preedit { text: "s", .. })]
   955.0 output ime=Some(interrupt=false) InnerSize(141)
   998.9 wndproc WM_SIZE        lp=0x8d02d0  imc=set
   999.6 wndproc WM_IME_NOTIFY  wp=0xb       (IMN_SETCOMPOSITIONWINDOW)
  1000.1 wndproc WM_IME_REQUEST wp=0x6       (IMR_QUERYCHARPOSITION)
  1000.7 wndproc WM_IME_NOTIFY  wp=0x9       (IMN_SETCANDIDATEPOS)
  1002.5 ui     imc=set query="s" focused=true height=141
  1035.8 output ime=Some(interrupt=false) InnerSize(500)
  1040.8 wndproc WM_SIZE        lp=0x1f402d0
  1041.7 wndproc WM_IME_NOTIFY  wp=0xb
  …… 一直到 ~1290 ms，每一步高度动画都重复一遍 ……
```

- 每一帧都是 `ime=Some(interrupt=false)`，`imc=set`；显示之后没有 logic-only pass。
- 打完 `s` 后的 300 ms 内，有约 30 组 `WM_SIZE` 加 IME 版面通知。

### 结果（加上候选修复）

```
   957.3 inject [Ime(Preedit { text: "s", .. })]
  1118.5 wndproc WM_IME_NOTIFY wp=0xb              ← 只有光标移动那一次
  1954.8 inject [Ime(Preedit { text: "si", .. })]
  1963.3 wndproc WM_IME_NOTIFY wp=0xb
  2944.8 inject [Ime(Preedit { text: "", .. }), Ime(Commit("四"))]
  2953.4 output ime=Some(interrupt=false) InnerSize(141)   ← 上屏后才开始长高
  2973.5 wndproc WM_SIZE …
  3543.0 ui     query="四" height=633
```

组字期间不再有 `WM_SIZE`，每个按键只剩一次正常的光标位置更新。上屏后窗口照常展开。

## 修复方案

| 方案 | 做法 | 风险 |
|---|---|---|
| **A. 组字期间冻结窗口尺寸（推荐）** | 根据 `Event::Ime` 跟踪是否在组字（`Preedit` 非空表示开始，`Commit` 或空 `Preedit` 表示结束）；组字时目标高度保持当前值，上屏后再动画到新高度。 | 低。只改 kitje；列表在组字期间会被裁在原窗口里，窗口只有搜索栏高时就看不到列表。Spotlight 对未上屏文字也不出结果，体验上反而更干净。 |
| A'. 组字期间不搜索 | 在 A 的基础上，组字时让 `on_query_changed` 跳过，不拿 `s`、`si` 这类拼音字母去搜。 | 低，但会和将来的"拼音首字母匹配"（#5/#6）冲突：那是在不开输入法时打字母，不受影响；只是组字中不再实时出结果。可以以后再定。 |
| B. 窗口一直保持最大高度，只画需要的部分 | 不再 resize。 | 高。透明区域仍会接收点击，亚克力背景铺满整个窗口，需要重做外观和点击穿透（`WS_EX_LAYERED`/region），和 #9、#10 的玻璃效果纠缠在一起。 |
| C. `animations = false` | 用户配置里关掉动画。 | 只能减少 resize 次数（从每键约 30 次降到 1～2 次），不能消除。只适合用户临时绕开。 |
| D. 自己处理 `WM_IME_REQUEST`、子类化窗口 | 回答 `IMR_QUERYCHARPOSITION` 等请求。 | 高，而且不一定有效；winit 和 egui-winit 的消息处理会被绕开。 |
| E. 升级 egui/winit | — | 无效：egui 0.38 已经是修过 #8813 的版本，winit 0.30/0.31 在 Windows 上仍只走 IMM32（winit#4843）。 |

### 推荐：方案 A（候选补丁）

已经在本地编译通过，并在上面的注入实验里验证了"组字期间不 resize、上屏后再长高"。真实输入法上的效果还需按下面的步骤确认。

```diff
--- a/src/app.rs
+++ b/src/app.rs
@@ pub struct Kitje {
     was_focused: bool,
+    /// An IME composition (e.g. pinyin before it becomes 四) is in progress.
+    composing: bool,
     started: bool,
@@ impl Kitje { fn new
             was_focused: false,
+            composing: false,
             started: false,
@@ fn on_show
         self.was_focused = false;
+        self.composing = false;
         self.selected = 0;
@@ fn ui
+        // Resizing the window while the IME is composing makes Windows re-lay-out the
+        // composition, which drops it (issue #7). Track it so the size waits for the commit.
+        ctx.input(|i| {
+            for e in &i.events {
+                match e {
+                    egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => self.composing = !text.is_empty(),
+                    egui::Event::Ime(egui::ImeEvent::Commit(_)) => self.composing = false,
+                    _ => {}
+                }
+            }
+        });
+
         let frame_start = Instant::now();
         self.icons.poll(&ctx);
@@ fn ui
-        // Grow and shrink smoothly towards the height the list needs.
-        let target = self.desired_height();
+        // Grow and shrink smoothly towards the height the list needs. While composing, keep
+        // the size: the list is clipped above the footer until the text is committed.
+        let target = if self.composing { self.height } else { self.desired_height() };
         let dt = self.last_frame.elapsed().as_secs_f32().min(0.05);
```

### 验证步骤（需要用户的真实键盘，约 1 分钟）

1. 打上附录 A 的诊断补丁（可以和方案 A 一起打），执行 `cargo build`。
2. 以独立实例运行，不影响日常用的 kitje：
   ```powershell
   $env:KITJE_HOME = "$env:TEMP\kitje-ime-test"
   $env:KITJE_IMELOG = "$env:TEMP\kitje-ime.log"
   .\target\debug\kitje.exe --show
   ```
3. 用微软拼音打 `si`，再按空格选"四"，然后关闭进程。
4. 查看日志：
   - **如果没加方案 A 时丢字**，日志里会在 `WM_IME_COMPOSITION comp="s"` 之后、按 `i` 之前出现 `WM_SIZE` 和 `WM_IME_NOTIFY wp=0xb`，接着是 `WM_IME_ENDCOMPOSITION` 或者 `WM_IME_COMPOSITION comp="i"`。这就证实了上面的推断。
   - **如果加了方案 A 后不再丢字**，问题就此关闭。
   - **如果加了方案 A 仍然丢字**，说明触发点不是 resize。日志会显示组字被谁结束：`WM_KILLFOCUS` 或 `WM_ACTIVATE` 表示焦点问题；某行 `ui … imc=NULL` 或者 `logic` 后面没跟 `ui` 表示走了 logic-only pass（第 4 条）；如果什么都没有就出现了 `WM_IME_ENDCOMPOSITION`，那就是输入法自身的问题。届时再拿 egui 官方 demo（`TextEdit` 窗口尺寸固定）在同一台机器上对照一次，用来区分"kitje 特有"和"egui+winit+新版微软拼音通用"。

## 附录 A：诊断补丁（临时，不要合入）

以下补丁基于 `7acb5ff`。`KITJE_IMELOG` 指定日志路径；`KITJE_IMESCRIPT=1` 时注入模拟的拼音事件，并把窗口放到屏幕外显示（只用于无人值守测试，真人测试时不要设置）。

```diff
diff --git a/Cargo.toml b/Cargo.toml
--- a/Cargo.toml
+++ b/Cargo.toml
@@ -35,6 +35,7 @@ features = [
     "Win32_UI_Shell",
     "Win32_UI_WindowsAndMessaging",
     "Win32_UI_Input_KeyboardAndMouse",
+    "Win32_UI_Input_Ime",
 ]
diff --git a/src/app.rs b/src/app.rs
--- a/src/app.rs
+++ b/src/app.rs
@@ -926,13 +926,91 @@ fn one_line(...)
+// DEBUG(ime): throwaway instrumentation.
+fn dbg_log(msg: &str) {
+    if let Some(path) = std::env::var_os("KITJE_IMELOG") {
+        use std::io::Write;
+        static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
+        let t = T0.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
+        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
+            let _ = writeln!(f, "{t:8.1} {msg}");
+        }
+    }
+}
+pub fn dbg_log_pub(msg: &str) {
+    dbg_log(msg);
+}
+static DBG_SHOWN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
+static DBG_STEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
+
 impl eframe::App for Kitje {
     fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
         [0.0, 0.0, 0.0, 0.0]
     }
 
+    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
+        dbg_log(&format!("logic  {}", win::dbg_imc()));
+    }
+
+    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
+        // Feed the IME events winit sends for Microsoft Pinyin, on a timer, once shown.
+        if let Some(t0) = DBG_SHOWN.get().filter(|_| std::env::var_os("KITJE_IMESCRIPT").is_some()) {
+            let ms = t0.elapsed().as_millis();
+            let step = DBG_STEP.load(std::sync::atomic::Ordering::Relaxed);
+            let script: [(u128, Vec<egui::Event>); 3] = [
+                (600, vec![egui::Event::Ime(egui::ImeEvent::Preedit { text: "s".into(), active_range_chars: Some(1..1) })]),
+                (1600, vec![egui::Event::Ime(egui::ImeEvent::Preedit { text: "si".into(), active_range_chars: Some(2..2) })]),
+                (2600, vec![
+                    egui::Event::Ime(egui::ImeEvent::Preedit { text: String::new(), active_range_chars: None }),
+                    egui::Event::Ime(egui::ImeEvent::Commit("四".into())),
+                ]),
+            ];
+            if let Some((at, events)) = script.get(step) {
+                if ms >= *at {
+                    DBG_STEP.store(step + 1, std::sync::atomic::Ordering::Relaxed);
+                    dbg_log(&format!("inject {events:?}"));
+                    raw.events.extend(events.iter().cloned());
+                }
+            }
+            if step < script.len() {
+                _ctx.request_repaint();
+            }
+        }
+        for e in &raw.events {
+            if matches!(e, egui::Event::Ime(_) | egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::WindowFocused(_)) {
+                dbg_log(&format!("in     {e:?}"));
+            }
+        }
+    }
+
+    fn output_hook(&mut self, _ctx: &egui::Context, out: &mut egui::FullOutput) {
+        let ime = match &out.platform_output.ime {
+            Some(i) => format!("Some(interrupt={} cursor={:?} rect={:?})", i.should_interrupt_composition, i.cursor_rect, i.rect),
+            None => "None".into(),
+        };
+        let sizes: Vec<String> = out
+            .viewport_output
+            .values()
+            .flat_map(|v| v.commands.iter())
+            .filter_map(|c| match c {
+                ViewportCommand::InnerSize(s) => Some(format!("InnerSize({})", s.y)),
+                _ => None,
+            })
+            .collect();
+        dbg_log(&format!("output ime={ime} {}", sizes.join(" ")));
+    }
+
     fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
         let ctx = ui.ctx().clone();
+        if self.started {
+            dbg_log(&format!(
+                "ui     {} query={:?} focused={:?} height={}",
+                win::dbg_imc(),
+                self.query,
+                ctx.memory(|m| m.focused()).is_some(),
+                self.height
+            ));
+        }
@@ -958,6 +1036,8 @@ impl eframe::App for Kitje {
         if win::take_show_pending() {
             self.on_show(&ctx);
+            let _ = DBG_SHOWN.set(Instant::now());
+            dbg_log("on_show");
         }
diff --git a/src/main.rs b/src/main.rs
--- a/src/main.rs
+++ b/src/main.rs
@@ -92,8 +92,11 @@ fn main() {
     let cfg = config::get();
-    tray::register_hotkey();
-    let _tray = tray::create();
+    let dbg = std::env::var_os("KITJE_IMELOG").is_some();
+    if !dbg {
+        tray::register_hotkey();
+    }
+    let _tray = if dbg { None } else { tray::create() };
     ipc::listen(tray::reload);
diff --git a/src/win.rs b/src/win.rs
--- a/src/win.rs
+++ b/src/win.rs
@@ -35,6 +35,65 @@ fn hwnd() -> Option<HWND> {
 pub fn init(hwnd: isize, ctx: eframe::egui::Context) {
     HWND_RAW.store(hwnd, Ordering::Relaxed);
     let _ = CTX.set(ctx);
+    if std::env::var_os("KITJE_IMELOG").is_some() {
+        use windows::Win32::UI::Shell::SetWindowSubclass;
+        unsafe {
+            let _ = SetWindowSubclass(HWND(hwnd as *mut c_void), Some(dbg_subclass), 0x1fe, 0);
+        }
+    }
+}
+
+/// DEBUG(ime): log the raw IME, focus and activation messages winit sees.
+unsafe extern "system" fn dbg_subclass(
+    h: HWND,
+    msg: u32,
+    wp: windows::Win32::Foundation::WPARAM,
+    lp: windows::Win32::Foundation::LPARAM,
+    _id: usize,
+    _data: usize,
+) -> windows::Win32::Foundation::LRESULT {
+    use windows::Win32::UI::Input::Ime::{GCS_COMPSTR, GCS_RESULTSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext};
+    use windows::Win32::UI::Shell::DefSubclassProc;
+    let name = match msg {
+        0x0006 => Some("WM_ACTIVATE"),
+        0x0007 => Some("WM_SETFOCUS"),
+        0x0008 => Some("WM_KILLFOCUS"),
+        0x001C => Some("WM_ACTIVATEAPP"),
+        0x010D => Some("WM_IME_STARTCOMPOSITION"),
+        0x010E => Some("WM_IME_ENDCOMPOSITION"),
+        0x010F => Some("WM_IME_COMPOSITION"),
+        0x0281 => Some("WM_IME_SETCONTEXT"),
+        0x0282 => Some("WM_IME_NOTIFY"),
+        0x0283 => Some("WM_IME_CONTROL"),
+        0x0286 => Some("WM_IME_CHAR"),
+        0x0288 => Some("WM_IME_REQUEST"),
+        0x0005 => Some("WM_SIZE"),
+        _ => None,
+    };
+    if let Some(name) = name {
+        let mut extra = String::new();
+        unsafe {
+            let himc = ImmGetContext(h);
+            if msg == 0x010F || msg == 0x010E {
+                let read = |kind| {
+                    let n = ImmGetCompositionStringW(himc, kind, None, 0);
+                    if n <= 0 {
+                        return format!("<{n}>");
+                    }
+                    let mut buf = vec![0u16; n as usize / 2];
+                    ImmGetCompositionStringW(himc, kind, Some(buf.as_mut_ptr() as *mut c_void), n as u32);
+                    String::from_utf16_lossy(&buf)
+                };
+                extra = format!(" comp={:?} result={:?}", read(GCS_COMPSTR), read(GCS_RESULTSTR));
+            }
+            extra.push_str(if himc.is_invalid() { " imc=NULL" } else { " imc=set" });
+            if !himc.is_invalid() {
+                let _ = ImmReleaseContext(h, himc);
+            }
+        }
+        crate::app::dbg_log_pub(&format!("wndproc {name} wp={:#x} lp={:#x}{extra}", wp.0, lp.0));
+    }
+    unsafe { DefSubclassProc(h, msg, wp, lp) }
 }
@@ -54,8 +113,35 @@ pub fn toggle() {
+/// DEBUG(ime): is an input context associated with the window right now?
+pub fn dbg_imc() -> String {
+    use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext};
+    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_IMMENABLED};
+    let Some(h) = hwnd() else { return "nohwnd".into() };
+    unsafe {
+        let himc = ImmGetContext(h);
+        let s = format!("imc={} immenabled={}", if himc.is_invalid() { "NULL" } else { "set" }, GetSystemMetrics(SM_IMMENABLED));
+        if !himc.is_invalid() {
+            let _ = ImmReleaseContext(h, himc);
+        }
+        s
+    }
+}
+
 pub fn show() {
     let Some(h) = hwnd() else { return };
+    if std::env::var_os("KITJE_IMESCRIPT").is_some() {
+        // DEBUG(ime): show off-screen without taking the foreground.
+        use windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE;
+        unsafe {
+            let _ = SetWindowPos(h, Some(HWND_TOPMOST), -4000, -4000, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE);
+        }
+        SHOW_PENDING.store(true, Ordering::Relaxed);
+        if let Some(ctx) = CTX.get() {
+            ctx.request_repaint();
+        }
+        return;
+    }
     unsafe {
```

## 来源

- kitje：`src/app.rs`、`src/main.rs`、`src/win.rs`（`7acb5ff`）。
- egui 0.38.0：`src/memory/mod.rs`、`src/context.rs`、`src/widgets/text_edit/builder.rs`、`src/data/output.rs`。
- egui-winit 0.38.0：`src/lib.rs`。
- eframe 0.38.0：`src/native/run.rs`、`src/native/glow_integration.rs`、`src/native/epi_integration.rs`。
- winit 0.30.13：`src/platform_impl/windows/{ime.rs, event_loop.rs, window.rs, window_state.rs}`。
- 上游：[egui#8813](https://github.com/emilk/egui/issues/8813)、[egui#8885](https://github.com/emilk/egui/pull/8885)、[winit#4508](https://github.com/rust-windowing/winit/issues/4508)、[winit#4843](https://github.com/rust-windowing/winit/issues/4843)、[winit#2569](https://github.com/rust-windowing/winit/issues/2569)。
- 微软文档：[IMN_SETCOMPOSITIONWINDOW](https://learn.microsoft.com/en-us/windows/win32/intl/imn-setcompositionwindow)、[IMR_QUERYCHARPOSITION](https://learn.microsoft.com/en-us/windows/win32/intl/imr-querycharposition)。
