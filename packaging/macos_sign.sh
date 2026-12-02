#!/bin/bash
# macos_sign.sh <binary>: on a macOS runner of .github/workflows/release.yml, the binary signed with the project's
# Developer ID and notarized by Apple, in place. Refused (exit 1, said why) when a secret is missing, when the
# signature is not the team's with the hardened runtime, or when notarization is anything but Accepted (Apple's log
# is printed). A bare command-line program cannot be stapled: Gatekeeper checks its notarization online.
# The secrets come from the environment only (never an argument, never printed):
#   APPLE_CERTIFICATE (the .p12, base64), APPLE_CERTIFICATE_PASSWORD, APPLE_SIGNING_IDENTITY, APPLE_TEAM_ID,
#   APPLE_API_KEY (the App Store Connect key's id), APPLE_API_ISSUER, APPLE_API_KEY_P8 (the key itself).
# The certificate goes into a temporary keychain of this run; it, the .p12, the key file and the zip sent to Apple are
# deleted when this ends, however it ends.
set -euo pipefail
binary=${1:?usage: macos_sign.sh <binary>}
fail() { echo "macos_sign.sh: $1" >&2; exit 1; }
[ -f "$binary" ] || fail "no file $binary"
for name in APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_SIGNING_IDENTITY APPLE_TEAM_ID APPLE_API_KEY \
            APPLE_API_ISSUER APPLE_API_KEY_P8; do
  [ -n "${!name:-}" ] || fail "$name is not set: a macOS release binary is signed and notarized, or not built"
done

work=$(mktemp -d)
keychain="$work/signing.keychain-db"
searched=$(security list-keychains -d user | tr -d '"' | xargs)
cleanup() {
  security list-keychains -d user -s $searched > /dev/null 2>&1 || true      # the runner's own search list back
  security delete-keychain "$keychain" > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# The certificate, in a keychain of this run only, its password random and never shown
umask 077
printf '%s' "$APPLE_CERTIFICATE" | base64 --decode > "$work/certificate.p12"
keychain_password=$(openssl rand -hex 24)
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security import "$work/certificate.p12" -k "$keychain" -f pkcs12 -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign > /dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" > /dev/null
security list-keychains -d user -s "$keychain" $searched

# Signed: Developer ID, hardened runtime, a secure timestamp
codesign --force --options runtime --timestamp --keychain "$keychain" --sign "$APPLE_SIGNING_IDENTITY" "$binary"
codesign --verify --strict --verbose=2 "$binary"
details=$(codesign --display --verbose=2 "$binary" 2>&1)
team=$(printf '%s\n' "$details" | sed -n 's/^TeamIdentifier=//p')
[ "$team" = "$APPLE_TEAM_ID" ] || fail "the signature's team is '$team', not the project's"
printf '%s\n' "$details" | grep -q '^CodeDirectory .*flags=.*runtime' || fail "the signature has no hardened runtime"
printf '%s\n' "$details" | grep -q '^Timestamp=' || fail "the signature has no secure timestamp"
printf '%s\n' "$details" | grep -E '^(Identifier|Authority|TeamIdentifier|Timestamp)='

# Notarized: the zip of the signed binary sent to Apple, the answer awaited; Accepted, or the job fails
ditto -c -k --keepParent "$binary" "$work/nibux.zip"
APPLE_API_KEY_PATH="$work/AuthKey.p8"
printf '%s\n' "$APPLE_API_KEY_P8" > "$APPLE_API_KEY_PATH"
answer=$(xcrun notarytool submit "$work/nibux.zip" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" \
           --issuer "$APPLE_API_ISSUER" --wait --timeout 45m --output-format json) || true
id=$(printf '%s' "$answer" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id",""))' 2>/dev/null || true)
status=$(printf '%s' "$answer" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("status",""))' 2>/dev/null || true)
echo "notarization ${id:-(no id)}: ${status:-(no status)}"
if [ "$status" != "Accepted" ]; then
  [ -n "$id" ] && xcrun notarytool log "$id" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" || true
  fail "notarization is '${status:-no answer}', not Accepted: the binary is not released"
fi
spctl --assess --verbose=2 --type install "$binary" 2>&1 || true     # said in the log; the condition is the notarization above
