# EARAI · M2.1 acceptance record

The starting revision was [c50f452](https://github.com/Belvist/earcode/commit/c50f4528c2402ea44b538dcc98d2c0436aec28c8d12d98b8823a148ed8bd137d).
This is an engineering record. See the [control matrix](SECURITY_MATRIX.md)
and [threat model](THREAT_MODEL.md) for coverage and residual risks.

## M1 follow-up

- **P0-01 and P1-01**. Two tests failed on the starting code. Retrying an orphan changed user content from `two` to `one`. Recovery of an empty applying journal left `outcome` unset. Both tests now require `rolled_back` and cleared undo entries. A metadata-only journal contains zero filesystem changes. Startup persists this intent before removing orphan directories. The process suite exits again at `recovery-metadata` and requires convergence on the next launch.
- **P1-02**. Persisted outcomes distinguish `completed`, `failed`, `declined`, `verification_rejected`, `verification_unavailable`, `verification_incomplete` and `conflict`. `partial` means a rollback could not restore every entry. `recovery_required` means a commit marker became visible despite a sync error. Recovery may resolve these to `rolled_back` or `completed` after replay.
- **P1-03**. Each applied edit updates a cumulative change digest using the initial and final bytes per path. Each subsequent edit invalidates the prior verdict. The supervisor receipt and reviewer step identify their change. The final gate compares the applicable evidence and the byte vector used by the writer. Journal integrity covers a different object, the currently persisted WAL prefix or remaining suffix. Digests provide identity and corruption detection only.
- **P2-01**. A read-back does not prove durable storage. Process crashes, an external kill and repeated recovery are tested. The sync error test forces an error after renaming the commit marker and checks that recovery retains the accepted bytes. Power cuts, media failure and hardware write caches are outside this evidence. Preserve an unreadable journal for operator review. A pre-upgrade untyped undo journal cannot in general distinguish a legacy live edit from an orphan shadow retry. Keep a separate backup when upgrading projects with interrupted older turns.

## Evidence and limits

- `cargo test --locked` on branch `m21/trust-controls`: 78 passed, 0 failed (observed for SECURITY_MATRIX.md; clippy/fmt/Python/Node gates were not run there — see its test-matrix summary).
- Run `./scripts/self-check.sh` on an installed local toolchain. Run `./scripts/package.sh` and `./scripts/verify.sh` for the bundled macOS application. Run `node tests/network.cjs` with Playwright Chromium installed. Tests use disposable directories and loopback fixtures.
- `tests/security.py` verifies persisted outcomes through the owner API. It checks unchanged contents after denied actions and after an unrelated passing suite. `tests/network.cjs` counts requests to its local fixture, including after access revocation. A self-signed TLS fixture checks that Chromium sends the original server name and rejects the certificate before any HTTP request.
- `src/model/secret_cases.json` is synthetic. The positive label means outbound transmission must be denied, including ambiguous credentials. No real keys or user files are required. Run `cargo test --locked secret_corpus -- --nocapture`. Of 37 cases, 21 were denied and 16 were allowed, with zero misclassifications. Precision and recall were both 100% on these examples only.
- A release-mode Rust test process on Apple Silicon scanned 1,000,000 bytes of repeated ASCII source in a median of 6.22 ms across five fresh processes. The maximum resident size reported by `/usr/bin/time -l` was 11,223,040 bytes for the entire test process. This includes the fixture, runtime and allocator. It does not isolate the scanner's allocations.
- **M2 trust controls are merged on `m21/trust-controls`; broader M2 items remain open**. The only independent test oracle in this revision checks integer examples for simple Python functions. Node, Rust and more complex Python suites report observations. Broader independent coverage, OS network confinement, live public TLS/WSS compatibility and external review remain outstanding.

## Earlier audit items


| ID | Finding | Disposition |
|----|---------|-------------|
| A1 | Autonomous agent writes are not atomic: a task that fails midway leaves earlier files changed | FIXED for autonomous mode: every applied change of the turn is journaled in `chat.undo` (`applied` list in `src/agent.rs`); on any turn error or declined action — including Stop/disconnect, handled in `run()` outside the generate future — the whole turn rolls back in reverse order (CAS-checked; files changed underneath are left alone and the turn error notes a partial rollback). A persistent journal (atomic rename via temp file, committed marker) is written as autonomous changes apply and recovered at the next run after a crash; the residual apply→journal window is microseconds (a crash between an in-process apply and its journal write), and intermediate changes are visible only inside the shadow copy until the changeset commits to the original on Completed. Autonomous turns now execute in an isolated shadow copy (project.data/worktrees/<chat>-<turn>); the changeset is applied to the original only on Completed under the write-ahead journal, and TaskOutcome is persisted on the turn. Real process-kill fault injection lives in tests/fault_injection.py. Journal errors propagate instead of being swallowed: journal-write failures during apply roll back already-applied entries and surface as errors instead of proceeding unjournaled. Recovery (`agent::recover_transactions`) runs at startup, on project open, and at run start. Commit order in `run()` is: rewrite the journal with `committed=true`, save the chat, then delete the journal (`journal_committed` gate; a failed committed-marker write rolls the turn back instead; autonomous+private is hard-blocked in run(), so no journal is ever needed there). Interactive mode keeps per-step approval + per-step undo by design; browser side effects are not journaled. Shadow deletions are not in the changeset (no delete tool exists today); if one is added, the changeset must union base paths. Test: `rollback_turn_restores_applied_changes`. |
| A2 | Untrusted Lab summaries | Protected writes require a matching external observation. Scope is limited to simple Python cases. |
| A3 | Chromium resolved a checked name a second time | Numeric connections through an authenticated local proxy. No OS-level firewall claim. |
| A4 | Agent capped at 14 iterations | FIXED: `Settings.step_limit` (default 14, range 6–40, 0 in old prefs normalizes to 14), exposed in Settings → Generation. Repairs/verifier gates scale with the limit. Existing guards (repeated-action, repeated-read) still stop loops. |
| A5 | Tool data and user instructions | Engine-generated call IDs, typed permissions, separate JSON data fields and checks at dispatch. The compatibility transport uses the user role. |
| A6 | Verifier coverage | Approvals now bind to the cumulative changeset. Review still uses clipped diffs. |
| A7 | Single global `busy` lock serializes agent + bridge | ACCEPTED for now: one local model server serializes generation anyway; the lock prevents interleaved turns corrupting shared chat state. A scheduler with per-model queues is roadmap work. |
| A8 | Unbounded event channels | PARTIAL: agent events use a bounded(512) channel; telemetry events drop under backpressure, while critical events (begin/review/end) deliver asynchronously with a 10s timeout — on timeout an undeliverable critical event declines the action (e.g. a review) instead of hanging. Bridge SSE stays unbounded but is inherently capped by the 1 MiB decoder text cap and max_tokens (bounded channels would silently corrupt streamed completions). Stream seq numbers expose telemetry gaps to the client, which resyncs from the authoritative server snapshot (the end event / chat fetch) instead of trusting a gappy stream. |
| A9 | CI coverage | The suites job includes browser policy and security regressions. Paid services and physical devices are outside CI. |
| A10 | `main` unprotected | FIXED via GitHub branch protection (required rust/web/suites checks, strict, no force-push/deletions; admins not enforced, so the owner's own direct pushes still work). |
| A11 | Verifier false lessons / recall skew | FIXED: lessons pair only same kind+title error→ok; ranking bonus is a tiebreak, not added score. |
| A12 | Floating CI/toolchain versions | PARTIAL: Docker base images are the lab runtimes by design (pulled by tag); GitHub actions float within majors. Reproducibility for the *product* images is via `scripts/chromium.sha256` + checksum-enforced downloads in `runtime.sh`. |

## 2026-12-15 stabilization (rc.5)

- LAN/private provider endpoints survive Settings validation; preferences load salvages the profile instead of a full reset. Saved providers (endpoint+model) persist in the profile preferences (0600), outside the app bundle.
- Reasoning effort select (off/low/medium/high/xhigh/max): OpenRouter reasoning object, OpenAI reasoning_effort for reasoning models, local Qwen budget unchanged.
- Autonomous mode works with a confirmed cloud endpoint (shadow workspace, verifier gate and undo unchanged; browser click/fill/select still ask).
- Settings model list auto-loads on open and on address change, so model search works without pressing Test.
- delegate subagent tool: independent read/search-only subagent in its own context, bounded steps; snapshot also sends cloudConfirmed.
- Verified locally: cargo test 78/78, clippy -D warnings, fmt, npm build, python suites (fault_injection/autonomy incl. delegate scenario/lab/preview/ui/beta/access/devices/security/commits) and network.cjs.

## 2026-12-15 rc.13: unbounded agent budget

- Agent mode no longer honors a user step limit: work continues until the plan/task completes, bounded by a 1000-pass safety ceiling plus action-window and error-streak guards against loops. Settings no longer exposes a step limit (persisted value kept for compatibility; plan/chat unchanged). Verified locally: cargo test, clippy/fmt, npm build, long_tasks/autonomy/ui/beta suites.

## 2026-12-15 rc.14: git isolation, early-finish nudge

- Agent git tool disables fsmonitor/external diff/textconv/pager/credential helpers and filters diff/status to workspace-visible paths, with a negative autonomy test (evil textconv/external drivers must not execute).
- Agent mode nudges once when the model tries to finish without inspecting anything.
- Verified locally: cargo test, clippy/fmt, autonomy suite. Parallel delegation, persistent task engine and code intelligence remain roadmap items (M3).

## 2026-12-15 rc.15

- [Running tasks and provider access](RC15.md) covers the owner-only instruction inbox, explicit key unlock and independent helper jobs.
- A new instruction can supersede an unexecuted proposal. Stop never auto-sends a draft. Interrupted inferences are retried before a tool is dispatched.
- Tests exercise real file changes in disposable projects with a scripted model, including overlapping helpers, independent edit validation, approval withdrawal and undo.
- Browser rendering uses the active stream and cropped frames on narrow displays. Host file presentation is restricted to approved editor and Finder requests.

## 2026-12-15 rc.16: settings autosave

- Settings persist automatically (600ms debounce) on any change; the modal button now reads Done and only flushes + closes. API key commits only on field blur/change to avoid saving partial keys, language switches still reload, and a small status line reports Saving/Saved/errors. Verified locally: cargo test, clippy/fmt, npm build, ui (incl. autosave persistence)/autonomy/beta suites.

## 2026-12-15 rc.17: developer helpers execute in disposable shadows

- The implementation helper now edits and tests inside its own disposable project copy (offline Lab runs) and returns the applied diff with test evidence; the main agent reviews and applies through the normal approval/lab path. Helper shadows are always cleaned up. Verified locally: cargo test, clippy/fmt, npm build, autonomy (incl. implementation-helper scenario)/steering/long_tasks/ui suites.

## 2026-12-15 rc.17 follow-up: large-project shadows

- Shadow creation no longer fails on big projects: index/shadow limits raised (50000 files / 16 GiB with actionable messages), generated trees (Library/, Temp/, Logs/, obj/, bin/, node_modules/, target/, .next/, DerivedData/, Pods/, .gradle/, __pycache__/, venvs, root build/dist) are skipped even without .gitignore, and files stream-copy in chunks instead of whole-file buffers.

## 2026-12-15 rc.18: auto-resume and lazy browser

- Interrupted agent turns (outcomeless at shutdown) resume automatically after relaunch when auto_resume is on (default on, Settings toggle): original prompt, owner follow-ups and last steps are carried into the resumed turn; autonomous mode is restored only with a confirmed endpoint.
- Agent-mode turns now always carry the shared browser driver, so the model can open the browser itself; without a UI-authorized web scope its actions still require owner approval.
- Verified locally: cargo test, clippy/fmt, npm build, autonomy (incl. lazy-browser approval scenario)/beta/reliability/steering suites.

## 2026-12-15 rc.19: background continuity

- A background cycle (Settings → Security, off by default in new profiles) wakes when the owner has been idle and no turn is running: interrupted turns resume first, otherwise one bounded self-check/improvement turn runs in its own chat. Three consecutive failures disable it automatically. Env overrides: EARAI_BG_IDLE_SECS / EARAI_BG_INTERVAL_SECS. Verified locally: cargo test, clippy/fmt, npm build, background/autonomy/reliability/steering/long_tasks/ui/beta suites.

## 2026-12-16 rc.20: agent stall hardening

- Error-streak stop raised 4→10 (legitimate debugging tries fail often); repeated-action window still catches true loops.
- Loopback model servers get a long connect-retry budget (8 attempts, backed-off delays up to 257 seconds of backoff in total) instead of dying on first connection refusal while the local server restarts.
- After 12 successful inspection steps, explicit requests to modify files get a scope reminder. A follow-up resets the counter. Read-only investigations receive no prompt to edit.
- Incomplete turns are written to logs/app.log. Verified locally: cargo test, clippy/fmt, autonomy (incl. error-streak scenario)/beta/long_tasks/steering/reliability suites.

## 2026-12-16 rc.21: engine service, cloud verifiers, visual UI check

- Engine can run as a separate --worker process rendezvousing over a profile-local Unix socket (0600, 0700 profile enforced); the GUI connects to it so closing the window no longer kills running tasks. --background launches the worker detached, --stop-service shuts it down.
- Independent verifiers (team reviewers) now also run for cloud providers when the owner enables them; consultations remain local-only.
- Agent instructions require visual verification for UI changes (open result in browser, check target sizes, fix what is seen).
- Tag-triggered release workflow publishes multi-platform builds (see .github/workflows/release.yml).
- Verified locally: cargo test 100/100, clippy/fmt clean, autocomplete/autonomy/background/beta/reliability suites pass.

## 2026-12-16 rc.21 follow-up: context follows provider, salvage sanitation, autosave layout

- context_limit now follows the provider-reported window automatically (status op, clamp + max_tokens guard) unless the user edited it manually (context_auto).
- Preferences salvage sanitizes individual out-of-range fields instead of resetting the whole profile; remember-key defaults on for new providers.
- Autosave status line moved out of the settings flex row (it broke the layout).

## 2026-12-16 rc.22: no error-count stops

- Removed the consecutive-error stop entirely: legitimate debugging produces error streaks; true loops are still bounded by the repeated-action window, identical-answer guard, plan gates and the 1000-pass ceiling.
- workspace::read errors for missing files now suggest similar existing paths, so the model self-corrects instead of repeating guesses.
- Failed runs are written to logs/app.log. Verified locally: cargo test, clippy/fmt, npm build, autonomy (error-recovery scenario)/beta/long_tasks/steering suites.
