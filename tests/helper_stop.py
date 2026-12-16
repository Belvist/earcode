"""A stopped or superseded in-flight helper must drop its private scratch."""
import json
import os
import subprocess
import tempfile
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def event(self, reply):
        content = reply if isinstance(reply, str) else json.dumps(reply)
        data = json.dumps({"choices": [{"delta": {"content": content}, "finish_reason": "stop"}]})
        try:
            self.wfile.write(f"data: {data}\n\ndata: [DONE]\n\n".encode())
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_POST(self):
        messages = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["messages"]
        fixture = self.server
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        if "autonomous subagent" in messages[0]["content"]:
            fixture.child_calls += 1
            if fixture.scenario == "steer-completion":
                if fixture.child_calls == 1:
                    self.event({"tool": "read", "path": "sample.txt"})
                    return
                fixture.started.set()
                fixture.release.wait(12)
                self.event("Stale helper result.")
                return
            fixture.started.set()
            fixture.release.wait(12)
            self.event({"tool": "read", "path": "sample.txt"})
            return
        fixture.parent_calls += 1
        if fixture.parent_calls == 1:
            self.event({"tool": "delegate", "role": "implementation", "task": "Read the fixture",
                        "await": fixture.scenario == "stop-sync"})
        else:
            if fixture.parent_calls == 2:
                fixture.join_requested.set()
            self.event("Finished.")


def until(predicate, seconds=5):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.02)
    raise AssertionError("Helper scratch remained while the provider was still blocked")


def verify(scenario):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        root = Path(tmp).resolve()
        project, profile = root / "project", root / "profile"
        project.mkdir()
        profile.mkdir()
        (project / "sample.txt").write_text("Fixture.\n")
        model.scenario = scenario
        model.parent_calls = model.child_calls = 0
        model.started, model.release, model.join_requested = (threading.Event() for _ in range(3))
        threading.Thread(target=model.serve_forever, daemon=True).start()
        (profile / "preferences.json").write_text(json.dumps({"settings": {
            "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture", "mode": "agent",
        }}))
        app = subprocess.Popen([Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(),
                                "--web", project], env={**os.environ, "EARAI_HOME": str(profile)},
                               stdout=subprocess.PIPE, text=True)
        try:
            base, token = app.stdout.readline().strip().split("#", 1)

            def api(op, **args):
                req = Request(base + "api/" + op, data=json.dumps(args).encode(),
                              headers={"X-EARAI": token, "Content-Type": "application/json"})
                with urlopen(req, timeout=15) as stream:
                    return ([json.loads(line) for line in stream if line.strip()]
                            if op == "send" else json.load(stream))

            def helper_dirs():
                return list(profile.glob("chats/*/worktrees/helper-*"))

            with ThreadPoolExecutor(max_workers=1) as pool:
                run = pool.submit(api, "send", root=str(project), background=True, prompt="Read the fixture.")
                try:
                    assert model.started.wait(5), scenario
                    assert len(helper_dirs()) == 2, helper_dirs()
                    if scenario != "stop-sync":
                        assert model.join_requested.wait(5), scenario
                    chat_id = api("list")[0]["id"]
                    turn_id = api("chat", id=chat_id)["turns"][-1]["turn_id"]
                    target = dict(run_chat=chat_id, run_turn=turn_id)
                    if scenario.startswith("steer"):
                        assert api("steer", **target, id=chat_id, turn_id=turn_id,
                                   message_id=str(uuid.uuid4()), text="Do not use the helper.")["accepted"]
                        if scenario == "steer-completion":
                            # Complete the helper as soon as steer has been accepted,
                            # racing the periodic wake of the helper's waiter.
                            model.release.set()
                    else:
                        api("stop", **target)
                    until(lambda: not helper_dirs())
                    if scenario != "steer-completion":
                        # Here only cancellation can clean the scratch: the
                        # provider is still withholding the first answer.
                        assert not model.release.is_set() and model.child_calls == 1
                    events = run.result(timeout=5)
                    assert events[-1]["event"] == "end", events[-1]
                    turn = events[-1]["chat"]["turns"][-1]
                    if scenario.startswith("steer"):
                        assert turn["outcome"] == "completed", turn
                        assert any(s["kind"] == "instruction" for s in turn["steps"]), turn
                        assert not any(s["kind"] == "await_delegate" for s in turn["steps"]), turn
                        assert not any(e.get("step", {}).get("kind") == "await_delegate" for e in events), events
                    else:
                        assert turn["outcome"] == "failed", turn
                    assert (project / "sample.txt").read_text() == "Fixture.\n"
                finally:
                    model.release.set()
        finally:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)
            model.shutdown()
    print(f"Helper {scenario} PASS")


for scenario in ("stop-background", "stop-sync", "steer", "steer-completion"):
    verify(scenario)
