#!/usr/bin/env bash
# Agent release gate for a disposable checkout of the candidate under review.
set -euo pipefail

usage() {
  cat <<'HELP'
Usage: bash scripts/agent-quality.sh [--browser webkit|chromium|both]
                                   [--embedded-browser] [--docker]

Runs locked Rust tests and builds, the npm UI build, and local agent fixtures.
Requires cargo/rustfmt/clippy, Node/npm, Python with Playwright and the
selected browser(s), and Git. Install browsers with:
  python3 -m playwright install webkit chromium
Run in a disposable checkout: npm ci/build replaces node_modules and generated
UI bundles. The fixture suite uses temporary projects and loopback providers;
it does not use a production profile, real credentials, or Keychain.

--browser defaults to webkit. both repeats only the browser fixtures.
--embedded-browser adds real browser-pane navigation and scope fixtures.
           Requires a working Chromium/Chrome for EARAI's Node worker
           (system Chrome on Mac or Chromium installed for playwright-core).
           This is separate from the outer Python Playwright browser.
--docker (or EARAI_DOCKER_TESTS=1) adds the Lab and review-cancel fixtures.
           Docker must already be running and the python:3.12-slim,
           node:22-alpine and rust:1-slim images present. No images are pulled.

Optional local load, after building the same candidate:
  EARAI_EXE="$PWD/target/release/earai" python3 tests/agent_load.py --waves 8 --hold-seconds 10 --outage
  EARAI_EXE="$PWD/target/release/earai" python3 tests/browser_navigation_load.py --waves 8
The browser load also needs the embedded browser prerequisites.
For a pre-release wall-clock soak, see docs/agent-soak.md.
HELP
}

die() { printf 'agent-quality: %s\n' "$*" >&2; exit 1; }
browser=webkit
docker_lab=0
embedded_browser=0
if [[ "${EARAI_DOCKER_TESTS:-0}" == 1 ]]; then docker_lab=1; fi
while (( $# )); do
  case "$1" in
    --browser)
      (( $# >= 2 )) || die 'missing value for --browser'
      browser=$2
      shift 2
      ;;
    --docker) docker_lab=1; shift ;;
    --embedded-browser) embedded_browser=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done
case "$browser" in
  webkit) browsers=(webkit) ;;
  chromium) browsers=(chromium) ;;
  both) browsers=(webkit chromium) ;;
  *) die "unsupported browser: $browser" ;;
esac

cd "$(dirname "$0")/.."
for tool in git cargo node npm python3; do
  command -v "$tool" >/dev/null || die "missing prerequisite: $tool"
done
cargo fmt --version >/dev/null || die 'install the Rust rustfmt component'
cargo clippy --version >/dev/null || die 'install the Rust clippy component'

api_suites=(
  long_tasks team_coordination candidate_git background helper_stop helper_result
  background_failure legacy_resume_followups filtered_provider_finish steer_recovery resume_intent verifier_scope
  provider_context agent_acceptance_benchmark
  agent_timing settings_persistence run_multi_view preference_proposal
  trailing_tool_format resume_after_rollback project_switch
)
if [[ $(uname -s) == Darwin ]]; then
  api_suites+=(service_restart)
fi
browser_suites=(parallel_chats steering steering_switch review_switch show_file_switch lab_modal_scope settings_model_race settings_layout inbox_two_views manual_resume_draft prompt_draft_guard)
docker_suites=(lab review_lab_stop)
if (( embedded_browser )); then
  api_suites+=(browser_scope)
  if (( docker_lab )); then docker_suites+=(runtime_contract); fi
  browser_suites+=(browser_navigation_status browser_ui_scope)
fi
suites=("${api_suites[@]}" "${browser_suites[@]}")
if (( docker_lab )); then
  command -v docker >/dev/null || die 'Docker is required with --docker'
  docker info >/dev/null || die 'start Docker first'
  for image in python:3.12-slim node:22-alpine rust:1-slim; do
    docker image inspect "$image" >/dev/null || die "missing Docker image: $image"
  done
  suites+=("${docker_suites[@]}")
fi
for suite in "${suites[@]}"; do
  [[ -f tests/$suite.py ]] || die "required fixture missing: tests/$suite.py"
done

unset PYTHONOPTIMIZE EARAI_API_KEY EARAI_HOME EARAI_EXE EARAI_TEST_KEYRING
unset EARAI_TEST_QWEN EARAI_QWEN_AUTO FIREFOX WK CHROMIUM
export PYTHONDONTWRITEBYTECODE=1
python3 - "${browsers[@]}" <<'PY' || die 'install and verify the requested Playwright browsers (see --help)'
import sys
from playwright.sync_api import sync_playwright
with sync_playwright() as playwright:
    for name in sys.argv[1:]:
        browser = getattr(playwright, name).launch()
        browser.close()
PY

cargo fmt --check
npm ci
npm run build
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
# Build after npm: Rust embeds the generated JS bundles.
# Use the same target path for compilation and fixture execution.
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
cargo build --locked --release --target-dir "$target_dir"
export EARAI_EXE="$target_dir/release/earai"
[[ -x "$EARAI_EXE" ]] || die "build did not produce $EARAI_EXE"
# Some fixtures put disposable workspaces here, even with CARGO_TARGET_DIR set.
mkdir -p target

for suite in "${api_suites[@]}"; do
  printf '\n== tests/%s.py\n' "$suite"
  if [[ "$suite" == project_switch ]]; then
    EARAI_PROJECT_SWITCH_BROWSER="$embedded_browser" python3 "tests/$suite.py"
  else
    python3 "tests/$suite.py"
  fi
done
for engine in "${browsers[@]}"; do
  if [[ "$engine" == chromium ]]; then export CHROMIUM=1; else unset CHROMIUM; fi
  for suite in "${browser_suites[@]}"; do
    printf '\n== tests/%s.py (%s)\n' "$suite" "$engine"
    python3 "tests/$suite.py"
  done
done
unset CHROMIUM
if (( docker_lab )); then
  for suite in "${docker_suites[@]}"; do
    printf '\n== tests/%s.py (Docker)\n' "$suite"
    EARAI_DOCKER_TESTS=1 python3 "tests/$suite.py"
  done
fi
printf '\nAgent quality gate passed.\n'
if (( ! embedded_browser )); then
  printf 'Not run: real browser-pane scope/navigation (--embedded-browser).\n'
fi
