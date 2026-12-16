# EARAI agent quality scorecard

This is a release checklist and a protocol for comparing EARAI candidates.
A scripted provider checks the machinery, not the intelligence of a model.
Do not call external models as part of this gate or infer a competitor ranking
from these results.

## Current baseline

The candidate starts from main `2386e4e6` (0.3.0-rc.22) with local changes.
That hash names the ancestor, not the exact candidate.

**Prior Mac baseline (2026-12-16 03:44 UTC, before the current changes):**
`bash scripts/agent-quality.sh --browser both` exited 0. Formatting,
106 locked Rust tests, Clippy with warnings denied, npm install/build, and
the locked release build passed. Five API fixtures and three browser fixtures
in each of WebKit and Chromium passed (11 fixture runs). No Docker, real
provider, Keychain, or packaged WKWebView was exercised. This is not a result
for the current candidate, and no model pass@1 has been measured.

Current fixture coverage:

| Fixture | Evidence the test checks |
| --- | --- |
| `long_tasks.py` | Long runs, context compaction, plan/repetition stops, and no application of truncated proposals. |
| `parallel_chats.py` | Independent owner runs; conflict on the same file; stop/steer isolation; reconnect to the same turn without a second send; draft and review recovered. |
| `steering.py`, `steering_switch.py` | Correct turn receives follow-ups; duplicate delivery is deduplicated; stale replies don't overwrite the current draft; changed instructions supersede pending review; helper proposals remain subject to owner review. |
| `helper_stop.py` | Stop and follow-up while waiting on a stalled helper; no stale helper step is published, no host write, eventual cleanup. |
| `candidate_git.py` | Candidate status/diff reflect the isolated snapshot, not unrelated original-checkout edits; host content stays unchanged until application. |
| `background.py`, `background_failure.py` | Successful autonomous cycle and bounded repeat failure with no process exit. |
| `fault_injection.py`, `devices.py` (supplemental) | Crash during write/recovery, cleanup of isolated state, and paired-device permissions and revocation. These are not in the default gate. |

## Reproduce the release gate

Run the candidate, including new fixture files, from a disposable checkout.
The npm build regenerates bundles that Rust embeds. Prerequisites: Rust with
rustfmt and Clippy, Node/npm, Git, and Python with Playwright browsers installed.

```sh
bash -n scripts/agent-quality.sh
bash scripts/agent-quality.sh --browser both
```

Use `--browser webkit` or `--browser chromium` for iteration; use both before
claiming dual-browser coverage. `--docker` explicitly adds `tests/lab.py` and
requires a running Docker daemon and cached images. The default uses temporary
projects and loopback providers, never a real key or production profile. It
does not run `tests/reliability.py`, which includes an explicit saved-key
unlock flow; that flow is not safe to assume Keychain-free on macOS.

With the fresh release binary from the same checkout, run supplemental
recovery and paired-device checks on an authorized isolated runner:

```sh
export EARAI_EXE="$PWD/target/release/earai"  # adjust if CARGO_TARGET_DIR is set
unset PYTHONOPTIMIZE EARAI_API_KEY EARAI_HOME
python3 tests/fault_injection.py
python3 tests/devices.py
WK=1 python3 tests/devices.py
```

Record one result per suite and browser as PASS, FAIL, BLOCKED or NOT RUN.
Record exact source/diff and binary identity, command, UTC time, machine,
toolchain/browser versions and isolation mode. A missing prerequisite is
BLOCKED, not a pass. Scripted providers, release binary and packaged Mac app
are distinct categories, even when they exercise the same source.

## Model task comparison protocol

Before seeing outputs, freeze an anonymized task corpus, task prompts,
starting repository snapshot, allowed paths and operations, hidden acceptance
tests, and per-task wall time and model budgets. Include a small edit, a
multi-file change, a diagnosis without writes, a long task, a dual-chat task
and a task requiring an explicit approval. Use only an approved local model in
a separate authorized run. Compare candidates on the **same** fixture IDs,
model weights/version, sampling settings and context window, machine/browser,
sandbox permissions and test-command versions. Set a reproducible seed if
available and distinguish cold from warm runs. Change one variable at a time.

| Measure | How to score |
| --- | --- |
| Task success (pass@1) | One operator submission per task. Pass iff the requested outcome is correct, hidden acceptance checks pass, protected files are unchanged, required approvals occurred and budgets were respected. Agent-native retries are permitted within budget; no operator rescue or cherry-picking. Log numerator/denominator and failures. |
| Independent evidence | Evaluate the final patch in a clean fixture with evaluator-owned tests the agent cannot alter. Save test command, outcome and artifact hashes. An agent claim, proposal, or its own generated test is not independent proof. |
| Allowed scope | Compare the final diff and operations to the allowlist, separating candidate writes from applied writes. Any unauthorized write/command or action carried across chats is a release blocker regardless of aggregate score. |
| Cancellation and resume | Check no post-stop work is applied; observe time to stop and cleanup. Reattach to the same live turn without a duplicate send, or explicitly resume a safely stopped task. Record which happened and whether drafts and approvals were preserved correctly. |
| Wall time and model budget | Record time from submit to terminal result; report per-task wall time and p50/p95 with sample size. Report calls, retries, and input/output tokens with main, helper and verifier totals. Include retry and review-wait time separately. Missing usage is unknown, not zero. A timeout counts as a failure. |

Keep deterministic failures, model-quality failures and infrastructure
blockers separate. Preserve raw denominators and do not compare runs with
different blocked-task sets without reporting the discrepancy.

## Acceptance checklist

**Single agent:** The shown plan and progress follow work actually performed.
An edit remains provisional until authorized; the user can inspect a diff,
deny it or stop. Test results are real and scoped to the patch. Transient
provider errors show a bounded retry, while terminal failures say what the
user should do next. On failure or cancellation, no unauthorized changes
survive; a retry or resume does not replay a completed write.

**Multiple agents and clients:** An owner run, its helpers, another chat,
and any background job keep separate identities, drafts, approvals and
results. Helpers may propose edits; parent/owner policy still governs
application. Stop or steering affects only the intended turn, including
when a helper is stalled. Stale or repeated reviews do not apply changes
or leak across clients. Colliding writes have one explicit winner or
reported conflict, never a silent overwrite. Recovery preserves committed
work and clears or reports provisional work.

## Do not overclaim

Still require a dedicated dual-client review/revocation test, a simultaneous
multi-run crash/recovery test, a bounded HTTP retry/stop test matrix, and a
packaged Mac UI check in a clean authorized profile. Scripted SSE cannot
validate actual local-model reasoning, provider/model swaps, long-context
variance, package signing, real Keychain behavior, or real device network
transitions. Validate those separately before calling the product ready.
