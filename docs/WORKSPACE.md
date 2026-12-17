# EarCode 0.3.4

## Workspace and appearance

EarCode uses one workspace, including for profiles previously set to Classic. The editor takes priority on a wide screen and the chat opens directly on narrow screens. Ear marks replies in Agent mode. Choose Light or Black in **Settings → Appearance**, or use the theme button in the footer. The theme is independent of the workspace.

Open the file being reviewed to see the latest Lab comparison for that proposal. Return to the chat to approve, decline or ask for a revision. The indicators distinguish a running tool, a pending owner decision, a network reconnect and an interrupted turn. Changing appearance during a task leaves its provider and permissions unchanged.

## Coordinate several tasks

Start up to three agent chats in the same project. Link tasks before starting them if they need to exchange notes. Each agent can use `team_status` to inspect available helper results, task IDs and file reservations. For example, ask one agent to update the interface, another to change the engine and both to agree on a message format first. A directed `share` uses the exact turn ID. A stale target or a full inbox fails delivery. A missing recipient field selects a broadcast. Do not share credentials.

Linking requires a matching project, model and endpoint. Notes are untrusted observations. They cannot authorize writes. A received note appears at a subsequent model step. Delivery is in memory and ends with the task. For work that requires a committed result, use **After task**. If the service restarts before a queued task begins, inspect its prerequisite and resume explicitly. Stopping a run still cancels its outstanding helpers.

## Computer controls on macOS

On macOS, use **Agent → Computer** with a model on numeric loopback. Grant Accessibility in System Settings only to the copy you intend to run. The picker shows the executable path when access is missing. Choose a visible Calculator, TextEdit or Preview window. Minimize identically named windows first. The chip can be removed before sending. A selection expires after five minutes, applies to one immediate owner turn and is never persisted. Private, linked, queued and paired turns cannot receive it.

Each inspection or action requires owner approval, including in autonomous mode. The agent can inspect named controls, see the Calculator display, press a supported button, adjust a vertical scrollbar or insert text at an empty TextEdit selection. A press invalidates the control list. Inspect again to confirm the effect. Closing, minimizing or renaming the window invalidates the target. A system permission alone does not pick a window. No screenshots, global input, application launch, file dialogs or password entry are provided. Project undo cannot reverse app actions. Window titles and approved control labels can appear in the local conversation, so avoid sensitive documents.

For live acceptance, start Calculator in basic mode at zero. Select it from the picker and request one press of 7 followed by verification. Check the three approvals, including the exact digit, then check the display. Repeat with a closed window before pressing. The action must fail without reaching a replacement window. Run `bash scripts/check-computer-use-native.sh` for the separate synthetic window regressions, which do not exercise TCC.

## Reproduction

Run `scripts/self-check.sh team_coordination long_tasks helper_stop helper_result context_window` and the packaged checks in `scripts/verify.sh`. Run `tests/editor_first_proof.py` with and without `EARAI_EDITOR_BLACK=1`. The concurrency fixture in [agent-soak.md](agent-soak.md) uses a scripted provider. It does not measure live model success.
