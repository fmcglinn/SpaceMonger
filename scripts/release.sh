#!/bin/sh
# Cut a release locally: bump the version, date the changelog, commit, tag.
# It never pushes. Pushing the tag starts .github/workflows/release.yml.
#
# Usage: scripts/release.sh X.Y.Z
set -eu

cd "$(dirname "$0")/.."

die() {
    echo "release: $*" >&2
    exit 1
}

[ $# -eq 1 ] || die "usage: $0 X.Y.Z"
new=$1
echo "$new" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
    die "'$new' is not X.Y.Z"

[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || die "not on main"
[ -z "$(git status --porcelain)" ] || die "working tree is not clean"
git rev-parse -q --verify "refs/tags/v$new" >/dev/null && die "tag v$new already exists"

old=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[ "$old" != "$new" ] || die "Cargo.toml is already at $new"

# The Unreleased section must say something.
notes=$(awk '/^## Unreleased/{f=1; next} /^## /{f=0} f && NF' CHANGELOG.md)
[ -n "$notes" ] || die "CHANGELOG.md has nothing under ## Unreleased"

# Only [workspace.package] has a bare `version = "..."` line at column 0.
sed -i.bak "s/^version = \"$old\"$/version = \"$new\"/" Cargo.toml
rm -f Cargo.toml.bak
cargo update --workspace --quiet

today=$(date +%Y-%m-%d)
awk -v v="$new" -v d="$today" '
    /^## Unreleased/ && !done { print; print ""; print "## " v " - " d; done=1; next }
    { print }
' CHANGELOG.md >CHANGELOG.md.tmp
mv CHANGELOG.md.tmp CHANGELOG.md

git add Cargo.toml Cargo.lock CHANGELOG.md
git commit -q -m "Release $new"
git tag -a "v$new" -m "SpaceMonger $new"

echo "Tagged v$new on $(git rev-parse --short HEAD)."
echo "Push when ready:  git push origin main v$new"
