#!/bin/sh
# Print one version's section of CHANGELOG.md, without its heading.
# Used as the GitHub release notes.
#
# Usage: scripts/release-notes.sh X.Y.Z
set -eu

cd "$(dirname "$0")/.."

[ $# -eq 1 ] || {
    echo "usage: $0 X.Y.Z" >&2
    exit 2
}

out=$(awk -v v="$1" '
    $0 ~ "^## " v "( |$)" { f=1; next }
    /^## / { f=0 }
    f
' CHANGELOG.md | sed -e '/./,$!d')

[ -n "$out" ] || {
    echo "release-notes: no section for $1 in CHANGELOG.md" >&2
    exit 1
}
printf '%s\n' "$out"
