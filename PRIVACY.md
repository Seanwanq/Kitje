# Privacy

kitje is a launcher that runs on your PC. It collects no usage data, has no telemetry and no
accounts, and sends nothing to its author.

## What stays on your PC

- Settings: `%APPDATA%\kitje\config.toml`.
- Usage history (which items you opened, so they rank higher), and cached currency rates: also in
  `%APPDATA%\kitje`.
- File search asks [Everything](https://www.voidtools.com/), which runs on the same PC, through
  its local interface. Nothing about your files leaves the PC. When you open a file from kitje,
  kitje also tells Everything, which counts it in its own (local) run count.

Uninstalling with the installer asks whether to delete this folder. With the portable version,
delete it yourself.

## When kitje goes online

kitje only connects to the internet when you do one of the things below. All requests go through
Windows' own internet functions (WinINet), so they use your system proxy settings.

| What you do | Where it goes | What is sent |
| --- | --- | --- |
| Look up a word with the dictionary (type `d apple`) | `dict.youdao.com` (NetEase Youdao) | Only the text after the dictionary prefix (`d ` unless you changed it). |
| Convert a currency (type `100 usd to eur`) | `open.er-api.com` (ExchangeRate-API) | Nothing from your search: kitje downloads the whole rate table (US dollar based) and converts on your PC. It downloads again at most once every 12 hours. |
| Search the web (the last row, or a prefix such as `g `) | Your browser opens the search engine you chose | kitje only opens the address in your default browser. What happens next is between you, your browser and that website. |
| Install Everything from the Everything troubleshooter, after you click the button | `winget` downloads Everything 1.4 from voidtools | kitje runs `winget install voidtools.Everything`. Windows asks for your permission (UAC) before installing. |
| Click "Open download page" in the troubleshooter | Your browser opens voidtools.com | Nothing besides opening the page. |

The dictionary and currency conversion can be turned off in Settings → Plugins. Then kitje
never contacts those services.

## Third-party privacy policies

- NetEase Youdao (dictionary): <https://c.youdao.com/dict/law/youdao_dict_privacy.html>
- ExchangeRate-API (currency rates; the privacy policy is part of its terms):
  <https://www.exchangerate-api.com/terms>
- Everything and voidtools: <https://www.voidtools.com/>
- winget (Windows Package Manager) is part of Windows; Microsoft's privacy statement applies:
  <https://privacy.microsoft.com/privacystatement>

## Notifications

kitje shows Windows notifications (for example, when its shortcut is taken). They are created on
your PC and are not sent anywhere.

## Questions

Open an issue at <https://github.com/Seanwanq/Kitje/issues>.
