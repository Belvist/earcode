#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != "Darwin" ]]; then echo "Для сборки .app нужна macOS"; exit 1; fi
[[ "$(uname -m)" == arm64 ]] || { echo "Apple Silicon build only" >&2; exit 1; }
npm ci
npm run build
# Keep developer paths out of binaries and resolve the runtime from the installed bundle.
EARAI_PORTABLE=1 RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/builder" cargo build --release --locked -j 3
stage=$(mktemp -d "$PWD/target/pack-XXXXXX")
cleanup() {
  if [[ -n "${stage:-}" && "$stage" == "$PWD"/target/* && -d "$stage/previous.app" && ! -e EARAI.app ]]; then mv "$stage/previous.app" EARAI.app; fi
  if [[ -n "${stage:-}" && "$stage" == "$PWD"/target/* ]]; then rm -rf "$stage"; fi
}
trap cleanup EXIT
contents="$stage/EARAI.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
cp native/Info.plist "$contents/Info.plist"
cp target/release/earai "$contents/MacOS/.earai-new"
mv "$contents/MacOS/.earai-new" "$contents/MacOS/earai"
cp THIRD_PARTY.txt RUST_NOTICES.txt "$contents/Resources/"
cp -R native/{ru,en}.lproj "$contents/Resources/"
pw="$contents/Resources/playwright-core"
mkdir -p "$pw"
cp -R node_modules/playwright-core/{lib,LICENSE,NOTICE,ThirdPartyNotices.txt,index.js,package.json,browsers.json} "$pw/"
icons="$stage/EARAI.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""
        if [[ $scale -eq 2 ]]; then suffix="@2x"; fi
        px=$((size*scale))
        sips -s format png -z "$px" "$px" native/icon.svg --out "$icons/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil --convert icns "$icons" --output "$contents/Resources/EARAI.icns"
plutil -lint "$contents/Info.plist"
bash scripts/runtime.sh "$contents"
sign=(--force --sign -)
jit=()
if [[ -n "${EARAI_SIGN_IDENTITY:-}" ]]; then
  [[ "$EARAI_SIGN_IDENTITY" == "Developer ID Application: "* ]] || exit 1
  sign=(--force --timestamp --options runtime --sign "$EARAI_SIGN_IDENTITY")
  jit=(--entitlements native/runtime.plist)
fi
runtime="$contents/Resources/runtime/Chromium"
for lib in "$runtime"/*.dylib; do codesign "${sign[@]}" "$lib"; done
for exe in "$runtime/chrome-headless-shell" "$contents/Helpers/node"; do
  if [[ -n "${EARAI_SIGN_IDENTITY:-}" ]]; then
    codesign "${sign[@]}" "${jit[@]}" "$exe"
  else
    codesign "${sign[@]}" "$exe"
  fi
  codesign --verify --strict "$exe"
done
codesign "${sign[@]}" "$stage/EARAI.app"
codesign --verify --deep --strict "$stage/EARAI.app"
if [[ -e EARAI.app ]]; then mv EARAI.app "$stage/previous.app"; fi
mv "$stage/EARAI.app" EARAI.app
# Keep exactly one previous build for manual rollback; prune older ones.
old_apps=("$PWD"/EARAI.app.old-*)
if [[ -e ${old_apps[0]:-} ]]; then
  newest_old=$(ls -td "${old_apps[@]}" | head -1)
  for d in "${old_apps[@]}"; do
    if [[ "$d" != "$newest_old" ]]; then rm -rf "$d"; fi
  done
fi
echo "$PWD/EARAI.app"
