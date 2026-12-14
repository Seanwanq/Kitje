# Releasing kitje

Versions follow [Semantic Versioning](https://semver.org/). The version is written in one place
only: `version` in `Cargo.toml`. Below 1.0 a release is a **preview**: a GitHub pre-release,
unsigned, not submitted to winget. From 1.0 on it is a **stable release**: signed, and
submitted to winget.

## Release checklist

1. **Bump the version** in `Cargo.toml`, then run `cargo build` so `Cargo.lock` follows.
2. **Write the changelog**: in `CHANGELOG.md`, rename `## [Unreleased]` to
   `## [X.Y.Z] - YYYY-MM-DD` and add a new empty `## [Unreleased]` above it. The release
   workflow copies this section into the release notes, and fails if it is missing or empty.
3. **Commit** both files ("Release X.Y.Z") and push to `main`.
4. **Tag and push the tag**:

   ```powershell
   git tag vX.Y.Z
   ```

   ```powershell
   git push origin vX.Y.Z
   ```

   The tag must be exactly `v` + the version in `Cargo.toml`, or the workflow fails.
5. **Approve the signing requests in SignPath** (stable releases, once signing is set up):
   there are two per release, first `kitje.exe` with the uninstaller, then the installer. Each
   waits at most 60 minutes; if one times out, re-run the workflow.
6. **Check the draft release** on GitHub: it should have `kitje-X.Y.Z-x64.zip`,
   `kitje-X.Y.Z-setup-x64.exe` and `SHA256SUMS.txt`; the notes from the changelog with the
   "Code signing policy" link at the end; and "pre-release" set only for versions below 1.0.
   Download the installer once and check that it installs, and (for stable releases) that
   Windows shows SignPath Foundation as the signer.
7. **Publish** the draft.

If the workflow fails before it creates the draft, fix the problem, delete the tag
(`git push origin :refs/tags/vX.Y.Z` and `git tag -d vX.Y.Z`), and tag again. If it already
created a draft, delete the draft first.

## Things that must never change

- The installer's `AppId` in `installer/kitje.iss`
  (`{DCDE0449-C5D1-4D2D-BA86-043BED0C9222}`). Windows tells installations apart by it: with
  a new one, the next version would be installed next to the old one instead of upgrading it.
- The release asset names (`kitje-<version>-x64.zip`, `kitje-<version>-setup-x64.exe`): the
  winget manifest points at them.

## Once, before applying to SignPath Foundation

- [ ] Two-factor authentication is on for the GitHub account.
- [ ] A SignPath account exists, with two-factor authentication turned on right after signing up.
- [ ] The repository is public and has an OSI-approved license (`LICENSE`, GPL-3.0-or-later),
      and no proprietary components (`cargo about` checks the dependencies' licenses in CI).
- [ ] A preview version has been released in the form that will be signed (installer and zip).
- [ ] `README.md` has a "Code signing policy" section linking to `CODE_SIGNING_POLICY.md`, and
      the release notes end with a "Code signing policy" link (the workflow adds it).
- [ ] `CODE_SIGNING_POLICY.md` lists the team roles and links `PRIVACY.md`; `PRIVACY.md` matches
      what the code does and links the third-party privacy policies.
- [ ] The exe's product name is `kitje` and its product version is the release version (set by
      `build.rs`); SignPath checks these.

## Extra steps for 1.0

- [ ] Review the Dutch translation (`locales/nl.toml`, and the Dutch strings in
      `installer/kitje.iss`) with a native speaker.
- [ ] The first winget submission (`Kitje.Kitje`, publisher `Seanwanq`) is made by hand with
      `wingetcreate new`, pointing at the installer. Later stable releases are submitted by the
      workflow.
