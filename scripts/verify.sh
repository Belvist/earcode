#!/bin/bash
# Non-interactive checks, with explicit opt-in for the local model.
set -euo pipefail
cd "$(dirname "$0")/.."
export EARAI_EXE="${EARAI_EXE:-$PWD/EARAI.app/Contents/MacOS/earai}"
app=$(dirname "$(dirname "$(dirname "$EARAI_EXE")")")
[[ -x "$EARAI_EXE" && "$app" == *.app ]] || exit 1
[[ -z "${PYTHONOPTIMIZE:-}" ]] || { echo "Run without PYTHONOPTIMIZE" >&2; exit 1; }
codesign --verify --strict --deep "$app"
bash scripts/check-computer-use-native.sh
cargo fmt --check
cargo test --locked -j 3
cargo clippy --locked --all-targets -j 3 -- -D warnings
npm audit --audit-level=high
if command -v cargo-audit >/dev/null; then
  cargo audit
elif [[ "${EARAI_ALLOW_NO_CARGO_AUDIT:-0}" == 1 ]]; then
  echo "WARNING: cargo-audit not found; skipping cargo audit (EARAI_ALLOW_NO_CARGO_AUDIT=1)" >&2
else
  echo "cargo-audit not found; install cargo-audit or set EARAI_ALLOW_NO_CARGO_AUDIT=1 to skip" >&2
  exit 1
fi
[[ -f tests/clarity.py ]] || { echo "Missing required test file: tests/clarity.py" >&2; exit 1; }
python3 tests/access.py
python3 tests/commits.py
python3 tests/lab.py
python3 tests/preview.py
TEST_LANG=ru CHROMIUM=1 python3 tests/preview.py
for t in release ui layout beta reliability long_tasks steering parallel_chats background browser; do
  python3 "tests/$t.py"
  CHROMIUM=1 python3 "tests/$t.py"
done
python3 tests/devices.py
WK=1 python3 tests/devices.py
python3 tests/autonomy.py
python3 tests/fault_injection.py
python3 tests/security.py
node tests/network.cjs
TEST_LANG=en CHROMIUM=1 python3 tests/autonomy.py
python3 tests/performance.py
python3 tests/scroll.py
CHROMIUM=1 python3 tests/scroll.py
DPR=2 python3 tests/scroll.py
python3 tests/clarity.py
DPR=1 python3 tests/clarity.py
CHROMIUM=1 python3 tests/clarity.py
if [[ "${EARAI_TEST_DEPS:-0}" == 1 ]]; then python3 tests/dependencies.py; fi
if [[ "${EARAI_TEST_QWEN:-0}" == 1 ]]; then
  python3 tests/local_qwen.py
  EARAI_QWEN_AUTO=1 python3 tests/local_qwen.py
  python3 tests/browser_qwen.py
fi
