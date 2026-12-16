"""Real process-kill fault injection at transaction boundaries.

Drives the release binary with EARAI_FAULTPOINT set so the process
exits(137) at a named critical point (simulated crash, not SIGKILL;
during changeset apply,
after the committed marker, or mid-recovery). After relaunch the
startup recovery must converge the original project either to its
pre-task contents (uncommitted) or to the committed changeset —
never to a silent partial state.
"""
import json
import os
import signal
import subprocess
import tempfile
import threading
import urllib.request
import urllib.error
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


class FakeProvider(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        prompt = body["messages"][-1]["content"]
        if "Tool result (edit)" in prompt:
            reply = json.dumps({"tool": "write", "path": "c.txt", "content": "new\n"})
        elif "Tool result (write)" in prompt:
            reply = "Done."
        else:
            reply = json.dumps({"tool": "edit", "path": "a.txt", "old": "one", "new": "ONE"})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(
            ("data: " + json.dumps({"choices": [{"delta": {"content": reply}}]}) + "\n\ndata: [DONE]\n").encode()
        )


def launch(exe, root, home, faultpoint=None):
    env = {**os.environ, "EARAI_HOME": str(home)}
    if faultpoint:
        env["EARAI_FAULTPOINT"] = faultpoint
    else:
        env.pop("EARAI_FAULTPOINT", None)
    return subprocess.Popen([exe, "--web", str(root)], env=env, stdout=subprocess.PIPE, text=True)


def read_url(proc, seconds=20):
    import select

    ready, _, _ = select.select([proc.stdout], [], [], seconds)
    if not ready:
        raise AssertionError("app did not print its URL (startup crash?)")
    line = proc.stdout.readline().strip()
    assert "#" in line, f"bad startup line: {line!r}"
    return line.split("#")


def api(base, token, op, **data):
    req = urllib.request.Request(
        base + "api/" + op,
        data=json.dumps(data).encode(),
        headers={"X-EARAI": token, "Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())


def journals(home):
    return sorted(home.rglob("txn-*.json"))[0:] and list(home.rglob("txn-*.json"))


def scenario(point, expect_new):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), FakeProvider) as srv:
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        root = Path(tmp) / "proj"
        root.mkdir()
        (root / "a.txt").write_text("one\n")
        (root / "b.txt").write_text("keep\n")
        home = Path(tmp) / "profile"
        (home / "chats").mkdir(parents=True)
        (home / "preferences.json").write_text(
            json.dumps({
                "settings": {"endpoint": f"http://127.0.0.1:{srv.server_port}/v1", "model": "demo"},
                "recent": [],
            })
        )
        exe = os.getenv("EARAI_EXE", "target/release/earai")
        # Launch 1: crash at the faultpoint during apply.
        crashed = launch(exe, root, home, point)
        try:
            base, token = read_url(crashed)
            try:
                api(base, token, "send", prompt="Change files", autonomous=True, allow_untested=True, root=str(root.resolve()))
            except Exception:
                pass  # connection dies with the process: expected
            code = crashed.wait(timeout=30)
            assert code == 137, (point, code)
        finally:
            if crashed.poll() is None:
                crashed.terminate()
                crashed.wait(timeout=5)
        # Launch 2: clean startup runs recovery before serving.
        clean = launch(exe, root, home)
        try:
            base, token = read_url(clean)
            a_now = (root / "a.txt").read_text()
            c_exists = (root / "c.txt").exists()
            leftovers = journals(home)
            if expect_new:
                assert a_now == "ONE\n", (point, a_now)
                assert c_exists, (point, "c.txt missing after committed apply")
                assert not leftovers, (point, leftovers)
                chats = api(base, token, "list")
                full = api(base, token, "chat", id=chats[0]["id"])
                turn = full["turns"][-1]
                assert turn.get("outcome") == "completed", (point, turn.get("outcome"))
                assert all(s["state"] == "ok" for s in turn["steps"] if s["kind"] in ("edit", "write")), turn["steps"]
            else:
                assert a_now == "one\n", (point, a_now)
                assert not c_exists, (point, "c.txt survived rollback")
                assert not leftovers, (point, leftovers)
                chats = api(base, token, "list")
                if chats:
                    full = api(base, token, "chat", id=chats[0]["id"])
                    turn = full["turns"][-1]
                    assert turn.get("outcome") in ("rolled_back", None), (point, turn.get("outcome"))
                    if point != "after-shadow":
                        assert turn.get("outcome") == "rolled_back", (point, turn.get("outcome"))
            assert (root / "b.txt").read_text() == "keep\n", point
            print(f"FAULT {point}: OK (new={expect_new})", flush=True)
        finally:
            clean.terminate()
            clean.wait(timeout=5)


scenario("after-shadow", expect_new=False)
scenario("before-apply", expect_new=False)
scenario("apply-mid", expect_new=False)
scenario("after-apply", expect_new=False)
scenario("after-mark", expect_new=True)

# Crash DURING recovery: first crash at apply-mid leaves an uncommitted
# journal; second launch crashes mid-recovery; third must converge.
for checkpoint in ("recovery-mid","recovery-metadata"):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), FakeProvider) as srv:
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        root = Path(tmp) / "proj"
        root.mkdir()
        (root / "a.txt").write_text("one\n")
        home = Path(tmp) / "profile"
        (home / "chats").mkdir(parents=True)
        (home / "preferences.json").write_text(
            json.dumps({
                "settings": {"endpoint": f"http://127.0.0.1:{srv.server_port}/v1", "model": "demo"},
                "recent": [],
            })
        )
        exe = os.getenv("EARAI_EXE", "target/release/earai")
        p1 = launch(exe, root, home, "apply-mid")
        try:
            base, token = read_url(p1)
            try:
                api(base, token, "send", prompt="Change files", autonomous=True, allow_untested=True, root=str(root.resolve()))
            except Exception:
                pass
            assert p1.wait(timeout=30) == 137
        finally:
            if p1.poll() is None:
                p1.terminate(); p1.wait(timeout=5)
        p2 = launch(exe, root, home, checkpoint)
        try:
            code = p2.wait(timeout=30)
            assert code == 137, code
        finally:
            if p2.poll() is None:
                p2.terminate(); p2.wait(timeout=5)
        p3 = launch(exe, root, home)
        try:
            base, token = read_url(p3)
            assert (root / "a.txt").read_text() == "one\n"
            assert not (root / "c.txt").exists()
            assert not journals(home), journals(home)
            chats = api(base, token, "list")
            full = api(base, token, "chat", id=chats[0]["id"])
            assert full["turns"][-1].get("outcome") == "rolled_back", full["turns"][-1].get("outcome")
            print(f"FAULT {checkpoint}: OK (converged after repeated crash)", flush=True)
        finally:
            p3.terminate(); p3.wait(timeout=5)

# Real external SIGKILL mid-turn: the provider stalls on its second
# call, so the kill lands after the first edit was applied in shadow.
class SlowProvider(FakeProvider):
    seen = 0

    def do_POST(self):
        SlowProvider.seen += 1
        if SlowProvider.seen == 2:
            import time

            time.sleep(20)
        super().do_POST()


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), SlowProvider) as srv:
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    root = Path(tmp) / "proj"
    root.mkdir()
    (root / "a.txt").write_text("one\n")
    home = Path(tmp) / "profile"
    (home / "chats").mkdir(parents=True)
    (home / "preferences.json").write_text(
        json.dumps({
            "settings": {"endpoint": f"http://127.0.0.1:{srv.server_port}/v1", "model": "demo"},
            "recent": [],
        })
    )
    exe = os.getenv("EARAI_EXE", "target/release/earai")
    proc = launch(exe, root, home)
    try:
        base, token = read_url(proc)

        def send_thread():
            try:
                api(base, token, "send", prompt="Change files", autonomous=True, allow_untested=True, root=str(root.resolve()))
            except Exception:
                pass

        th = threading.Thread(target=send_thread, daemon=True)
        th.start()
        import time as _time

        deadline = _time.time() + 20
        while SlowProvider.seen < 2 and _time.time() < deadline:
            _time.sleep(0.1)
        assert SlowProvider.seen >= 2, "provider never reached the stalling call"
        os.kill(proc.pid, signal.SIGKILL)
        assert proc.wait(timeout=10) == -9
        th.join(timeout=5)
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)
    clean = launch(exe, root, home)
    try:
        base, token = read_url(clean)
        assert (root / "a.txt").read_text() == "one\n"
        assert not (root / "c.txt").exists()
        assert not journals(home), journals(home)
        assert not list(home.rglob("worktrees")), list(home.rglob("worktrees"))
        chats = api(base, token, "list")
        full = api(base, token, "chat", id=chats[0]["id"])
        turn = full["turns"][-1]
        assert turn.get("outcome") == "rolled_back", turn.get("outcome")
        print("FAULT sigkill-mid-turn: OK (original intact, rolled_back)", flush=True)
    finally:
        clean.terminate()
        clean.wait(timeout=5)

print("FAULT INJECTION PASS: after-shadow, before-apply, apply-mid, after-apply, after-mark, recovery-mid, sigkill-mid-turn")