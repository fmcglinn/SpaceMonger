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
6. Publishing triggers `.github/workflows/tap.yml`, which asks
   `fmcglinn/homebrew-tap` to update the cask now (once the tap app is set
   up, below). The tap also checks daily, so the cask catches up even
   without the app.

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
| `TAP_APP_PRIVATE_KEY` | tap.yml | Private key of the tap GitHub App (the whole .pem). |
| `APPLE_CERT_P12`, `APPLE_CERT_PASSWORD`, `APPLE_SIGNING_IDENTITY` | release.yml | Developer ID Application certificate (base64 .p12), its password, and its name. |
| `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` | release.yml | App Store Connect API key for notarisation (base64 .p8). |

Plus one repository **variable** (not secret): `TAP_APP_CLIENT_ID`, the
tap app's client ID.

## The tap GitHub App

`fmcglinn/homebrew-tap` updates its own casks: its `update-cask.yml` reads
SpaceMonger's latest public release and commits with the tap's own token,
daily and on demand. tap.yml only starts that workflow, so the cask updates
minutes after a release instead of the next day.

Starting it takes the tap GitHub App with **Actions: read and write** on
the tap and nothing else. Each run gets a token that lasts an hour and is
revoked when the job ends. If the key leaked, it could start, cancel or
disable the tap's workflows, but not change any cask. One app serves every
project that publishes to the tap. To set it up (once):

1. GitHub → Settings → Developer settings → GitHub Apps → New GitHub App.
   Name it for the tap (e.g. `fmcglinn-tap-bot`), set any homepage URL,
   untick Webhook → Active, give it **Repository permissions → Actions:
   Read and write** and nothing else (Metadata: Read is added
   automatically), and choose "Only on this account".
2. On the app's page, note the **Client ID** and generate a **private key**
   (a .pem downloads).
3. Install the app on your account and choose **Only select repositories →
   homebrew-tap**.
4. In SpaceMonger: Settings → Secrets and variables → Actions. Add the
   variable `TAP_APP_CLIENT_ID` and the secret `TAP_APP_PRIVATE_KEY` (paste
   the .pem), or from the CLI:
   `gh variable set TAP_APP_CLIENT_ID --repo fmcglinn/SpaceMonger` and
   `gh secret set TAP_APP_PRIVATE_KEY --repo fmcglinn/SpaceMonger < key.pem`.
   Then delete the downloaded .pem. Use a separate private key for each
   project, so one can be revoked without touching the others.

To rotate, generate a new key on the app's page, update the secret and
delete the old key.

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
