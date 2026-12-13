#!/bin/zsh
set -eu
cd "$(dirname "$0")"
if [[ ! -x EARAI.app/Contents/MacOS/earai ]]; then
    printf 'Build EARAI.app first with ./scripts/package.sh\n' >&2
    exit 1
fi
exec /usr/bin/open "$PWD/EARAI.app" --args --lab
