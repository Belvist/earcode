"""Ordinary owner settings survive a restart; an opted-out key stays memory-only."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import threading
from urllib.request import Request, urlopen

FIXTURE_KEY = "fixture-session-only"


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        authorized = self.headers.get("Authorization") == f"Bearer {FIXTURE_KEY}"
        self.send_response(200 if authorized else 401)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"settings-fixture"}]}')


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as fixture:
    threading.Thread(target=fixture.serve_forever, daemon=True).start()
    root, home = Path(tmp) / "project", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    endpoint = f"http://127.0.0.1:{fixture.server_port}/v1"
    expected = {
        "endpoint": endpoint, "model": "settings-fixture", "language": "en",
        "theme": "light", "context_limit": 2048, "max_tokens": 1024,
        "context_auto": False, "temperature": 0.5, "step_limit": 16,
    }

    for restarting in (False, True):
        env = dict(os.environ, EARAI_HOME=str(home))
        env.pop("EARAI_API_KEY", None)
        app = subprocess.Popen(
            [os.environ.get("EARAI_EXE", "target/debug/earai"), "--web", str(root)],
            env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
        )
        try:
            assert select.select([app.stdout], [], [], 10)[0], "fixture did not start"
            base, token = app.stdout.readline().strip().split("#")

            def api(op, **data):
                req = Request(
                    base + "api/" + op, data=json.dumps(data).encode(),
                    headers={"X-EARAI": token, "Content-Type": "application/json"},
                )
                with urlopen(req, timeout=10) as response:
                    return json.load(response)

            if not restarting:
                out = api("settings", settings=expected, api_key=FIXTURE_KEY, remember_key=False)
                assert out["profile"]["has_key"] is True
                assert out["profile"]["providers"] == [
                    {"endpoint": endpoint, "model": "settings-fixture",
                     "remember": False, "has_key": True}
                ]
                assert api("status")["online"] is True
            else:
                out = api("init")
                assert {k: out["settings"][k] for k in expected} == expected
                assert out["has_key"] is False
                assert out["providers"] == [
                    {"endpoint": endpoint, "model": "settings-fixture",
                     "remember": False, "has_key": False}
                ]
                assert api("status")["online"] is False
            for name in ("preferences.json", "preferences.last-good.json"):
                assert FIXTURE_KEY.encode() not in (home / name).read_bytes()
            assert not (home / "provider-keys.json").exists()
        finally:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)

print("SETTINGS PERSISTENCE PASS: saved settings round-trip; opted-out key never reaches disk")
