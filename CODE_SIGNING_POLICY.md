# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by
[SignPath Foundation](https://signpath.org/).

## What is signed

Releases from version 1.0 on are signed: `kitje.exe` (also the one in the portable zip), the
installer `kitje-<version>-setup-x64.exe`, and the uninstaller inside it. Preview versions below
1.0 may be unsigned; their release page says so.

Signed files are built from this repository's source by GitHub Actions
([`.github/workflows/release.yml`](.github/workflows/release.yml)), from a tagged commit. Nothing
built on a personal computer is signed. Every signing request is approved by hand.

## Team roles

kitje is maintained by one person, who holds every role:

| Role | Who |
| --- | --- |
| Authors (committers): may change the source without further review | [Seanwanq](https://github.com/Seanwanq) |
| Reviewers: review every change from anyone else, such as pull requests | [Seanwanq](https://github.com/Seanwanq) |
| Approvers: approve each signing request | [Seanwanq](https://github.com/Seanwanq) |

Everyone in these roles uses multi-factor authentication for GitHub and for SignPath.

## Privacy

kitje sends information to other networked systems only when the user asks for it: a dictionary
lookup, a currency conversion, a web search, or installing Everything. See
[PRIVACY.md](PRIVACY.md) for exactly what goes where, and for the privacy policies of those
services.

## Installing and uninstalling

The installer says where it installs kitje and offers its choices (start with Windows, run now)
on its last page. It can be uninstalled from Settings → Apps; the uninstaller asks before
deleting settings. [README.md](README.md#download) describes removing the portable version.

## Reporting a problem

If you find a signed kitje file that was not built from this repository, or think a signed
release is harmful, open an issue at <https://github.com/Seanwanq/Kitje/issues>, or contact
SignPath Foundation at <https://signpath.org/>.
