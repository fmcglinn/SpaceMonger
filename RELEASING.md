# Releasing SpaceMonger

## Cutting a release

1. Make sure `CHANGELOG.md` has the changes under `## Unreleased`.
2. On a clean `main`, run `scripts/release.sh X.Y.Z`. It sets the version
   in `Cargo.toml` and `Cargo.lock`, moves the Unreleased notes under
   `## X.Y.Z - <date>`, commits, and tags `vX.Y.Z`. It does not push.
3. Push the commit and the tag: `git push origin main vX.Y.Z`.
4. `.github/workflows/release.yml` checks that the tag matches
   `Cargo.toml`, runs the CI checks, builds every platform and creates a
   **draft** release with the files, `SHA256SUMS` and the changelog section.
5. Check the draft: download a file or two, compare checksums, read the notes.
   Then publish it.
6. Publishing triggers `.github/workflows/tap.yml`, which updates the cask
   in `fmcglinn/homebrew-tap` (once `TAP_TOKEN` is set).

To build all the files without releasing, run the release workflow by hand
(Actions → release → Run workflow). The files are kept as workflow artifacts.

## What gets built

| Platform | Files | Notes |
|---|---|---|
| macOS | `SpaceMonger-X.Y.Z-macos-universal.dmg`, `.zip` | arm64 + x86_64, macOS 11+. `spacemonger.dSYM` sits in `Contents/MacOS` so crash reports have line numbers. |
| Windows | `SpaceMonger-X.Y.Z-windows-x86_64.zip` | `spacemonger.exe` with `spacemonger.pdb` beside it. |
| Linux | `SpaceMonger-X.Y.Z-linux-x86_64.tar.gz`, `spacemonger_X.Y.Z_amd64.deb` | Built on Ubuntu 22.04 so the glibc floor stays low. Debug sections compressed. |

The scripts run locally too: `scripts/bundle-macos.sh [--universal]`,
`scripts/package-deb.sh` (on Debian or Ubuntu), and `scripts/make-icons.sh`
after replacing `assets/icon.png`.

## Repository secrets

| Secret | Used by | Purpose |
|---|---|---|
| `TAP_TOKEN` | tap.yml | Fine-grained token, Contents read/write on `fmcglinn/homebrew-tap` only. |
| `APPLE_CERT_P12`, `APPLE_CERT_PASSWORD`, `APPLE_SIGNING_IDENTITY` | release.yml | Developer ID Application certificate (base64 .p12), its password, and its name. |
| `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` | release.yml | App Store Connect API key for notarisation (base64 .p8). |

## Turning on signing later

**macOS.** Join the Apple Developer Program, create a *Developer ID
Application* certificate, export it as .p12, and create an App Store Connect
API key with the Developer role. Add the six `APPLE_*` secrets. From then on
`scripts/sign-macos.sh` signs with the hardened runtime, notarises and
staples both the app and the .dmg. That path hasn't run yet, so watch the
first signed release closely; in particular, check that codesign accepts
the `.dSYM` inside `Contents/MacOS`. Once releases are notarised, remove the
Gatekeeper caveat from the cask and the README.

**Windows.** Not wired up yet. When a certificate or Azure Trusted Signing
account exists, add a signing step after "Build and package for Windows"
that signs `spacemonger.exe` before it is zipped, with an `if:` on its
secret like the macOS steps.
