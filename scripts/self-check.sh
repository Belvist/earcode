#!/bin/bash
# Local self-check for developing EARAI with EARAI itself (and by hand):
# the same gates CI runs, against the release binary instead of the
# packaged app. Usage: ./scripts/self-check.sh [suite ...]
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
if [[ -d node_modules ]]; then
  npm run build
else
  npm ci
  npm run build
fi
if [[ "${EARAI_SKIP_BUILD:-0}" != 1 ]]; then
  cargo build --release --locked -j 3
fi
export EARAI_EXE="${EARAI_EXE:-$PWD/target/release/earai}"
suites=("$@")
if [[ ${#suites[@]} -eq 0 ]]; then
  suites=(commits access devices autonomy fault_injection security reliability long_tasks steering parallel_chats background)
fi
for t in "${suites[@]}"; do
  echo "== tests/$t.py"
  python3 "tests/$t.py"
done
echo "SELF-CHECK PASS"