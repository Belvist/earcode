"""Explicit filtered finish is terminal even with an acknowledged follow-up."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import threading
from urllib.request import Request, urlopen
import uuid


class LoopbackProvider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        with self.server.gate:
            self.server.calls += 1
            number = self.server.calls
        if number == 2:
            self.server.second.set()
            assert self.server.release.wait(15), "fixture did not release second reply"
        if number == 1:
            reply = json.dumps({"tool": "read", "path": "fixture.txt"})
        elif number == 2:
            reply = "A visible but incomplete answer."
        else:
            reply = "Unexpected extra inference."
        record = json.dumps({"choices": [{
            "delta": {"content": reply},
            "finish_reason": "content_filter" if number == 2 else "stop",
        }]})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(f"data: {record}\n\ndata: [DONE]\n\n".encode())


with tempfile.TemporaryDirectory() as root_dir, ThreadingHTTPServer(
    ("127.0.0.1", 0), LoopbackProvider
) as provider:
    provider.gate = threading.Lock()
    provider.calls = 0
    provider.second = threading.Event()
    provider.release = threading.Event()
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    base = Path(root_dir).resolve()
    root, profile = base / "project", base / "profile"
    root.mkdir()
    profile.mkdir()
    (root / "fixture.txt").write_text("ordinary fixture")
    endpoint = f"http://127.0.0.1:{provider.server_port}/v1"
    (profile / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": endpoint, "model": "fixture", "mode": "agent",
        "background_work": False, "memory": False,
    }}))
    env = {**os.environ, "EARAI_HOME": str(profile)}
    env.pop("EARAI_API_KEY", None)
    app = subprocess.Popen(
        [os.getenv("EARAI_EXE", "target/debug/earai"), "--web", str(root)],
        env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
    )
    try:
        assert select.select([app.stdout], [], [], 10)[0]
        address, token = app.stdout.readline().strip().split("#")

        def api(op, **payload):
            return urlopen(Request(address + "api/" + op, data=json.dumps(payload).encode(),
                                   headers={"X-EARAI": token, "Content-Type": "application/json"}), timeout=15)

        with api("send", background=True, mode="agent", root=str(root),
                 prompt="Read fixture.txt and summarize it.") as stream:
            for line in stream:
                if line.strip() and (event := json.loads(line))["event"] == "begin":
                    break
            else:
                raise AssertionError("Agent did not begin")
            assert provider.second.wait(6), "First read did not lead to second inference"
            ident = str(uuid.uuid4())
            with api("steer", id=event["id"], run_chat=event["id"], turn_id=event["turn_id"],
                     run_turn=event["turn_id"], message_id=ident, text="Use one sentence.") as answer:
                assert json.load(answer)["accepted"]
            provider.release.set()
            for line in stream:
                if line.strip() and (event := json.loads(line))["event"] == "end":
                    break
            else:
                raise AssertionError("Expected terminal chat event")
        turn = event["chat"]["turns"][-1]
        assert turn["outcome"] == "failed", turn["outcome"]
        assert "Модель не завершила ответ" in turn["error"]
        assert "A visible but incomplete answer." in turn["answer"]
        assert any(step.get("message_id") == ident and step["state"] == "skipped"
                   for step in turn["steps"])
        assert provider.calls == 2, provider.calls
    finally:
        provider.release.set()
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
        provider.shutdown()

print("Filtered finish: visible incomplete answer, acknowledged follow-up not replayed, two calls")
