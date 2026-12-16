"""Persisted background failures pause the scheduler even when agent::run returns Ok."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Stub(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        body = b'{"error":{"message":"fixture rejects inference"}}'
        self.send_response(403)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Stub) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root = Path(tmp) / "ws"
    root.mkdir()
    (root / "sample.py").write_text("print(1)\n")
    home = Path(tmp) / "home"
    home.mkdir()
    prefs = home / "preferences.json"
    prefs.write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{server.server_port}/v1",
        "model": "demo", "language": "en", "background_work": True,
    }}))
    env = dict(os.environ, EARAI_HOME=str(home), EARAI_BG_IDLE_SECS="0", EARAI_BG_INTERVAL_SECS="0")
    proc = subprocess.Popen(
        [os.environ.get("EARAI_EXE", "target/debug/earai"), "--web", str(root)],
        env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        deadline = time.monotonic() + 95
        while time.monotonic() < deadline:
            assert proc.poll() is None, "background fixture process exited"
            if json.loads(prefs.read_text())["settings"].get("background_work") is False:
                break
            time.sleep(0.2)
        else:
            raise AssertionError("three failed background turns did not disable background work")
        outcomes = [
            turn["outcome"]
            for p in (home / "chats").rglob("*.json")
            if isinstance(doc := json.loads(p.read_text()), dict)
            for turn in doc.get("turns", [])
        ]
        assert outcomes == ["failed"] * 3, outcomes
        print("BACKGROUND FAILURE PASS: three persisted failures paused background work")
    finally:
        proc.terminate()
        proc.wait(timeout=10)
