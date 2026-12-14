# kitje

A small, fast Spotlight-style launcher for Windows, written in Rust. File search goes through the [Everything](https://www.voidtools.com/) SDK; apps come from the Start menu's own list (Store apps included).

- **Default shortcut `Alt+Space`** (changeable in Settings). Press it again, press `Esc`, or click elsewhere to hide the window.
- Spotlight-style look: Windows 11 acrylic blur, rounded corners, light/dark theme follows the system, highlight in the system accent colour, Segoe Fluent icons, a footer showing what each key does
- Animations (can be turned off): the window fades in, its height follows the list smoothly, the selection slides, new rows fade in
- Sections: Top Hit / Applications / Commands & Settings / Windows / Folders / Files / Dictionary / Web
- Ranking learns: items you've opened rank higher
- Lives in the tray; starts hidden; about 0 CPU and ~2 MB working set while idle. Running `kitje.exe` again opens the launcher.

## What you can type

| Type | Result |
| --- | --- |
| `chrome`, `report.docx` | Apps, folders, files (Everything) |
| `12*(3+4)`, `sqrt(2)*3`, `sin(30°)`, `5!`, `20% of 150`, `0xff + 1` | Calculator; Enter copies the result |
| `10 km to mi`, `100 f to c`, `1.5 gb to mb`, `1 亩 to m2`, `255 to hex` | Unit and base conversion |
| `100 usd to cny`, `50 欧元换人民币`, `$20` | Currency (rates from open.er-api.com, cached 12 h; no search text is sent) |
| `关机`, `重启`, `锁屏`, `sleep`, `清空回收站` | System commands (shutdown / restart / sign out / hibernate ask for a second Enter) |
| `蓝牙`, `display`, `环境变量`, `设备管理器` | Windows Settings pages and system tools |
| `< chrome` (or any text) | Switch to an open window |
| `> ipconfig /all` | Run in a console; `Ctrl+Shift+Enter` as administrator |
| `d apple`, `d 苹果` | Dictionary (Youdao, English ↔ Chinese); only the text after `d ` is sent |
| `github.com`, `localhost:3000` | Open the URL |
| `g rust egui`, `bd 天气`, `gh egui`, `yt …`, `bili …`, `zh …`, `wiki …`, `tr …` | Search the web with that engine |
| anything | Last row: search the web with the default engine |

Prefixes, engines and which plugins are on are all set in the settings window.

## Keys

| Key | Action |
| --- | --- |
| `↑` `↓` / `Tab` | Move the selection |
| `Enter` | Open / run / copy |
| `Ctrl+Enter` | Show in Explorer |
| `Ctrl+Shift+Enter` | Run as administrator |
| `Ctrl+Shift+C` | Copy the full path |
| `Esc` | Clear the search; again to close |

## Settings

Tray menu → **设置…** (or type `kitje` in the launcher) opens the settings window: shortcut recorder, start with Windows, theme, animations, width and result counts, plugins and their prefixes, web search engines, excluded paths. Changes apply immediately.

They are stored in `%APPDATA%\kitje\config.toml`. If you edit that file by hand, use tray → **重新加载设置** or run `kitje.exe --reload`.

## Build

```powershell
cargo build --release
```

The output is `target\release\kitje.exe` (single file, no runtime needed). Requires the MSVC toolchain (the Everything SDK C source is compiled into the exe).

## Notes

- **Files are searched with Everything.** At startup kitje runs the Everything client in the background if it isn't running already (the Everything service alone doesn't answer searches). Tray menu → Everything troubleshooter checks and fixes the setup, and can install Everything 1.4 with winget. Apps, commands and the calculator work without Everything; Settings → Files can turn Everything off.
- If `Alt+Space` is already taken (for example by PowerToys Run), kitje sends a notification; clicking it opens Settings, ready for another shortcut.
- Network use: only the dictionary (text after its prefix, to dict.youdao.com) and currency rates (one download from open.er-api.com). Both go through WinINet and use the system proxy. Both can be turned off.
- Search runs in stages: apps and commands (local, instant) → files whose names start with the query (~30 ms) → files whose names contain it (~100 ms). If you type another letter mid-search, the old stages are dropped.
- Developer tools:
  - `kitje.exe --query chrome` prints the ranked file and app results.
  - `kitje.exe --bench-typing chrome 120` simulates typing and prints when each stage arrives.
  - `kitje.exe --dict apple` prints a dictionary lookup.
  - `KITJE_TRACE=1` writes timings to `%TEMP%\kitje-trace.log`.
  - `KITJE_HOME=<folder>` uses another settings folder and runs as a separate instance, which is handy for testing next to your normal kitje.
- kitje is GPL-3.0-or-later. It talks to Everything through voidtools' Everything SDK (MIT), vendored in `vendor/everything-sdk` and compiled by `build.rs`; all its dependencies use permissive licenses.
