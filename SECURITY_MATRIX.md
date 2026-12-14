# EARAI control acceptance

Baseline c50f452. A test name is the check to run. "Partial" means a known limit
remains even if that test passes. M2 is not a production sign-off.

| Threat | Trust boundary | Policy | Enforcement | Negative test | Status and residual risk |
|---|---|---|---|---|---|
| Prompt injection | Content → agent | Treat retrieved text as data and authorize tool use separately | protocol::ToolCall, policy::tool and agent::perform | tests/autonomy.py, tests/browser.py, untrusted_data_cannot_grant_authority | Partial. A model can still make a poor choice among permitted actions |
| DNS changes | Chromium → network | Public addresses only, except owner-opened loopback | browser.cjs destination and browserEgress | tests/network.cjs, tests/browser.py | Numeric sockets, SNI and TLS rejection tested. No OS containment claim |
| Secret disclosure | Engine → cloud | Check the entire outgoing body | model::complete | model::tests::secret_corpus | Synthetic tests passed. Pattern recognition has blind spots |
| Forged test output | Project → Lab | Separate passing output from trusted attestation | lab::may_apply, lab::supervisor | tests/security.py, tests/preview.py, tests/autonomy.py | Partial. Independent checks limited to simple Python integer cases |
| Lost transaction state | Shadow → original | Compare reviewed bytes and persist recovery intent | transaction::apply_changeset, recover_transactions | m21_change_after_review_never_reaches_original, m21_empty_applying_journal_finishes_metadata, m21_orphan_retry_never_reverts_user_content | Process recovery and sync_error_keeps_visible_commit_pending tested. No guarantee across power loss or a malicious local profile writer |
| Paired device abuse | LAN → owner | Host grants, scope, expiry and revocation | policy::Principal, devices::authorize, main::perform | tests/devices.py, tests/access.py | Partial. A compromised paired endpoint can exercise granted rights |
| Bridge key misuse | Client → loopback | Local text generation only, revocable | bridge.rs | tests/access.py | Partial. An active grant can consume model resources |
| Updater compromise | Release → host | Explicit owner action and package validation | update.rs | cargo test update:: | Partial. Release account and signing chain remain trusted |
| Malicious repository | Project → host | Filter paths, special files, symlinks, size | workspace::open_file, lab::Snapshot | cargo test workspace:: | Partial. File names alone cannot identify all secrets |
| Model escalation | Model → tool dispatcher | Deny unknown operations and enforce mode | policy::tool, policy::can_commit | tests/security.py, cargo test policy:: | Tested. Allowed actions can still be mistaken |
| Process kill | Running transaction → restart | Replay only filesystem WAL, retry metadata independently | transaction::recover_transactions | tests/fault_injection.py | Process restart tested. Recovery requires readable journals and storage |
