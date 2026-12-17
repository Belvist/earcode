#!/bin/bash
# Manual developer operation. This is the only script that submits a binary to Apple.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "${1:-}" != "--submit-to-apple" || -z "${EARAI_NOTARY_PROFILE:-}" || -z "${EARAI_SIGN_IDENTITY:-}" ]]; then
  echo 'Requires --submit-to-apple, EARAI_SIGN_IDENTITY and EARAI_NOTARY_PROFILE.' >&2
  exit 2
fi
[[ "$EARAI_SIGN_IDENTITY" == "Developer ID Application: "* ]] || exit 2
[[ -z "${EARAI_EXE:-}" ]] || { echo 'Unset EARAI_EXE to verify the app being submitted.' >&2; exit 2; }
require_identity() {
  codesign --verify --deep --strict "$1"
  codesign -dv --verbose=4 "$1" 2>&1 | grep -Fx "Authority=$EARAI_SIGN_IDENTITY"
}
require_identity EARAI.app
require_identity EARAI.app/Contents/Helpers/node
require_identity EARAI.app/Contents/Resources/runtime/Chromium/chrome-headless-shell
version=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
[[ -n "$version" ]]
mkdir -p target dist
dest="dist/EARAI-$version-macOS-arm64.dmg"
[[ ! -e "$dest" ]] || { echo "Already exists: $dest" >&2; exit 1; }
stage=$(mktemp -d "$PWD/target/notary-XXXXXX")
trap 'if [[ -n "${stage:-}" && "$stage" == "$PWD"/target/* ]]; then rm -rf "$stage"; fi' EXIT
mkdir "$stage/image"
app="$stage/image/EarCode.app"
ditto EARAI.app "$app"
EARAI_EXE="$app/Contents/MacOS/earai" ./scripts/verify.sh
require_identity "$app"
ditto -c -k --sequesterRsrc --keepParent "$app" "$stage/app.zip"
submit() {
  xcrun notarytool submit "$1" --keychain-profile "$EARAI_NOTARY_PROFILE" --wait
  xcrun stapler staple "$2"
  xcrun stapler validate "$2"
}
submit "$stage/app.zip" "$app"
spctl --assess --type execute --verbose=2 "$app"
ln -s /Applications "$stage/image/Applications"
dmg="$stage/EARAI.dmg"
hdiutil create -quiet -volname EarCode -srcfolder "$stage/image" -format UDZO -o "$dmg"
codesign --timestamp --sign "$EARAI_SIGN_IDENTITY" "$dmg"
submit "$dmg" "$dmg"
hdiutil verify -quiet "$dmg"
spctl --assess --type open --context context:primary-signature -v "$dmg"
mv "$dmg" "$dest"
shasum -a 256 "$dest" > "$dest.sha256"
