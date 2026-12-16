# Agent workload: bounded soak and acceptance

The everyday Verify job runs two waves against the freshly built checkout.
The opt-in wall-clock soak repeats the same workload across one continuous
EarCode process, with a final cold restart. It does not call a real model,
use installed settings or credentials, run Docker, or touch a user's project.
An ephemeral owner endpoint and scripted provider both bind to IPv4 loopback.
The engine runs with a minimal environment and a disposable HOME and profile.

## Run against the candidate

Use Linux or macOS with Python 3 and `ps`. Record the exact product commit,
binary SHA-256, OS/architecture, flags and output. Check out and build the
candidate once before comparing runs. Keep machine load comparable.

```sh
# Verify default: six jobs, two transient failures and a cold restart.
EARAI_EXE="$PWD/target/release/earai" \
  python3 tests/agent_load.py --waves 2 --hold-seconds 1 --outage

# Around two hours of deliberate hold time, plus pre/post processing.
# Run only on a test machine deliberately reserved for the session.
EARAI_EXE="$PWD/target/release/earai" \
  python3 tests/agent_load.py --waves 60 --hold-seconds 120 --outage
```

One to 100 waves, each with three simultaneous jobs. A hold is zero to 120
seconds per wave. The default short load does not simulate failures unless
`--outage` is set. The fixture checks real elapsed time instead of advancing
a clock or extrapolating a short run.

Each wave must keep the same three owner tasks visible through the hold.
The fixture disconnects the original owner stream and review observers.
It reconnects to the same Chat and Turn IDs, with the same pending approval,
and never resends the task. It replays the completed read exactly once and
retains it in history. It stops one job while approving the other two.
It rejects a wrong-turn review, rejects stale watchers, blocks a replayed
approval, and checks that an unapproved job didn't modify files. With
`--outage`, exactly one post-approval provider HTTP 503 is observed and retried
per wave. Every reattached watcher gets exactly one terminal event, which
must equal the single saved turn. After restart all finished or stopped
statuses and workspace contents still match; no tasks reappear.

Measurements: review visibility, completion and registry-clearing latency;
actual hold and wall time; current engine RSS sampled at startup, up to every
five seconds during holds, after each wave and after restart. Report sample
count and peak **sample**, not OS peak memory. RSS excludes the test stub and
other processes, includes resident caches, and is a baseline, not a leak
diagnosis. The stop metric is polled; it is not input-to-screen latency.

This is an owner API acceptance gate, not a native/Browser UI smoke, a real
provider benchmark, or a 24-hour run. Each held phase is an in-flight provider
call or pending review, not sustained multi-hour inference on one request.
Keep separate gated tests for network loss across machines, target devices,
native permissions, crash recovery mid-transaction, and browser reconnect.
