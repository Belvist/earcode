# Engine v2 plan (M1)

Status: proposal. Refactors only — no behavior change is accepted
unless a phase says so. Line numbers drift during the parallel
agent.rs work; symbols below are the stable anchors.

## Invariants and current status

Numbering (I1–I10) as used in the M1 brief; mechanisms are today's code.

| ID | Invariant | Current mechanism | Status |
|----|-----------|-------------------|--------|
| I1 | Server chat snapshot is authoritative; client resyncs from it, seq gaps are telemetry only | `begin`/`end` events carry id/full chat (`src/agent.rs` `run`); NDJSON `seq` via `with_seq`; UI resyncs on `!finished` and, since this change, in the `catch` block too (`ui/app.js` send flow) | met |
| I2 | Autonomous turn is atomic: all-or-nothing across file writes | Journal `txn-{chat}-{turn}.json` (`write_journal`, temp+sync+rename) written as changes apply; `rollback_turn` (reverse, CAS-checked) in `run()` outside the generate future; commit = mark `committed=true`, save chat, delete journal | partial: crash between an apply and its journal write is unrecoverable by design; browser side effects are not journaled |
| I3 | Decline/error/stop rolls the autonomous turn back even when the generate future is dropped | `tokio::select!` in `run()` (stop / tx closed / heartbeat / generate) with rollback after it; declined step returns `TaskOutcome::Declined` | met |
| I4 | Only authentic tool calls execute: line-start/trailing single JSON object, or native `tool_calls` assembled by `Decoder`; truncated calls never execute | `tool_request` parsing, `src/model.rs` `Decoder` (tests `decoder_tool_calls_*`) | met |
| I5 | Model egress allowlist: loopback HTTP or the three cloud HTTPS hosts; redirects/proxy off | `Settings::check` in `src/model.rs` | met |
| I6 | Owner API is loopback + `x-earai` token + exact Host/Origin; paired devices get a per-op allowlist, no terminal/open/settings for edit devices, lab-required and existing-test protections apply | `src/main.rs` surface auth, `src/devices.rs`, `quality::agent_check` | met |
| I7 | Autonomous browser actions: read/find/scroll/hover may auto-run on an owner-opened origin; click/fill/select always ask | `browser_auto_ok` in `src/agent.rs`; numeric-destination egress proxy in `src/browser.cjs` | partial: application-level enforcement only, no OS firewall guarantee (AUDIT A3) |
| I8 | Lab evidence is recomputed and fails closed; forged/partial summaries never verify | `lab::verified()` suite consistency + injected harness (ids/sha) + `lab::may_apply()` with the supervisor oracle and receipt (`src/lab.rs`, `src/lab/supervisor.rs`) | partial: oracle covers simple Python integer examples only (AUDIT A2) |
| I9 | Typed verifier verdict gates commit when the verifier runs (agent mode, wrote, local, team>0, budget allows): only Approved commits; an outcome-deciding non-Approved verdict marks the turn error and rolls the autonomous turn back (a later declined step supersedes it); otherwise no verdict gate applies; rounds bounded | `Verdict`/`TaskOutcome` in `src/agent.rs` (`rounds < 2`, `pass + 2 < step_limit`) | partial: summary+diffs only, local/team-gated (AUDIT A6) |
| I10 | Event/memory growth is bounded; dropping telemetry never corrupts state | Agent channel `bounded(512)`, telemetry dropped, critical events 10s backpressure (`emit_critical`); bridge SSE stays unbounded but capped by the Decoder text cap (1,000,000) and `max_tokens` | partial: bridge unbounded by design (AUDIT A8); single global `busy` lock accepted (A7) |

Nothing is fully open; the partials above are the work list, not
new promises. AUDIT.md rows A1/A2/A6/A8 carry the residual wording.

## Milestone status notes (M1)

- M1.2 shadow workspace + WAL commit phase: implemented in
  `src/transaction.rs` as `create_shadow` (prepare_shadow in the
  brief) / `apply_changeset` (commit_shadow in the brief) /
  `recover_transactions`. Autonomous execution runs in the isolated
  shadow copy; the changeset reaches the original only on Completed.
- M1.3 durable protocol: implemented for the commit phase
  (write-ahead journal before each apply, atomic rename,
  committed-marker ordering, recovery at startup/open/turn start).
  The execution phase is shadow-isolated instead of WAL journaled:
  the original project is untouched until the commit phase applies
  the changeset under the journal.
- M1.4 fault injection: present as `tests/fault_injection.py`
  (five `EARAI_FAULTPOINT` scenarios, crash-during-recovery at
  `recovery-mid`/`recovery-metadata`, and a real-SIGKILL scenario).

## Target module layout

Current monoliths: `src/agent.rs` (largest module), `src/main.rs`,
`src/model.rs`, `src/workspace.rs`, `src/lab.rs`, `src/quality.rs`.

- `src/agent/task.rs` — `run()`/`generate()`/`generate_inner()` loop,
  step application, `TaskOutcome` production.
- `src/agent/orchestrator.rs` — the commit gate in `run()`: rollback
  vs `committed=true` → save → delete ordering, `journal_committed`.
- `src/agent/reviewer.rs` — `Verdict`, `parse_verdict`, `verifier_pass`.
- `src/agent/recall.rs` — exists today, unchanged in M1.
- `src/transaction/journal.rs` — `journal_path`, `write_journal`.
- `src/transaction/recovery.rs` — `recover_transactions`.
- `src/transaction/changeset.rs` — `AppliedChange`, `rollback_turn`.
- `src/transaction/workspace.rs` — re-export/shim over
  `src/workspace.rs` `Change::apply` (CAS) until workspace moves.
- `src/events/mod.rs` — `emit`, `with_seq`, `emit_critical`, `Events`.
- `src/security/egress.rs` — `Settings::check` allowlist (from model.rs).
- `src/security/access.rs` — owner/device allowlist helpers (from
  `src/main.rs`, `src/devices.rs`); API surface stays in main.rs.

## Phases (each independently testable; suites green to proceed)

- P0 Characterization: pin current behavior with the existing tests
  (`rollback_turn_restores_applied_changes`,
  `journal_recovery_restores_after_crash`, verdict-parsing tests)
  plus UI/autonomy suites. Accept: `cargo test --locked`, clippy,
  fmt, autonomy+ui suites green.
- P1 Extract `transaction/`: move journal/recovery/changeset out of
  agent.rs verbatim. (Started in the working tree as a single
  `src/transaction.rs`, re-exported from agent.rs; recovery gained
  a progress rewrite there, so re-verify semantics, not just moves.)
  Accept: journal/recovery/changeset tests pass (including the new
  transaction.rs tests); remaining moves are moves + visibility only.
- P2 Extract `events/`: move emit/seq/critical. Accept: autonomy,
  scroll, clarity suites green (seq/resync behavior unchanged).
- P3 Split agent: `reviewer.rs` then `task.rs`/`orchestrator.rs`;
  `TaskOutcome` becomes the only commit input. Accept: verdict and
  rollback tests green; non-Approved autonomous turns roll back.
- P4 Extract `security/`: egress check + access helpers, call sites
  unchanged. Accept: access + devices suites green.
- P5 Fault-injection matrix below, one row per test (temp-project
  unit tests simulating post-crash journal states; no process kill
  needed except where noted). Accept: every row has a named test;
  full `scripts/verify.sh` gate on the packaged app.

## Fault-injection matrix (crash / failure points)

1. After file apply, before journal write — documented residual (I2):
   change survives, no journal entry. Test asserts current behavior.
2. Mid journal temp-write — previous journal intact (atomic rename).
3. After journal rename, before next apply — recovery rolls back entry.
4. External edit during rollback (CAS mismatch) — file left alone,
   journal kept; partial-rollback note only on the Err (error) and
   Declined (answer) paths, not on verification/commit-failed errors.
5. After `committed=true` write, before chat save — recovery discards
   committed journal; per-step saves persisted tool-step states, but
   the verifier step and final elapsed/answer are lost (saved only
   at the final save).
6. After chat save, before journal delete — recovery discards it.
7. Crash mid-recovery — re-running recovery is idempotent; journal
   deleted only when every entry is clean.
8. Recovery at each entry point: startup, project `open`, run start.
9. Stop/disconnect during generate — rollback runs outside the future.
10. Verifier Rejected / Unavailable / InvalidResponse after writes
    (when the verifier ran) — outcome-deciding verdict turn error
    set, autonomous changes rolled back, no commit.
11. Committed-marker write failure at commit — `commit_failed` path:
    rollback + turn error, journal not deleted as committed.
12. Client disconnect mid-stream (UI) — snapshot resync in the
    `!finished` path and in the send `catch` path (ui/app.js).

## Non-goals this milestone

- Visual/UI features beyond the resync fix already landed.
- AST/LSP/code intelligence or incremental indexing (AUDIT roadmap 4).
- New model providers/models or structured tool-result protocol (A5).
- Per-model scheduler/queues revisiting A7; OS-level network confinement (AUDIT A3 residual).
- Any change to the wire protocol, journal format, or commit order.

## Status after M1 stabilization

Verified against `src/` when this section was appended; symbols are
the anchors. Anything not re-checked this pass is marked unchanged.

| ID | Status now | Evidence / residual |
|----|-----------|---------------------|
| I1 | met (engine side, unchanged UI claims) | `run()` in `src/agent.rs` emits `begin` (id/title) and `end` with the full public chat; seq/resync behaviour as recorded in the table above |
| I2 | partial | Shadow + WAL verified: `create_shadow`, `apply_changeset` journals before each entry (`write_journal`, `src/transaction.rs`), atomic rename + dir sync. Residuals unchanged: non-shadow apply→journal window, browser side effects not journaled, shadow deletions not in the changeset |
| I3 | met | `tokio::select!` in `run()` (stop / tx closed / heartbeat / generate) with rollback after the select, outside the generate future; declined step returns `TaskOutcome::Declined` |
| I4 | met | `tool_request` (line-start/trailing-only) in `src/agent.rs`; `Decoder` assembles native `tool_calls` in `src/model.rs`, truncated calls never execute (existing `decoder_tool_calls_*` tests) |
| I5 | met, extended | `Settings::check` allowlist (three cloud HTTPS hosts / loopback HTTP, no URL credentials). Egress scan present in `src/model.rs`: cloud-only, fail-closed in `complete()` via `cloud_body`/`inspect_payload` on both attempts (`find_secret` is test-only; see `secret_scan`/`secret_corpus` tests); `cargo test --locked` observed green at 78 passed when this note was corrected |
| I6 | met | Owner API loopback + `x-earai` token + exact Host/Origin (`api()` in `src/main.rs`); paired tiers in `src/devices.rs` (approval on host, session set to 8h `SESSION` at approve, per-op allowlist, shell off for devices in `perform()`); `quality::agent_check` protections |
| I7 | partial | `browser_auto_ok` (`src/agent.rs`): read/find/scroll/hover may auto-run, click/fill/select always ask. DNS-rebinding addressed at the application layer by the authenticated numeric-destination egress proxy (`src/browser.cjs`); no OS firewall guarantee (AUDIT A3) |
| I8 | partial | Injected harness + `verified()` suite consistency (necessary, not sufficient) and the `may_apply()` gate: `Verified` status + supervisor integer-oracle match + changeset-bound receipt (`src/lab.rs`, `src/lab/supervisor.rs`); residuals unchanged in scope (AUDIT A2: non-standard/custom commands and non-Python-integer suites never reach `Verified`) |
| I9 | partial (by design) | `verification_required = wrote && mode==agent && !cloud && team>0` classified at `generate_inner` finish (`src/agent.rs`): only `Approved` yields `Completed`, otherwise `VerificationRejected/Unavailable/Incomplete`; rounds `< 2` plus `pass + 2 < step_limit`; `Turn.outcome` persisted in `run()` (`completed` only when Completed with no apply/commit failure, else `failed`). Still summary+diffs only, local/team-gated (AUDIT A6) |
| I10 | partial (unchanged) | As recorded above: bridge SSE unbounded by design, single global `busy` lock accepted (AUDIT A7/A8) |

M2 phases: this plan defines none — there is no M2 phase list above
to mark met/open, and none is invented here. P0–P5 remain the phase
list, with this actual state:

- P0 characterization: pins exist (`rollback_turn_restores_applied_changes`,
  journal recovery tests in `src/transaction.rs`, harness and verdict
  tests); `cargo test --locked` verified green (78 passed) when
  this note was corrected — clippy/fmt/python gates not re-run here.
- P1 (transaction extraction): partially done — a single
  `src/transaction.rs` holds journal/recovery/changeset/shadow and
  `src/agent.rs` re-exports those symbols. The further split into
  `transaction/journal.rs`, `recovery.rs`, `changeset.rs` has not
  happened; `src/agent.rs` is still one monolithic module (no
  `task.rs`/`orchestrator.rs`/`reviewer.rs`), and there is no
  `src/events/` or `src/security/` directory.
- P2–P5: not started as module moves.
- M1.4 fault injection: `tests/fault_injection.py` is present with
  eight scenario executions (five `EARAI_FAULTPOINT` points + recovery-mid/recovery-metadata + sigkill-mid-turn) (`after-shadow`, `before-apply`,
  `apply-mid`, `after-apply` converge to the pre-task state;
  `after-mark` converges to the committed changeset).

## M3 roadmap (from rc.13 audit)

- M3.1 Persistent Task Engine: resume a long task across restarts with sandbox/plan/artifacts intact (currently Continue = new turn with prepared prompt).
- M3.2 Cached Execution Runtime: reusable build containers/artifacts across run calls.
- M3.3 Code intelligence: incremental symbol index / AST / LSP instead of text search.
- M3.4 Parallel Agent Scheduler: concurrent delegate workers with independent results (today sequential).
- M3.5 Git transactions: commit/branch tools beyond read-only status/diff/log/branch.
- M3.6 Real-model benchmarks: 100+ tasks (bugs, features, refactors, security, browser) measuring success/tokens/time/regressions.
