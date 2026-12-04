#!/bin/sh
# Derive the platform icons from assets/icon.png (1024x1024, RGBA).
#
#   assets/icon.icns     macOS app bundle
#   assets/icon.ico      Windows (PNG-compressed entries, Vista and later)
#   assets/icon-256.png  Linux .desktop icon and the window icon
#
# Run on macOS (uses sips and iconutil) after replacing assets/icon.png,
# then commit the results. CI uses the committed files.
set -eu

cd "$(dirname "$0")/.."

src=assets/icon.png
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

set=$tmp/icon.iconset
mkdir "$set"
for s in 16 32 128 256 512; do
    sips -z "$s" "$s" "$src" --out "$set/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    sips -z "$d" "$d" "$src" --out "$set/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set" -o assets/icon.icns
cp "$set/icon_256x256.png" assets/icon-256.png

for s in 16 24 32 48 64 128 256; do
    sips -z "$s" "$s" "$src" --out "$tmp/ico_$s.png" >/dev/null
done
python3 -I - "$tmp" assets/icon.ico <<'EOF'
import struct, sys
tmp, out = sys.argv[1], sys.argv[2]
sizes = [16, 24, 32, 48, 64, 128, 256]
blobs = [open(f"{tmp}/ico_{s}.png", "rb").read() for s in sizes]
head = struct.pack("<HHH", 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
entries = b""
for s, b in zip(sizes, blobs):
    dim = 0 if s == 256 else s  # 0 means 256 in the ICO format
    entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(b), offset)
    offset += len(b)
with open(out, "wb") as f:
    f.write(head + entries + b"".join(blobs))
EOF

ls -l assets
