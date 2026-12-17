#!/bin/bash
# Export the tested bundle. No uploads, credentials or model calls.
set -euo pipefail
cd "$(dirname "$0")/.."
app="$PWD/EARAI.app"
codesign --verify --deep --strict "$app"
version=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
[[ -n "$version" && "${version%%-*}" == "$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist")" ]]
mkdir -p target dist
stage=$(mktemp -d "$PWD/target/export-XXXXXX")
trap 'if [[ -n "${stage:-}" && "$stage" == "$PWD"/target/* ]]; then rm -rf "$stage"; fi' EXIT
disk="$stage/image"
mkdir "$disk"
# The installable image uses the product name. Established updater versions
# still require EARAI.app as the ZIP root, and keep the existing install path.
ditto "$app" "$disk/EarCode.app"
ln -s /Applications "$disk/Applications"
cp README.md README.en.md LAB.md RELEASE.md "$disk/"
mkdir -p "$disk/docs"
cp docs/RC7.md docs/RC12.md docs/RC15.md docs/RC19.md docs/WORKSPACE.md docs/agent-soak.md docs/RC23.md docs/CONTEXT.md "$disk/docs/"
dmg="EARAI-$version-macOS-arm64-local.dmg"
binary=EARAI-macOS-arm64-local.zip
source=EARAI-source.zip
hdiutil create -quiet -volname EarCode -srcfolder "$disk" -format UDZO -o "$stage/$dmg"
hdiutil verify -quiet "$stage/$dmg"
ditto -c -k --sequesterRsrc --keepParent "$app" "$stage/$binary"
# Only reproducible sources and manuals. Never export profiles, caches, Git or recordings.
COPYFILE_DISABLE=1 /usr/bin/zip -X -q -r "$stage/$source" Cargo.toml Cargo.lock build.rs package.json package-lock.json .gitignore \
    README.md README.en.md RELEASE.md LAB.md SECURITY_MATRIX.md docs EARAI-Lab.command EARAI-Preview.command THIRD_PARTY.txt RUST_NOTICES.txt src ui native scripts tests \
    promo/flight/{README,STORYLINES,SPEC,REVIEW}.md promo/flight/{index.html,capture.py,score.py,render.py,motion.js} \
    promo/flight/assets/{request,work,patch,fixed,lab,failing,passing}.png \
    -x '*.DS_Store' '*/__pycache__/*' '*.pyc' '*.log' '*/.env*'
for name in "$binary" "$source"; do unzip -tq "$stage/$name"; done
ditto -x -k "$stage/$binary" "$stage/unpacked"
codesign --verify --deep --strict "$stage/unpacked/EARAI.app"
cmp "$stage/unpacked/EARAI.app/Contents/MacOS/earai" "$app/Contents/MacOS/earai"
for name in "$dmg" "$binary" "$source"; do mv "$stage/$name" "dist/$name"; done
files=("dist/$dmg" "dist/$binary" "dist/$source")
for f in dist/EARAI-"$version"-linux-*.tar.gz; do if [[ -f "$f" ]]; then files+=("$f"); fi; done
if [[ -f promo/flight/EARAI-12A.mp4 ]]; then cp promo/flight/EARAI-12A.mp4 dist/; files+=("dist/EARAI-12A.mp4"); fi
(
  cd dist
  artifacts=()
  for f in "${files[@]}"; do artifacts+=("${f##*/}"); done
  shasum -a 256 "${artifacts[@]}" >SHA256SUMS
  shasum -a 256 -c SHA256SUMS
)
