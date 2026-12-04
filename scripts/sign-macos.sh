#!/bin/sh
# Sign and notarise a macOS release artifact with a Developer ID.
#
# Usage: scripts/sign-macos.sh app path/SpaceMonger.app
#        scripts/sign-macos.sh dmg path/SpaceMonger.dmg
#
# Without APPLE_CERT_P12 set it does nothing: releases stay ad-hoc
# signed until the Apple secrets are added to the repository (see
# RELEASING.md). This path is untested until a certificate exists.
#
# Environment (all from repository secrets):
#   APPLE_CERT_P12          base64 of the Developer ID Application .p12
#   APPLE_CERT_PASSWORD     the .p12 password
#   APPLE_SIGNING_IDENTITY  e.g. "Developer ID Application: Name (TEAMID)"
#   APPLE_API_KEY_P8        base64 of the App Store Connect API key (.p8)
#   APPLE_API_KEY_ID        its key ID
#   APPLE_API_ISSUER        its issuer ID
set -eu

[ $# -eq 2 ] || {
    echo "usage: $0 app|dmg PATH" >&2
    exit 2
}
kind=$1
target=$2

if [ -z "${APPLE_CERT_P12:-}" ]; then
    echo "sign-macos: APPLE_CERT_P12 is not set; $target stays unsigned (ad hoc)"
    exit 0
fi

tmp=${RUNNER_TEMP:-$(mktemp -d)}
keychain=$tmp/signing.keychain-db
key=$tmp/notary-key.p8

# One temporary keychain per job, made on the first call.
if [ ! -f "$keychain" ]; then
    kc_pass=$(openssl rand -hex 16)
    printf '%s' "$APPLE_CERT_P12" | base64 --decode >"$tmp/cert.p12"
    security create-keychain -p "$kc_pass" "$keychain"
    security set-keychain-settings -lut 21600 "$keychain"
    security unlock-keychain -p "$kc_pass" "$keychain"
    security import "$tmp/cert.p12" -k "$keychain" -P "$APPLE_CERT_PASSWORD" -T /usr/bin/codesign
    security set-key-partition-list -S apple-tool:,apple: -s -k "$kc_pass" "$keychain" >/dev/null
    # shellcheck disable=SC2046 # the existing list is several words on purpose
    security list-keychains -d user -s "$keychain" $(security list-keychains -d user | tr -d '"')
    rm -f "$tmp/cert.p12"
    printf '%s' "$APPLE_API_KEY_P8" | base64 --decode >"$key"
fi

notarise() {
    xcrun notarytool submit "$1" --wait \
        --key "$key" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER"
}

case $kind in
    app)
        codesign --force --options runtime --timestamp \
            --sign "$APPLE_SIGNING_IDENTITY" "$target"
        codesign --verify --deep --strict "$target"
        ditto -c -k --keepParent "$target" "$tmp/notarise.zip"
        notarise "$tmp/notarise.zip"
        xcrun stapler staple "$target"
        ;;
    dmg)
        codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$target"
        notarise "$target"
        xcrun stapler staple "$target"
        ;;
    *)
        echo "sign-macos: unknown kind '$kind'" >&2
        exit 2
        ;;
esac
