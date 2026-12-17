# EarCode 0.3.3

## Choose your workspace

Open **Settings → Interface → Workspace layout**. Classic keeps the existing layout. Editor opens the source file first on a wide screen and groups secondary commands into menus. Editor · black uses a black surround in dark mode. Save drafts and edits before switching. The window reloads. The layout is stored in the profile.

Open the file being reviewed to see the latest Lab comparison for that proposal. Return to the chat to approve, decline or ask for a revision. The indicators distinguish a running tool, a pending owner decision, a network reconnect and an interrupted turn. Changing appearance during a task leaves its provider and permissions unchanged.

## Coordinate several tasks

Start up to three agent chats in the same project. Link tasks before starting them if they need to exchange notes. Each agent can use `team_status` to inspect available helper results, task IDs and file reservations. For example, ask one agent to update the interface, another to change the engine and both to agree on a message format first. A directed `share` uses the exact turn ID. A stale target or a full inbox fails delivery. A missing recipient field selects a broadcast. Do not share credentials.

Linking requires a matching project, model and endpoint. Notes are untrusted observations. They cannot authorize writes. A received note appears at a subsequent model step. Delivery is in memory and ends with the task. For work that requires a committed result, use **After task**. If the service restarts before a queued task begins, inspect its prerequisite and resume explicitly. Stopping a run still cancels its outstanding helpers.

## Computer controls on macOS

This experimental feature supports **Calculator, TextEdit and Preview** in their standard system locations. It requires a local model on 127.0.0.1 or [::1]. Open an app and leave its main window visible. In EarCode, select **Agent → Computer**, choose the app and send one task immediately. Keep the chat unlinked. Private chats, remote devices, cloud and queued starts are excluded.

macOS requires Accessibility permission for the specific build. The operating system grant is broader than the feature. Remove it in System Settings when no longer needed. An ad hoc signed update may require new consent. There is no automated permission request.

Each inspection and action requires a separate owner decision, including in autonomous mode. Inspection can reveal the main window title, available control labels, the Calculator display and a TextEdit insertion point to the local model. This information can become part of project history. Keep sensitive documents closed. EarCode uses the Accessibility API. It does not send desktop screenshots or global keystrokes. Controls expire after two minutes or one attempted action. Inspect again after a press or insertion. A selection in TextEdit blocks insertion. The agent must verify the effect separately. Project undo does not undo native application actions.

Computer tasks do not resume automatically. Linux retains the embedded Chromium browser and has no native desktop controller in this version.

## Reproduction

Run `scripts/self-check.sh team_coordination long_tasks helper_stop helper_result context_window` and the packaged checks in `scripts/verify.sh`. Run `tests/editor_first_proof.py` with and without `EARAI_EDITOR_BLACK=1`. The concurrency fixture in [agent-soak.md](agent-soak.md) uses a scripted provider. It does not measure live model success.
