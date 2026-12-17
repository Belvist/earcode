#!/bin/bash
# Smoke-test a read-only mount and always eject it, even on failure.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ -f "${1:-}" && "$1" == *.dmg ]] || exit 2
mkdir -p target
mount=$(mktemp -d "$PWD/target/image-test-XXXXXX")
mounted=0
cleanup() {
  if [[ "$mounted" == 1 ]]; then hdiutil detach -quiet "$mount"; fi
  rmdir "$mount"
}
trap cleanup EXIT
hdiutil verify -quiet "$1"
hdiutil attach -nobrowse -readonly -quiet -mountpoint "$mount" "$1"
mounted=1
[[ "$(readlink "$mount/Applications")" == /Applications ]]
codesign --verify --strict --deep "$mount/EarCode.app"
export EARAI_EXE="$mount/EarCode.app/Contents/MacOS/earai"
cmp EARAI.app/Contents/MacOS/earai "$EARAI_EXE"
cmp EARAI.app/Contents/Info.plist "$mount/EarCode.app/Contents/Info.plist"
python3 tests/release.py
