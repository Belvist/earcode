# EARAI 0.3.0-rc.7

This candidate focuses on continuity across provider changes, long tasks and restarts.

## What changed

- **Models** separates saved connections, the key, discovery and the model ID. The app can send to compatible private servers that return 404, 405 or 501 for model discovery. Checking a connection leaves the saved context limit unchanged. The reasoning control appears only for supported model families.
- **Keys** are scoped to a profile and normalized endpoint. A session key survives provider switching. Opt in to macOS Keychain or Linux Secret Service to keep it across restarts. The profile stores a flag, never a copy of the key. Forgetting a key is separate from rolling back other settings. Previous session-only keys from an exited process cannot be recovered.
- **Generation** shows how the context window is split. Compact history prioritizes recent digests, retains the user task and labels clipped file excerpts and tool observations. Calls reserve space for output. Subagents also trim observations. Estimates use a byte heuristic, so actual billed tokens vary.
- **Recovery** associates new journals with a persistent turn ID. Pending transactions block new tasks and file modifications through the editor while keeping reads available. A protected autonomous commit checks the full indexed project against its baseline before writing. An external writer can still race this check. Per-file content checks remain in effect.
- **Lab** recognizes a missing Python module when every failed import and every resulting test ID matches the original test source. The independent integer example check must still pass. Other import failures remain ineligible.
- **Undo** is separate for agent steps, manual saves and previous settings. Manual save history is session-only and limited to the last save for each of 12 files. It cannot reverse terminal commands or web actions.
- **Updates** skips incomplete releases, checks the selected version again and validates the archive against SHA256SUMS. macOS also verifies the extracted app and waits for the previous process to exit before reopening. Linux keeps the previous executable. Update trust still depends on the GitHub release account.

## Regression checks

Run `./scripts/self-check.sh` before committing. Run `./scripts/package.sh` and `./scripts/verify.sh` on Apple Silicon for the packaged app. The optional `EARAI_TEST_KEYRING=1 python3 tests/reliability.py` exercises a synthetic key with a temporary profile and removes it at the end.

The reliability suite covers two provider endpoints, rejection of native tools, a server without discovery, a damaged preferences file, settings rollback, update version mismatch, a bad checksum, a narrow settings layout and a damaged transaction journal. The UI and policy suites cover manual save rollback and rejected autonomous edits. Rust tests cover baseline drift, stale metadata, concurrent scans and small context windows.

## Limits

This is a locally signed evaluation build. Live paid providers, every device and a real in-place upgrade from each previous version are outside the automated coverage. Confirmed cloud autonomy does not include the local verifier. Use disposable projects, review diffs and enable required Lab checks when appropriate. Only the documented independent Python subset can authorize protected edits.
