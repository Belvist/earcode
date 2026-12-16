# Context and long agent conversations

EarCode 0.3.2 uses the current allocation when the selected model reports one. For example, a server can load a model trained for 1,048,576 tokens into a 16,384-token slot. The latter is the working window. Raising a number in EarCode cannot allocate additional server memory.

## Check the window

Open Settings → Generation. Choose Auto to switch back from a manual limit. The context menu shows how much of the window the last call used. A separate total covers all calls in the task. A model's training length is informational. Known-family estimates are labeled. If the provider reports neither a limit nor a known family, check its deployment settings and enter the working window manually.

The built-in Qwen connection can also read the active slot at the beginning of a turn. A preview of an unsaved model cannot change the active provider's settings. Reloading a model with a different allocation during an existing request does not change that request.

## What happens during compaction

- The newest user request and accepted follow-ups stay in the task. The plan, recent actions and paths are kept as space permits. Old messages and tool results may be omitted from the next model request. The chat still contains their original records.
- When context saving is enabled and several observations have accumulated, EarCode starts making room near 90% of the estimated input budget. It aims for 70% while retaining the most recent observation when possible. Hard limits still apply with saving disabled.
- In an active owner agent task, open **Context → Compact on next step**. The request applies to that turn alone at its next model call. It does not interrupt a pending approval, start a new call, change the model or grant permissions. If the task finishes first, the request expires.
- The compaction line shows an estimated cumulative reduction in input tokens. This can exceed the size of one context window over a long task. It is not an invoice.
- An explicit provider context error permits up to two smaller attempts in the turn. When the current request itself is too large, shorten it or remove attachments. Approvals, test results and write permissions are still checked by the engine.

The chat displays 16 turns at a time. Use **Show earlier messages** to expand history. Open **Analysis** to inspect individual observations. The arrow above the composer returns to the newest message.

## Reproduction

Build the UI and the locked release binary. With Playwright installed, run `python3 tests/context_window.py` and `CHROMIUM=1 python3 tests/context_window.py`. The fixture deliberately rejects a full prompt and checks the next request body, per-turn compaction, stale requests, the status meter, lazy observation rendering, paging and manual-to-auto recovery.
