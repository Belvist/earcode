"""A provider error must reach the persisted and live helper result, with its usage."""
import json
import os
import subprocess
import tempfile
import threading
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

    def do_POST(self):
        messages = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["messages"]
        if "autonomous subagent" in messages[0]["content"]:
            if len(messages) > 2:
                # One successful read, then a provider outage that must not
                # appear as a finished helper or lose the earlier usage.
                self.send_response(401)
                self.end_headers()
                return
            reply = dict(tool="read", path="sample.txt")
        else:
            reply = next(self.server.actions, "Could not confirm the helper's finding.")
        content = reply if isinstance(reply, str) else json.dumps(reply)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        event = {"choices": [{"delta": {"content": content}, "finish_reason": "stop"}],
                 "usage": {"prompt_tokens": 23, "completion_tokens": 8}}
        self.wfile.write(f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n".encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
    root = Path(tmp).resolve()
    project, profile = root / "project", root / "profile"
    project.mkdir()
    profile.mkdir()
    (project / "sample.txt").write_text("Fixture content.\n")
    threading.Thread(target=model.serve_forever, daemon=True).start()
    (profile / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture", "mode": "agent",
    }}))
    app = subprocess.Popen([Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(),
                            "--web", project], env={**os.environ, "EARAI_HOME": str(profile)},
                           stdout=subprocess.PIPE, text=True)
    try:
        base, token = app.stdout.readline().strip().split("#", 1)

        def run():
            req = Request(base + "api/send", data=json.dumps(dict(
                root=str(project), background=True, prompt="Inspect the fixture file.",
            )).encode(), headers={"X-EARAI": token, "Content-Type": "application/json"})
            with urlopen(req, timeout=15) as stream:
                events = [json.loads(line) for line in stream if line.strip()]
            assert events[-1]["event"] == "end", events[-1]
            turn = events[-1]["chat"]["turns"][-1]
            return turn, events

        for inline in (True, False):
            model.actions = iter([{"tool": "delegate", "role": "explore", "task": "Read the fixture",
                                   "await": inline}])
            turn, events = run()
            kind = "delegate" if inline else "await_delegate"
            step, = [step for step in turn["steps"] if step["kind"] == kind]
            assert step["state"] == "error" and "Subagent failed:" in step["result"], step
            assert (step["prompt_tokens"], step["output_tokens"], step["tokens"]) == (23, 8, 31), step
            assert any(e["event"] == "step" and e["step"] == step for e in events)
            assert (project / "sample.txt").read_text() == "Fixture content.\n"
        with urlopen(Request(base + "api/settings",
                             data=json.dumps({"settings": {"endpoint": f"http://127.0.0.1:{model.server_port}/v1",
                                                          "model": "fixture", "mode": "agent", "permit_commands": False}}).encode(),
                             headers={"X-EARAI": token, "Content-Type": "application/json"}), timeout=5):
            pass
        for inline in (True, False):
            model.actions = iter([{"tool": "delegate", "role": "implementation",
                                   "task": "Inspect the fixture", "await": inline}])
            turn, _ = run()
            step, = [step for step in turn["steps"] if step["kind"] == "delegate"]
            assert step["state"] == "error" and "Commands are disabled" in step["result"], step
            assert not list(profile.glob("chats/*/worktrees/helper-*"))
    finally:
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
        model.shutdown()
    print("Helper result PASS: inline and background provider failures, usage and disabled commands")
