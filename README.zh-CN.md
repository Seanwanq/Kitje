# kitje

[English](README.md) | 简体中文

一个小而快的 Windows 启动器，风格类似 Spotlight，用 Rust 编写。文件搜索通过 [Everything](https://www.voidtools.com/) 完成；应用来自开始菜单自己的列表（包括应用商店应用）。界面有中文、英文和荷兰语。

- **默认快捷键 `Alt+Space`**（可以在设置里改）。再按一次、按 `Esc` 或点击别处，窗口就会隐藏。
- Spotlight 风格的外观：Windows 11 亚克力模糊、圆角、浅色/深色主题跟随系统、选中项使用系统强调色、Segoe Fluent 图标，底栏显示各个按键的作用
- 动画（可以关闭）：Windows 11 上打开时窗口从虚到实缩小成形，关闭时从实到虚放大消失（其他系统上淡入），高度随列表平滑变化，选中项滑动，新行淡入
- 分组：最佳匹配 / 应用 / 命令和设置 / 窗口 / 文件夹 / 文件 / 词典 / 网页
- 排序会学习：打开过的项目排得更靠前
- 常驻托盘；启动时隐藏；空闲时几乎不占 CPU，工作集约 2 MB。再次运行 `kitje.exe` 会打开启动器。

## 下载

从 [GitHub Releases](https://github.com/Seanwanq/Kitje/releases) 下载 kitje。需要 64 位 Windows 10 或 11。

- **安装版**（推荐）：`kitje-<版本>-setup-x64.exe`。只为当前用户安装，不需要管理员权限，装到 `%LOCALAPPDATA%\Programs\kitje`，开始菜单里有入口。安装新版本会原地升级，设置保留。在“设置 → 应用”里卸载；卸载时会询问是否同时删除设置。
- **免安装版**：`kitje-<版本>-x64.zip`。解压到任意位置，运行 `kitje.exe`。要删除时，先在它的设置里关掉“开机时启动”，从托盘退出，再删除这个文件夹（设置在 `%APPDATA%\kitje`，也可以一起删掉）。

每个版本附带的 `SHA256SUMS.txt` 列出了这两个下载文件的校验和。

**预览版（1.0 之前）没有签名**，运行前 Windows SmartScreen 会警告：选择 **更多信息 → 仍要运行**。从 1.0 起的版本都有签名，见[代码签名政策](CODE_SIGNING_POLICY.md)。

托盘菜单 → Everything 排查会检查 Everything，并可以用 winget 帮你安装（Everything 1.4，来自 voidtools）。没有 Everything 时，应用、命令、计算器等照常可用，只有文件搜索需要它。

## 可以输入什么

| 输入 | 结果 |
| --- | --- |
| `chrome`、`report.docx` | 应用、文件夹、文件（Everything） |
| `12*(3+4)`、`sqrt(2)*3`、`sin(30°)`、`5!`、`20% of 150`、`0xff + 1` | 计算器；按 Enter 复制结果 |
| `10 km to mi`、`100 f to c`、`1.5 gb to mb`、`1 亩 to m2`、`255 to hex` | 单位和进制换算 |
| `100 usd to cny`、`50 欧元换人民币`、`$20` | 汇率（汇率表来自 open.er-api.com，缓存 12 小时；不发送搜索内容） |
| `关机`、`重启`、`锁屏`、`sleep`、`清空回收站` | 系统命令（关机、重启、注销、休眠需要再按一次 Enter 确认） |
| `蓝牙`、`display`、`环境变量`、`设备管理器` | Windows 设置页面和系统工具 |
| `< chrome`（或任意文字） | 切换到已打开的窗口 |
| `> ipconfig /all` | 在控制台中运行；`Ctrl+Shift+Enter` 以管理员身份运行 |
| `d apple`、`d 苹果` | 词典（有道，英汉互查）；只发送 `d ` 后面的文字 |
| `github.com`、`localhost:3000` | 打开网址 |
| `g rust egui`、`bd 天气`、`gh egui`、`yt …`、`bili …`、`zh …`、`wiki …`、`tr …` | 用对应的引擎搜索网页 |
| 任意内容 | 最后一行：用默认引擎搜索网页 |

前缀、搜索引擎以及启用哪些插件，都在设置窗口里设置。

## 按键

| 按键 | 作用 |
| --- | --- |
| `↑` `↓` | 移动选中项 |
| `Tab`，或光标在末尾时按 `→` | 接受灰色补全：搜索框换成选中项的名字 |
| 文件夹或浏览器名字完整时按 `Tab` | 在其中搜索：名字变成胶囊，在后面继续输入 |
| 输入框为空时按 `Backspace` | 选中胶囊；再按一次删掉它 |
| `Enter` | 打开 / 运行 / 复制 |
| `Ctrl+Enter` | 在资源管理器中显示 |
| `Ctrl+Shift+Enter` | 以管理员身份运行 |
| `Ctrl+Shift+C` | 复制完整路径 |
| `Esc` | 清空搜索；再按一次退出胶囊，或关闭 |
| 单击 / 双击 | 选中一行 / 打开（按住 `Ctrl` 双击：在资源管理器中显示） |

## 设置

托盘菜单 → **设置…**（或在启动器里输入 `kitje`）打开设置窗口：快捷键录制、开机启动、主题、动画、宽度和结果数量、插件及其前缀、网页搜索引擎、排除的路径。改动立即生效。

设置保存在 `%APPDATA%\kitje\config.toml`。如果手动编辑这个文件，请用托盘 → **重新加载设置**，或运行 `kitje.exe --reload`。

## 隐私

kitje 不收集使用数据，使用记录只保存在你的电脑上。只有在你要求时它才会联网：查词典、换算汇率、网页搜索、安装 Everything。[PRIVACY.md](PRIVACY.md)（英文）逐项列出了这些情况。

## 说明

- **文件通过 Everything 搜索。** kitje 启动时，如果 Everything 客户端没有运行，会在后台启动它（只有 Everything 服务时无法响应搜索）。托盘菜单 → Everything 排查会逐项检查和修复，也能用 winget 安装 Everything 1.4。应用、命令和计算器不需要 Everything；可以在“设置 → 文件”里关闭 Everything。
- 如果 `Alt+Space` 已被占用（例如被 PowerToys Run 占用），kitje 会发一条通知；点开就进入设置，可以直接换一个快捷键。
- 搜索分阶段进行：应用和命令（本地，立即）→ 名称以输入开头的文件（约 30 ms）→ 名称包含输入的文件（约 100 ms）。搜索途中再输入一个字母，旧的阶段会被丢弃。
- 开发者工具：
  - `kitje.exe --query chrome` 打印排序后的文件和应用结果。
  - `kitje.exe --bench-typing chrome 120` 模拟输入，打印每个阶段结果到达的时间。
  - `kitje.exe --dict apple` 打印一次词典查询结果。
  - `KITJE_TRACE=1` 把耗时写入 `%TEMP%\kitje-trace.log`。
  - `KITJE_HOME=<文件夹>` 使用另一个设置文件夹，并作为独立实例运行，方便在平时用的 kitje 旁边测试。
  - `KITJE_RENDERER=glow` 用 OpenGL 而不是 Direct3D 11 绘制 kitje 的窗口。Direct3D 11 不可用时，kitje 也会自动改用它。
  - `KITJE_BACKDROP=dwm` 用 Windows 自带的亚克力（8 px 圆角），而不是 kitje 自己的圆角玻璃（20 px）。

## 构建

```powershell
cargo build --release
```

输出是 `target\release\kitje.exe`（单个文件，不需要运行库）。需要 MSVC 工具链：Everything SDK 的 C 源码会编译进 exe。Rust 版本固定在 `rust-toolchain.toml` 里。发版方法见 [RELEASING.md](RELEASING.md)（英文）。

## 代码签名政策（Code signing policy）

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).（由 SignPath.io 免费提供代码签名，证书来自 SignPath Foundation。）详见 [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)（英文）。

## 许可证

kitje 以 [GNU 通用公共许可证 3.0 或更高版本](LICENSE) 授权。它通过 voidtools 的 Everything SDK（MIT，收录在 `vendor/everything-sdk`）与 Everything 通信；其余依赖都使用宽松许可证。发布的下载文件中附有 `THIRD-PARTY-NOTICES.txt`。
