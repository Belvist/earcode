"""Owner turn timing is monotonic, bounded, and contains only fixed metadata."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.server.calls += 1
        action = {
            1: {"tool": "read", "path": "sample.txt"},
            2: {"tool": "edit", "path": "sample.txt", "old": "before", "new": "after"},
        }.get(self.server.calls)
        text = json.dumps(action) if action else "Fixture complete."
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for fragment in (text[:4], text[4:]):
            row = {"choices": [{"delta": {"content": fragment}}]}
            self.wfile.write(("data: " + json.dumps(row) + "\n\n").encode())
            self.wfile.flush()
        self.wfile.write(b"data: [DONE]\n\n")


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider:
    provider.calls = 0
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    root, home = (Path(tmp).resolve() / name for name in ("project", "profile"))
    root.mkdir()
    home.mkdir()
    sample = root / "sample.txt"
    sample.write_text("before\n")
    (home / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{provider.server_port}/v1", "model": "timing-fixture",
        "mode": "agent", "language": "en", "memory": False, "background_work": False,
    }}))
    app = subprocess.Popen(
        [os.getenv("EARAI_EXE", "target/debug/earai"), "--web", root],
        env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True,
    )
    try:
        base, token = app.stdout.readline().strip().split("#", 1)

        def api(op, **data):
            request = Request(base + "api/" + op, json.dumps(data).encode(), {
                "X-EARAI": token, "Content-Type": "application/json",
            })
            return urlopen(request, timeout=10)

        timing = []
        with api("send", prompt="Read and edit sample.txt.", root=str(root), mode="agent") as stream:
            for line in stream:
                if not line.strip():
                    continue
                event = json.loads(line)
                if event["event"] == "timing":
                    assert set(event) == {"event", "phase", "elapsed_ms", "seq"}, event
                    timing.append((event["phase"], event["elapsed_ms"]))
                if event["event"] == "review":
                    with api("review", id=event["step"]["id"], approve=True) as response:
                        assert json.load(response)
                if event["event"] == "end":
                    assert event["chat"]["turns"][-1]["outcome"] == "completed"
                    break
        assert sample.read_text() == "after\n"
        assert [name for name, _ in timing] == [
            "provider_first_bytes", "first_tool_proposal", "first_review_ready",
            "first_visible_delta", "terminal",
        ], timing
        milliseconds = [ms for _, ms in timing]
        assert all(type(ms) is int and ms >= 0 for ms in milliseconds)
        assert sorted(milliseconds) == milliseconds, timing
        assert provider.calls == 3, provider.calls
        assert all(b'"event":"timing"' not in p.read_bytes() for p in home.rglob("*.json"))
        print(f"Agent timing PASS: one metadata-only marker per phase, nondecreasing, not persisted ({dict(timing)})")
    finally:
        app.terminate()
        app.wait(timeout=5)
        provider.shutdown()
