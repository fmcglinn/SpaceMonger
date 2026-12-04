#!/bin/sh
# Build a .deb from a Linux release binary. Run on Debian or Ubuntu
# (needs dpkg-deb and objdump).
#
# Usage: scripts/package-deb.sh [BINARY]   default target/release/spacemonger
# Output: target/release/spacemonger_<version>_<arch>.deb
set -eu

cd "$(dirname "$0")/.."

bin=${1:-target/release/spacemonger}
[ -x "$bin" ] || {
    echo "package-deb: $bin is not an executable; build it first" >&2
    exit 1
}

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
arch=$(dpkg --print-architecture)
# The newest glibc symbol version the binary links against.
glibc=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -n 1)

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT

install -Dm755 "$bin" "$root/usr/bin/spacemonger"
install -Dm644 assets/icon-256.png "$root/usr/share/icons/hicolor/256x256/apps/spacemonger.png"
install -Dm644 LICENSE "$root/usr/share/doc/spacemonger/copyright"

mkdir -p "$root/usr/share/applications"
cat >"$root/usr/share/applications/spacemonger.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=SpaceMonger
GenericName=Disk Usage Viewer
Comment=See what's using your disk
Exec=spacemonger %f
Icon=spacemonger
Terminal=false
Categories=System;Utility;Filesystem;
Keywords=disk;space;usage;treemap;
EOF

size=$(du -sk "$root/usr" | cut -f1)

# winit and wgpu load their display and graphics libraries at run time,
# so they don't show up as linked libraries; they're listed by hand.
# wgpu uses Vulkan if it can and falls back to OpenGL ES through EGL.
# The file picker goes through the XDG desktop portal.
mkdir -p "$root/DEBIAN"
cat >"$root/DEBIAN/control" <<EOF
Package: spacemonger
Version: $version
Architecture: $arch
Maintainer: Fraser McGlinn <fmcglinn@users.noreply.github.com>
Installed-Size: $size
Depends: libc6 (>= $glibc), libgcc-s1, libxkbcommon0, libvulkan1 | libegl1, libwayland-client0 | libx11-xcb1
Recommends: xdg-desktop-portal
Section: utils
Priority: optional
Homepage: https://github.com/fmcglinn/SpaceMonger
Description: disk-space treemap viewer
 SpaceMonger draws a folder or drive as nested boxes, each sized by the
 space it takes up, so the big things stand out at a glance. A Rust port
 of SpaceMonger 1.4.
EOF

out=target/release/spacemonger_${version}_${arch}.deb
dpkg-deb --root-owner-group --build "$root" "$out" >/dev/null
echo "$out"
