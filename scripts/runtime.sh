#!/bin/bash
# Called by package.sh from the repository root. Copy only files in the manifest.
set -euo pipefail
contents=$1
assets="$PWD/target/rc-assets"
mkdir -p "$assets" "$contents/Helpers" "$contents/Resources/runtime/Chromium"
node_ver=v24.24.0
node_dir="node-$node_ver-darwin-arm64"
if [[ ! -f "$assets/node.tgz" ]]; then
  curl -fsSL --retry 2 --proto '=https' "https://nodejs.org/dist/$node_ver/$node_dir.tar.gz" -o "$assets/node.tgz.part"
  mv "$assets/node.tgz.part" "$assets/node.tgz"
fi
(cd "$assets" && echo 'a729e07b7a04780eaf657544ab0a6d6c25a64a06f835cbc4caf50d9fe4126e14  node.tgz' | shasum -a 256 -c -)
tar -xzf "$assets/node.tgz" -C "$contents/Helpers" --strip-components 2 "$node_dir/bin/node"
tar -xOf "$assets/node.tgz" "$node_dir/LICENSE" > "$contents/Resources/LICENSE.node"
export PLAYWRIGHT_BROWSERS_PATH="$assets/pw"
shell="$assets/pw/chromium_headless_shell-1259/chrome-headless-shell-mac-arm64"
if [[ ! -x "$shell/chrome-headless-shell" ]]; then
  "$contents/Helpers/node" node_modules/playwright-core/cli.js install chromium --only-shell
fi
dest="$contents/Resources/runtime/Chromium"
while read -r hash file; do
  mkdir -p "$dest/$(dirname "$file")"
  cp "$shell/$file" "$dest/$file"
done < scripts/chromium.sha256
manifest="$PWD/scripts/chromium.sha256"
(cd "$dest" && shasum -a 256 -c "$manifest")
