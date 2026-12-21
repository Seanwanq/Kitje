# kitje

English | [简体中文](README.zh-CN.md)

A small, fast Spotlight-style launcher for Windows, written in Rust. File search goes through [Everything](https://www.voidtools.com/); apps come from the Start menu's own list (Store apps included). The interface is in English, Chinese and Dutch.

- **Default shortcut `Alt+Space`** (changeable in Settings). Press it again, press `Esc`, or click elsewhere to hide the window.
- Spotlight-style look: Windows 11 acrylic blur, rounded corners, light/dark theme follows the system, highlight in the system accent colour, Segoe Fluent icons, a footer showing what each key does
- Animations (can be turned off): on Windows 11 the window shrinks into place out of a blur as it opens and grows away into one as it closes (elsewhere it fades in), its height follows the list smoothly, the selection slides, new rows fade in
- Sections: Top Hit / Applications / Commands & Settings / Windows / Folders / Files / Dictionary / Web
- Ranking learns: items you've opened rank higher
- Lives in the tray; starts hidden; about 0 CPU and ~2 MB working set while idle. Running `kitje.exe` again opens the launcher.

## Download

Get kitje from [GitHub Releases](https://github.com/Seanwanq/Kitje/releases). It needs 64-bit Windows 10 or 11.

- **Installer** (recommended): `kitje-<version>-setup-x64.exe`. Installs for your user only, without administrator rights, into `%LOCALAPPDATA%\Programs\kitje`, with a Start menu entry. Installing a newer version upgrades in place and keeps your settings. Uninstall it from Settings → Apps; it asks whether to delete your settings too.
- **Portable**: `kitje-<version>-x64.zip`. Unzip it anywhere and run `kitje.exe`. To remove it, turn off "Start with Windows" in its settings, quit it from the tray, and delete the folder (and `%APPDATA%\kitje` for the settings).

`SHA256SUMS.txt` on each release lists the checksums of both downloads.

**Preview versions (below 1.0) are not signed**, so Windows SmartScreen warns before running them: choose **More info → Run anyway**. Releases from 1.0 on are signed; see the [code signing policy](CODE_SIGNING_POLICY.md).

Tray menu → Everything troubleshooter checks for Everything and can install it for you with winget (Everything 1.4, from voidtools). Without Everything, apps, commands, the calculator and the rest still work; only file search needs it.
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
| `↑` `↓` | Move the selection |
| `Tab`, or `→` at the end of the text | Take the grey completion: the selected result's name |
| `Tab` on a folder's or browser's whole name | Search inside it: the name becomes a capsule, type after it |
| `Backspace` in an empty field | Select the capsule; again to remove it |
| `Enter` | Open / run / copy |
| `Ctrl+Enter` | Show in Explorer |
| `Ctrl+Shift+Enter` | Run as administrator |
| `Ctrl+Shift+C` | Copy the full path |
| `Esc` | Clear the search; again to leave the capsule, or to close |
| Click / double click | Select a row / open it (`Ctrl`+double click: show in Explorer) |

## Settings

Tray menu → **Settings…** (or type `kitje` in the launcher) opens the settings window: shortcut recorder, start with Windows, theme, animations, width and result counts, plugins and their prefixes, web search engines, excluded paths. Changes apply immediately.

They are stored in `%APPDATA%\kitje\config.toml`. If you edit that file by hand, use tray → **Reload settings** or run `kitje.exe --reload`.

## Privacy

kitje collects no usage data. Your usage history stays on your PC. It only goes online when you ask it to: a dictionary lookup, a currency conversion, a web search, or installing Everything. [PRIVACY.md](PRIVACY.md) lists each of these.

## Notes

- **Files are searched with Everything.** At startup kitje runs the Everything client in the background if it isn't running already (the Everything service alone doesn't answer searches). Tray menu → Everything troubleshooter checks and fixes the setup, and can install Everything 1.4 with winget. Apps, commands and the calculator work without Everything; Settings → Files can turn Everything off.
- If `Alt+Space` is already taken (for example by PowerToys Run), kitje sends a notification; clicking it opens Settings, ready for another shortcut.
- Search runs in stages: apps and commands (local, instant) → files whose names start with the query (~30 ms) → files whose names contain it (~100 ms). If you type another letter mid-search, the old stages are dropped.
- Developer tools:
  - `kitje.exe --query chrome` prints the ranked file and app results.
  - `kitje.exe --bench-typing chrome 120` simulates typing and prints when each stage arrives.
  - `kitje.exe --dict apple` prints a dictionary lookup.
  - `KITJE_TRACE=1` writes timings to `%TEMP%\kitje-trace.log`.
  - `KITJE_HOME=<folder>` uses another settings folder and runs as a separate instance, which is handy for testing next to your normal kitje.
  - `KITJE_RENDERER=glow` draws kitje's windows with OpenGL instead of Direct3D 11. kitje also falls back to it by itself when Direct3D 11 is not available.
  - `KITJE_BACKDROP=dwm` uses Windows' own acrylic (8 px corners) instead of kitje's rounded glass (20 px).

## Build

```powershell
cargo build --release
```

The output is `target\release\kitje.exe` (single file, no runtime needed). It needs the MSVC toolchain: the Everything SDK's C source is compiled into the exe. The Rust version is pinned in `rust-toolchain.toml`. [RELEASING.md](RELEASING.md) describes how releases are made.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). Details: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md).

## License

kitje is licensed under the [GNU General Public License v3.0 or later](LICENSE). It talks to Everything through voidtools' Everything SDK (MIT), vendored in `vendor/everything-sdk`; all its other dependencies use permissive licenses. Release downloads include `THIRD-PARTY-NOTICES.txt`.