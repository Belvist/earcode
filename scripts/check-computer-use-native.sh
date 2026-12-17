#!/bin/bash
# Read-only regression for native snapshot ownership. No windows or permissions.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin ]]; then
  echo 'Computer Use snapshot check requires macOS' >&2
  exit 1
fi
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
xcrun clang -fobjc-arc -O2 -Wall -Werror -framework AppKit -framework ApplicationServices \
  tests/computer_snapshot_lifetime.m -o "$tmp/check"
"$tmp/check"
xcrun clang -fobjc-arc -O2 -Wall -Werror -framework AppKit -framework ApplicationServices \
  tests/computer_window.m -o "$tmp/window"
"$tmp/window"
