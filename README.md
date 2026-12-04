# SpaceMonger

A cross-platform disk-space viewer. It draws a folder or drive as nested boxes,
each sized by the space it takes up, so the big things stand out at a glance.

A Rust port of SpaceMonger 1.4, not affiliated with its author.

## Origin

This is a Rust rebuild of SpaceMonger 1.4, the freeware Windows tool Sean
Werkema wrote in 1997–2000. He published its source under the MIT licence at
<https://github.com/seanofw/spacemonger1> (commit `6a41c012`). The treemap
layout (a greedy split into two balanced lists, folder frames with a header
strip, depth-cycled colours) is ported from that source. The scanner, UI and
everything else are new.

## Install

Downloads are on the [releases page](https://github.com/fmcglinn/SpaceMonger/releases).
The builds are not yet signed by Apple or Microsoft, so the first launch
needs one extra step.

- **macOS (Homebrew):** `brew install --cask fmcglinn/tap/spacemonger`.
  This also puts `spacemonger` on your PATH. Open SpaceMonger from
  Applications once and approve it as below first: until then macOS stops
  the `spacemonger` command without a message.
- **macOS (download):** open the `.dmg` and drag SpaceMonger to
  Applications. If macOS says it can't check the app, open System Settings
  → Privacy & Security and click **Open Anyway** next to SpaceMonger.
- **Windows:** unzip and run `spacemonger.exe`. If SmartScreen says
  "Windows protected your PC", click **More info** → **Run anyway**. Keep
  `spacemonger.pdb` beside the exe: crash reports use it for line numbers.
- **Debian/Ubuntu:** `sudo apt install ./spacemonger_X.Y.Z_amd64.deb`.
- **Other Linux:** unpack the `.tar.gz` and run `spacemonger`.
- **From source:** `cargo install --locked --git https://github.com/fmcglinn/SpaceMonger spacemonger`.

`SHA256SUMS` on each release lists the checksum of every file.

### Updates

On first launch SpaceMonger asks whether to check for new versions once a
day. If you agree, it asks api.github.com for the latest release and shows
a banner when there's a newer one, with the upgrade command for Homebrew or
a link to the download. It never downloads or installs anything itself.
Help → Check for Updates Now checks once, whatever the setting; Help →
Check for updates daily turns the daily check on or off.

## Use

```sh
spacemonger                  # open the viewer
spacemonger ~/Downloads      # open and scan a folder
spacemonger --dump / --top 20 [--apparent] [--cross-fs]   # print the largest files
```

- **Open** lists your drives with free space, the last folder, or a folder
  picker.
- **Zoom:** double-click a folder (or select it and press Enter) to zoom in.
  Backspace or Alt+Up zooms out, Home goes to the top, and the breadcrumb
  jumps to any level.
- **Files:** double-click a file to open it. The right-click menu has Open,
  Show in Finder/Explorer, Move to Trash… and Copy path. Cmd+Delete or
  Delete moves the selection to the Trash after you confirm. Nothing is
  ever deleted permanently.
- **Filter** (Cmd/Ctrl+F): a name (plain text or a glob like `*.mp4`), a
  minimum size and an age. Files that don't match are dimmed.
- **Colour** by depth (as in the original) or by file type, with a legend.
- **Size** on disk (allocated) or file length.
- **Density** sets the smallest box that gets a label.

The view fills in while the scan runs. Esc stops a scan, F5 or Cmd+R
rescans.

The File, View and Help menus hold the same actions. Help has About,
links to this repo, and the crash reports folder.

### Crash reports

If SpaceMonger panics, it writes a report (message, location, version,
OS and backtrace) to a `crashes` folder beside its saved settings:

- macOS: `~/Library/Application Support/spacemonger/crashes`
- Linux: `~/.local/share/spacemonger/crashes`
- Windows: `%APPDATA%\spacemonger\data\crashes`

The next launch shows the report with your home folder replaced by `~`.
From there you can copy it, open a pre-filled GitHub issue and paste it
in, or dismiss it. The app never sends a report itself; the only
request it ever makes is the update check described above, and only if
you turn it on or ask for it.

### What gets counted

- Symlinks are recorded but not followed.
- Other filesystems are not entered.
- Hard-linked files count once.
- Unreadable folders are flagged in the status bar, and their contents are
  missing from the totals.
- On macOS, `/System/Volumes/Data` is skipped when scanning `/`. It reports
  the same device as `/`, and everything in it is already reachable through
  the firmlinks (`/Users`, `/Applications`, …), so it would otherwise be
  counted twice.

### Debug aids

`SPACEMONGER_SCREENSHOT=out.bmp spacemonger <path>` saves the window once the scan finishes,
then quits. These variables also apply:

- `SPACEMONGER_ZOOM=<relative path>` opens zoomed into that folder.
- `SPACEMONGER_FILTER=<pattern>` starts with that filter.
- `SPACEMONGER_COLOUR=type` starts in file-type colours.

These work with or without a path:

- `SPACEMONGER_ABOUT=1` opens the About window at start.
- `SPACEMONGER_PANIC=1` panics after the first frame, to test crash
  reporting.
- `SPACEMONGER_UPDATE=X.Y.Z` shows the update banner as if that version
  were out, without contacting GitHub.

## Layout

```
crates/spacemonger-core/   scanner, tree model, treemap layout (no UI, unit-tested)
crates/spacemonger/     desktop app (egui/eframe), binary `spacemonger`
```

## Build

```sh
cargo build --release
cargo test --workspace
```

On macOS, `scripts/bundle-macos.sh` wraps the binary in
`target/release/SpaceMonger.app`. Without a bundle, macOS names the app after
its executable, so the Dock and app switcher show "spacemonger". The command
line stays `spacemonger` either way.

Releases are built by CI; see [RELEASING.md](RELEASING.md).

## Licence

MIT. See [LICENSE](LICENSE), which keeps the original SpaceMonger notice for the
ported parts.
