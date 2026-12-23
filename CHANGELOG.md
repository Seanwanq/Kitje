# Changelog

All notable changes to kitje are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and kitje uses
[Semantic Versioning](https://semver.org/).

When releasing, rename **Unreleased** to the new version and date, for example
`## [0.9.0] - 2027-01-15`. The release workflow copies that section into the draft
release and fails if the tagged version has no section here.

## [Unreleased]

### Added

- Interface in Chinese, English and Dutch, following the Windows display language;
  Settings can switch it.
- A welcome wizard on first run (tray menu → Welcome guide…): interface language, the shortcut
  (tried out on the spot, or changed when another program has it), getting Everything,
  start-up, dictionary and currency switches, and examples to try.
- System commands and Settings pages can be found by their name in any of the three languages.
- Names with Chinese characters can be found by their pinyin.
- The calculator follows the Windows decimal separator (a decimal comma where that is usual).
- Currency conversion to your local currency, with currency names in three languages.
- Problems with the shortcut (for example, taken by PowerToys Run) are reported as Windows
  notifications; clicking one opens Settings.
- Everything troubleshooter (tray menu): checks the Everything setup step by step, fixes
  what it can, and can install Everything with winget.
- kitje can run without Everything (Settings → Files), and notifies once when Everything stops
  working.
- Version, product name and icon in the exe's file properties.
- The search field shows, on a grey tint after what you typed, the name of the selected result
  (the rest of it when it starts with what you typed); `Tab` or `→` takes it. `Tab` no longer
  moves the selection.
- At the right of the search field, the icon of what opens the selected result: the program
  a file opens with, the program itself, Explorer for folders, the browser for web rows.
- Search inside a folder or a browser: when the search field holds a folder's or a browser's
  whole name, `Tab` turns it into a capsule. In a folder, an empty field lists what changed
  last and typing searches the folder and below; in a browser, an address opens as typed and
  anything else is searched, with the engine its keyword names (Settings → Web search can turn
  keywords off there). `Backspace` in an empty field selects the capsule and again removes it;
  `Esc` in an empty field goes back to the name. The capsule stays when the window reopens.

### Changed

- The window keeps its height while an IME is composing.
- The launcher is drawn with Direct3D 11 into a composition swap chain instead of OpenGL,
  the groundwork for its rounded acrylic look. `KITJE_RENDERER=glow` brings back OpenGL,
  which kitje also uses by itself when Direct3D 11 is not available.
- The launcher and the welcome wizard have large, continuous (iOS-style) rounded corners on system acrylic. Their drop shadow follows the corners. Where Windows can't do that (before
  Windows 11, transparency effects off), it keeps Windows' own acrylic with 8 px corners.
- Result icons are loaded at their exact size on screen.
- Starting kitje points the "start with Windows" entry at the current exe.
- kitje compiles voidtools' Everything SDK (MIT) itself instead of depending on
  `everything-sdk-sys` (GPL-3.0).
- In the result list, moving the mouse no longer moves the selection: a click selects a row,
  a double click opens it (Ctrl+double click shows it in Explorer).
- The accent colour follows Windows as it changes, in every kitje window, without reopening
  it. Like Windows' own controls, a dark window uses a lighter shade of it and a light window
  a darker one, and text on it is black or white, whichever reads better.
- The launcher's and the welcome wizard's glass is clear instead of frosted: a lighter tint,
  no grain, and the colours behind it more vivid. Like smoked glass, it also darkens what is
  behind it (in the light theme, lightens it), so grey text stays readable over a white or a
  black window.
- On Windows 11 the launcher opens by shrinking into place out of a blur and closes by growing
  away into one, instead of fading in and vanishing.
- The settings window and the Everything troubleshooter have kitje's own title bar instead of
  the system's, with rounded corners and the launcher's glass: behind the settings sidebar and
  behind the whole troubleshooter. They still drag, snap (including snap layouts on the
  maximize button), resize and maximize like any window.

### Fixed

- The accent colour is the one chosen in Windows Settings; kitje could show an older one.
- The settings window in dark mode had light buttons and toggles when Windows was in light
  mode.
- Quitting kitje also closes the windows it opened (Settings, the welcome guide, the
  Everything troubleshooter), and so does kitje ending unexpectedly.