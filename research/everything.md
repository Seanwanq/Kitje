# Everything 能否随 kitje 分发？没装 Everything 时怎么办？

> 调研工单：Seanwanq/Kitje#2。本文只收集事实、比较选项；最终决定留给后续工单「1.0 用什么形式分发？」。
> 调研日期：2026-12-14。来源以 voidtools 官网、void（Everything 作者 David Carpenter）在官方论坛的回帖、crate 仓库和 winget 清单为准。

## 问题

1. Everything（voidtools）的许可证是否允许把 Everything 本体或其安装包和 kitje 一起分发？
2. Everything SDK 和 Rust crate `everything-sdk-sys`（GPL-3.0，内含 SDK 的 C 源码；kitje 因它采用 GPL-3.0-or-later）对 kitje 在 GitHub Releases 发布二进制有什么要求？
3. 陌生人的电脑上没有 Everything 时有哪些可行方案，各自代价是什么？
4. kitje 现在怎么检测 Everything，有哪些漏洞（服务不等于客户端；Everything 1.5 的实例名）？

## 现状（代码）

- `src/win.rs` `everything_running()`：`FindWindowW("EVERYTHING_TASKBAR_NOTIFICATION")`，即找 Everything 客户端的托盘 IPC 窗口。
- `src/win.rs` `start_everything()`：只在三个固定路径里找 exe（`C:\Program Files\Everything\Everything.exe`、`C:\Program Files (x86)\Everything\Everything.exe`、`C:\Program Files\Everything 1.5a\Everything64.exe`），找到就以 `-startup` 启动。
- `src/main.rs` 启动时若没在运行就调用 `start_everything()`；`src/app.rs` 和 `src/settings_ui.rs` 在启动失败时打开 `https://www.voidtools.com/`。
- `src/everything.rs` 自己声明 FFI（`Everything_QueryW` 等），只用 `extern crate everything_sdk_sys;` 把编译好的 SDK C 代码链接进来；查询返回 `EVERYTHING_ERROR_IPC`（2）时提示“Everything 没有运行”。应用、历史记录、命令、计算器不依赖 Everything（README 也这样写）。

## 发现

### 1. Everything 本体：MIT 许可证，允许随附再分发

- voidtools 官网的 [License.txt](https://www.voidtools.com/License.txt) 包含两段：Everything 本体的 **MIT 许可证**（Copyright David Carpenter），以及它内含的 **PCRE 的 BSD 式许可证**（Copyright University of Cambridge）。MIT 允许使用、复制、修改、分发、再许可和出售，条件是在所有副本中保留版权声明和许可声明。PCRE 条款要求二进制再分发时在文档或随附材料中复制其版权声明，并且不得用剑桥大学的名义为衍生产品背书。
- void 在论坛上的直接答复：
  - 2017-02-25，有人问依赖 Everything 的应用能否“一起分发或在安装时自动下载 Everything”，void 回复“Yes.”，并指向 License.txt 了解再分发条款（[t=6005](https://www.voidtools.com/forum/viewtopic.php?t=6005)）。
  - 2018-02-14，PortableApps.com 是否可以再分发：void 回复 Everything 使用 MIT 许可证，并贴出全文（[t=6688](https://www.voidtools.com/forum/viewtopic.php?t=6688)）。
- winget 清单 `voidtools.Everything` 1.4.1.1032 的 locale 清单也标注 `License: MIT`（[locale.en-US.yaml](https://github.com/microsoft/winget-pkgs/blob/master/manifests/v/voidtools/Everything/1.4.1.1032/voidtools.Everything.locale.en-US.yaml)）。
- 例外：论坛中有帖子说 **Everything Server**（下载页上单独列出的服务器插件）面向商业用途，个人免费、公司需付费。这一点只出现在搜索摘要里，未逐字核对；kitje 不涉及它。
- 结论：**法律上可以**把 Everything 安装包或便携版放进 kitje 的发布物；条件是随附 Everything 的 MIT 声明和 PCRE 声明。Everything 是独立程序，和 kitje 放在同一个发布包里属于 GPLv3 §5 所说的“聚合”（aggregate），不会让 Everything 受 GPL 约束，也不会让 kitje 受影响（[GPLv3 §5](https://www.gnu.org/licenses/gpl-3.0.html#section5)，[GPL FAQ: Mere aggregation](https://www.gnu.org/licenses/gpl-faq.html#MereAggregation)）。

### 2. SDK 与 `everything-sdk-sys` 的许可

- **Everything SDK（1.4 版，即 SDK v2）**：`Everything.c` 文件头是 MIT 许可（`Copyright (C) 2022 David Carpenter`），见 crate 内 vendored 的 [Everything.c](https://github.com/owtotwo/everything-sdk-rs/blob/main/everything-sdk-sys/Everything-SDK/src/Everything.c)。`everything_ipc.h` 没有许可文件头。void 2018-02-13 答复可以重新编译并修改 SDK 的 DLL（[t=6687](https://www.voidtools.com/forum/viewtopic.php?t=6687)）。
- **Everything 1.5 的 SDK v3**：源码在 [voidtools/everything_sdk3](https://github.com/voidtools/everything_sdk3)，仓库标注 MIT；改用命名管道 IPC（[论坛 t=15853](https://www.voidtools.com/forum/viewtopic.php?t=15853)）。
- **`everything-sdk-sys` 0.0.3+2**（2023-12-12，至今最新版）：Cargo.toml 中 `license = "GPL-3.0-or-later"`（[crates.io API](https://crates.io/api/v1/crates/everything-sdk-sys)），仓库 README 写明使用 GPLv3（[owtotwo/everything-sdk-rs](https://github.com/owtotwo/everything-sdk-rs)）。注意：
  - 仓库里**没有 LICENSE 文件**（git tree 中无此文件），GPL 只体现在 Cargo.toml 和 README。
  - crate 自己的代码很少：`build.rs` 用 `cc` 编译 vendored 的 `Everything.c`；`src/lib.rs` 约 23 行，只是重新导出 `bindings.rs` 中手写的 FFI 声明，外加两个 stub 函数。真正进入 kitje 二进制的实质代码是 MIT 的 `Everything.c`。
  - kitje 并不使用 crate 的 Rust 绑定（`src/everything.rs` 自己写了 FFI 声明），只借它完成 C 代码的编译和链接。
- **kitje 在 GitHub Releases 发二进制时 GPLv3 的要求**（只要 kitje 仍是 GPL-3.0-or-later，无论是否必须）：
  - 提供对应源码（Corresponding Source）。按 [GPLv3 §6(d)](https://www.gnu.org/licenses/gpl-3.0.html#section6)，在同一地方提供源码的同等访问即可，并在二进制旁边写清源码在哪。GitHub Release 附带的 tag 源码压缩包满足这一点，前提是该 tag 能构建出该二进制；只要还在提供这些二进制，源码就必须一直可获取。
  - 随附 GPLv3 全文（[§4](https://www.gnu.org/licenses/gpl-3.0.html#section4)）。
  - 随附所有 MIT/BSD 依赖的版权声明：至少包括 Everything SDK（David Carpenter，MIT），以及 Rust 依赖（eframe、windows 等）的声明。可以用 `cargo about` 或 `cargo-bundle-licenses` 一类工具生成，这是工程建议，不是本次核实的结论。
  - 如果一并分发 Everything，还要附 Everything 的 License.txt（MIT + PCRE）。
- 事实补充（供许可决策参考，不在本工单范围）：如果 kitje 把 MIT 的 `Everything.c` 直接 vendor 进来自己用 `cc` 编译，就可以完全不依赖这个 GPL crate。是否因此改许可证属于另一个决定。

### 3. Everything 的变体和安装方式

- **下载页**（[downloads](https://www.voidtools.com/downloads/)）：稳定版 1.4.1.1032 提供安装包 exe（NSIS）、MSI、便携 ZIP、Lite（exe/MSI/ZIP）。1.5 现为 **Beta 1.5.0.1424b**（[everything-1.5a 页](https://www.voidtools.com/everything-1.5a/)），提供安装包、MSI、ZIP，**没有 Lite**。
- **Lite 不能用**：官方 FAQ 说明 Lite 去掉了 ETP/FTP、HTTP 服务器和 **IPC**，“The SDK will not work with the Lite version.”（[FAQ](https://www.voidtools.com/faq/#what_is_the_lite_version_of_everything)）。
- **索引需要权限**：NTFS 索引需要 Everything 服务，或者以管理员身份运行 Everything（[FAQ](https://www.voidtools.com/faq/#what_are_the_system_requirements_for_everything)）。安装本身需要管理员权限（UAC）（[Installing Everything](https://www.voidtools.com/support/everything/installing_everything/)）。
- **便携版**：解压即用，`Everything.exe` 与安装版相同，不改动系统（同上）。但没有服务时，要么 UAC 提权运行，要么 NTFS 索引为空（FAQ“结果列表为空或只有驱动器”）。便携版也可以用 `Everything.exe -install <path> -install-options ...` 自行安装（[论坛 t=5673](https://www.voidtools.com/forum/viewtopic.php?t=5673)）。
- **静默安装**（void 在 [t=5673](https://www.voidtools.com/forum/viewtopic.php?t=5673) 给出，2016 年起持续更新，2026-08-14 补充 1.5 的 MSI）：
  - NSIS：`Everything-Setup.exe /S -install-options "<options>" /D=<安装目录>`；`/S` 区分大小写，`/D=` 必须放在最后且不加引号。默认选项包括 `-app-data -disable-run-as-admin -install-efu-association -install-run-on-system-startup -install-service -install-desktop-shortcut -install-start-menu-shortcuts` 等。
  - MSI：`msiexec /i Everything.msi /qn`，属性默认都为 1，例如 `EVERYTHING_SERVICE=1 START_ON_STARTUP=0 DESKTOP_SHORTCUT=0`。
  - 所有安装器命令行选项见 [Command Line Options](https://www.voidtools.com/support/everything/command_line_options/)（`-install-service`、`-install-run-on-system-startup`、`-startup`、`-instance` 等）。
  - 论坛搜索结果显示 1.5.0.1397a 起安装不再需要管理员权限（同一线程 2025-11 的帖子；未逐字核对，需在决策前复核）。
- **winget**：`voidtools.Everything` 当前 1.4.1.1032（2026-01-23）。x64/x86 提供 `wix`（MSI，machine scope）、`nullsoft`（machine scope）和 `zip` portable 三种安装器；ARM/ARM64 只有 portable zip（[installer.yaml](https://github.com/microsoft/winget-pkgs/blob/master/manifests/v/voidtools/Everything/1.4.1.1032/voidtools.Everything.installer.yaml)）。同目录下还有 Alpha、Beta、Cli、Lite 子包。winget 随 App Installer 预装在 Windows 11 上，但首次登录后才异步注册，也可能缺失；非管理员运行时，需要提权的安装器会弹 UAC，用户拒绝则安装失败（[Microsoft Learn: WinGet](https://learn.microsoft.com/en-us/windows/package-manager/winget/)）。
  - 注意：winget 清单中 nullsoft 安装器没有写 `InstallerSwitches`，因此 winget 用 NSIS 默认的 `/S`，**不会**传 `-install-options`，会按 Everything 的默认选项安装（含服务、开机启动、桌面快捷方式）。用 `--installer-type wix` 可以选 MSI；`--override` 可以自定义参数。这一行为由 winget 的通用规则推断，未实测。

### 4. 检测：客户端窗口、服务和 1.5 的实例名

- SDK v2（kitje 当前用的）通过 `WM_COPYDATA` 与客户端窗口通信，窗口类在 `everything_ipc.h` 中定义为 `EVERYTHING_TASKBAR_NOTIFICATION`（[everything_ipc.h](https://github.com/owtotwo/everything-sdk-rs/blob/main/everything-sdk-sys/Everything-SDK/ipc/everything_ipc.h)）。`Everything.c` 调用 `FindWindow(EVERYTHING_IPC_WNDCLASS, 0)`，**不支持实例名**；找不到窗口时返回 `EVERYTHING_ERROR_IPC`。SDK 页面明确写着需要 Everything **客户端**在运行（[SDK](https://www.voidtools.com/support/everything/sdk/)）。
- **服务不够**：服务只负责以特权读取 NTFS，IPC 由客户端回答。void 在 2026-08-19 说过“Everything IPC doesn't use the service.”（[t=15853](https://www.voidtools.com/forum/viewtopic.php?t=15853)）。所以 kitje 查找托盘窗口的做法是对的。
- **命名实例**：实例名会作为后缀加到窗口类上，形如 `EVERYTHING_TASKBAR_NOTIFICATION_(<instance name>)`（void，2016-06-29，[p=15072](https://voidtools.com/forum/viewtopic.php?p=15072)）。实例通过 `-instance <name>` 指定（[Multiple Instances](https://www.voidtools.com/support/everything/multiple_instances/)）。
- **Everything 1.5 alpha**：默认运行在 `1.5a` 实例中，所以窗口类是 `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)`，服务和文件名也带 1.5a。在 ini 中写 `alpha_instance=0` 可以去掉托盘/搜索窗口类和 mutex 上的 1.5a 后缀，但服务和文件名仍保留（void，2021-03-19，[p=36428](https://www.voidtools.com/forum/viewtopic.php?p=36428)）。**结果：kitje 的 `everything_running()` 和 SDK v2 都连不上默认配置的 1.5 alpha。**`start_everything()` 里的 `Everything 1.5a` 路径能启动它，但启动后仍然搜不到。
- **Everything 1.5 beta**（现状）：void 说过 1.5a 实例会在进入 beta 时移除（2023-03-02 [p=53837](https://www.voidtools.com/forum/viewtopic.php?p=53837)；2025-05-02 [t=16470](https://www.voidtools.com/forum/viewtopic.php?t=16470)），2026-06-26 又确认“By default, there's no instance name for the beta version.”（[t=15853](https://www.voidtools.com/forum/viewtopic.php?t=15853)）。SDK v3 帖说旧版 SDK 与 Everything 1.5 兼容（同帖 2024-11-28）。所以 **1.5 beta 预计能被现有检测和 SDK v2 识别**，但 beta 的安装路径（是否仍为 `C:\Program Files\Everything\`、exe 是否叫 `Everything.exe` 或 `Everything64.exe`）没有在官方页面上查到，`start_everything()` 可能找不到它。
- **SDK v3（1.5）的 IPC** 是命名管道 `\\.\PIPE\Everything IPC Session <session-id>`，有实例时为 `\\.\PIPE\Everything IPC (<instance>)`。官方示例先连无名实例，再回退到 `1.5a`（[everything_sdk3 README](https://github.com/voidtools/everything_sdk3)）。void 建议“先连无名实例”（[t=16470](https://www.voidtools.com/forum/viewtopic.php?t=16470)）。Everything 1.4 没有管道服务器。
- **其他缺口**：`start_everything()` 只查三个硬编码路径，漏掉自定义安装目录、便携版、winget portable（装到 winget 的包目录）、ARM64 和 1.5 beta。可以改为读卸载注册表项（NSIS 安装的 ARP 键名是 `Everything`，即 winget 清单中的 ProductCode；MSI 用 GUID 键名），或找到正在运行的进程来定位 exe。这是建议，未实测。另外，客户端在运行但数据库尚未加载时，可以用 `Everything_IsDBLoaded()` 区分“没运行”和“正在建索引”。

### 5. 不用 Everything 的后备：Windows Search

- Windows 自带的索引可以用 Windows Search SQL 经 OLE DB 提供程序 `Search.CollatorDSO` 查询 `SystemIndex`（[Microsoft Learn: Querying the index with Windows Search SQL syntax](https://learn.microsoft.com/en-us/windows/win32/search/-search-sql-windowssearch-entry)）。它只覆盖已建立索引的位置（默认主要是用户文件夹和开始菜单），速度和“整盘文件名即时匹配”的体验不如 Everything；需要另写一套 COM/OLE DB 代码和排序逻辑。

## 选项比较

| 选项 | 可行性 | 法律状态 | 用户体验 | 工作量 / 维护 |
|---|---|---|---|---|
| A. 在 Release 中打包 Everything 安装包（或 kitje 自己的安装器内嵌它） | 可行 | MIT + PCRE，允许；需附 License.txt；与 GPL 属聚合 | 一次下载搞定；但已装 Everything 的用户会重复安装，版本冲突（1.4/1.5）要处理；安装仍需 UAC | 中：要做安装器或捆绑脚本；每次 Everything 发安全更新（如 1.4.1.1032 修复了安全问题）都要跟进，否则分发过时版本 |
| B. 打包便携版 ZIP（放在 kitje 旁边） | 技术上可行，体验差 | 同上 | 没有服务时 NTFS 索引要么每次 UAC 提权，要么为空；自己再装服务又回到需要管理员 | 中：要管理便携版的配置、开机启动和升级 |
| C. Lite 版 | **不可行** | MIT | — | Lite 没有 IPC，SDK 不工作（官方 FAQ） |
| D. 首次运行引导下载（打开 voidtools 下载页） | 可行，现状的增强版 | 不分发，无额外义务 | 用户需离开 kitje 手动下载安装，流失率较高；1.4 和 1.5 beta 的选择要讲清楚 | 低：现有 `win::open("https://www.voidtools.com/")` 可改为更明确的引导页或对话框 |
| E. 首次运行一键安装：调用 `winget install voidtools.Everything`（可加 `--installer-type wix`、`--override`、`--accept-package-agreements --accept-source-agreements`） | 在大多数 Win11 上可行；winget 可能未注册或被企业策略禁用 | 不分发，无额外义务 | 一次点击加一次 UAC；默认选项会装服务、开机启动、桌面快捷方式，可能超出用户预期，需要用 override 控制 | 低到中：需要处理 winget 缺失、失败、UAC 被拒和安装后首次启动的情况；版本由 winget 社区仓库维护 |
| F. 首次运行一键安装：kitje 下载官方安装包并用 `/S -install-options ...` 或 `msiexec /qn` 静默安装 | 可行 | 不分发；即使缓存也属 MIT 允许范围 | 与 E 相近，而且可以精确控制安装选项 | 中：要自己处理下载、校验 SHA256（官方提供校验文件）、版本号和升级；下载 URL 带版本号，需要跟进 |
| G. 降级模式：没有 Everything 时只提供应用、命令、计算器、历史文件 | 已基本具备（`add_local` 不依赖 Everything） | 无 | 立即可用，但“搜文件”这一核心卖点缺失；需要清楚提示如何开启 | 低：主要是 UI 文案和设置页提示 |
| H. 后备文件搜索：Windows Search（`SystemIndex`） | 可行 | 系统 API，无 | 能搜到已索引位置的文件，速度和覆盖面不如 Everything | 高：新的 COM/OLE DB 代码路径、排序、两套结果合并和测试 |
| I. 检测改进（与上面任一选项正交） | 可行 | 无 | 让已装 1.5 alpha/beta、自定义路径或便携版的用户“开箱即用” | 低到中：增加 `_(1.5a)` 窗口类识别、改为从注册表/进程定位 exe；要真正连上 1.5 alpha 的 1.5a 实例，需要 SDK v3（命名管道）或改 SDK v2 的窗口类 |

## 推荐方向（供决策工单参考）

1. **不在 Release 中捆绑 Everything 本体**（A、B）。法律上允许，但带来重复安装、版本冲突和持续跟进安全更新的负担；Lite（C）不可行。
2. **默认采用 G + E（或 F）组合**：没有 Everything 时 kitje 照常工作（应用、命令、计算器、历史），顶部/设置页提示“安装 Everything 以搜索文件”，用户确认后通过 winget 一键安装（winget 不可用时回退到 D，打开下载页）。安装选项要明确告诉用户（服务、开机启动），最好用 `--override` 去掉桌面快捷方式等多余项。
3. **同时做 I（检测改进）**：至少识别 `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)` 并给出准确提示（“检测到 Everything 1.5 alpha，请升级到 1.5 beta 或设 alpha_instance=0”），以及用注册表或进程定位 exe，而不是只查三个硬编码路径。
4. H（Windows Search 后备）价值有限、成本高，建议 1.0 之后再考虑。
5. 无论选哪个，GitHub Release 都要附带 GPLv3 全文、第三方许可声明（含 Everything SDK 的 MIT 声明）和源码指引。

## 待人工决定的开放问题

1. kitje 是否主动替用户安装第三方软件（即使需要用户点击确认和 UAC）？还是只做引导？
2. 默认引导用户装 Everything **1.4 稳定版**还是 **1.5 beta**？1.5 beta 预计能被现有 SDK v2 连接，但未在本机实测；安装路径未查到官方说明。
3. 是否要支持仍在用 1.5 alpha（`1.5a` 实例）的用户：只做提示，还是引入 SDK v3 / 修改 SDK v2 的窗口类以真正连上？
4. 是否保留 GPL-3.0-or-later？`everything-sdk-sys` 的实质内容是 MIT 的 `Everything.c`，kitje 也没用它的 Rust 绑定；直接 vendor `Everything.c` 就能去掉这个 GPL 依赖。这是许可选择，不是技术障碍。
5. winget 一键安装时采用哪些安装选项（服务、开机启动、快捷方式、右键菜单）？是否需要在 kitje 中展示这些选项？
6. 1.0 是否要提供 kitje 自己的安装器（MSI/MSIX/winget 包）？如果提供，可以在 winget 清单里把 `voidtools.Everything` 声明为依赖（`Dependencies.PackageDependencies`），这又是另一种“随附”方式，需在分发工单里一起考虑。
7. 需要实测确认的点：1.5 beta 的窗口类和安装路径；1.5.0.1397a 起免管理员安装的说法；winget 对 nullsoft 安装器默认传入的参数。
