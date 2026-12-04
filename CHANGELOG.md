# Changelog

All notable changes to SpaceMonger are listed here. Versions follow
[Semantic Versioning](https://semver.org/). `scripts/release.sh` moves the
Unreleased section under the new version when a release is cut.

## Unreleased

## 0.1.0 - 2026-12-04

### Added

- Treemap viewer with live scanning, zoom, breadcrumb, hover details and
  depth or file-type colouring, ported from SpaceMonger 1.4's layout.
- Open, Show in Finder/Explorer, Get Info/Properties, Move to Trash and
  Copy path actions.
- Select several boxes (Cmd/Ctrl-click) to see their combined size and
  move them to the Trash together.
- Name, size and age filter that dims non-matching files.
- Drive list with free space, saved settings, and `--dump` for the
  largest files from the command line.
- Crash reports saved locally and offered on the next launch.
- File, View and Help menus and an About window.
- App icon.
- Opt-in daily check for new versions (asked on first launch, changeable
  in Help). It shows a banner with the upgrade command or download link
  and never installs anything itself.
- Releases for macOS (universal .dmg), Windows (.zip) and Linux (.deb and
  .tar.gz), with a Homebrew cask: `brew install --cask fmcglinn/tap/spacemonger`.
