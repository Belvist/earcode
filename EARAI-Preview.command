#!/bin/zsh
set -eu
cd "$(dirname "$0")"
app="$PWD/EARAI.app"
profile="$HOME/Library/Application Support/EARAI Preview 2"
if [[ ! -x "$app/Contents/MacOS/earai" ]]; then
    printf 'Build EARAI.app first with ./scripts/package.sh\n' >&2
    exit 1
fi
# Reopen this preview if already running. Never send a signal to older sessions.
if [[ -f "$profile/.session.lock" ]]; then
    for pid in $(/usr/sbin/lsof -t "$profile/.session.lock" 2>/dev/null || true); do
        if [[ "$(/bin/ps -p "$pid" -o comm=)" == "$app/Contents/MacOS/earai" ]]; then
            /usr/bin/osascript -l JavaScript -e "ObjC.import('AppKit'); $.NSRunningApplication.runningApplicationWithProcessIdentifier($pid).activateWithOptions(3)" >/dev/null
            exit 0
        fi
    done
fi
exec /usr/bin/open -n --env "EARAI_HOME=$profile" "$app" --args --lab
