"""Failed project selection keeps owner state; only a committed switch revokes it."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import threading
from urllib.error import HTTPError
from urllib.request import Request, urlopen


class Site(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        body = b"<!doctype html><title>Project A fixture</title><p>Loopback only</p>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


with tempfile.TemporaryDirectory() as temp, ThreadingHTTPServer(("127.0.0.1", 0), Site) as site:
    threading.Thread(target=site.serve_forever, daemon=True).start()
    root = Path(temp).resolve()
    a, b, profile = (root / name for name in ("project-a", "project-b", "profile"))
    for directory in (a, b, profile):
        directory.mkdir()
    env = dict(os.environ, EARAI_HOME=str(profile))
    env.pop("EARAI_API_KEY", None)
    app = subprocess.Popen(
        [os.environ.get("EARAI_EXE", "target/debug/earai"), "--web", str(a)],
        env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
    )
    try:
        assert select.select([app.stdout], [], [], 10)[0], "fixture did not start"
        base, token = app.stdout.readline().strip().split("#")

        def call(op, **data):
            req = Request(
                base + "api/" + op, data=json.dumps(data).encode(),
                headers={"X-EARAI": token, "Content-Type": "application/json"},
            )
            try:
                response = urlopen(req, timeout=20)
            except HTTPError as response:
                return response.code, json.load(response)
            with response:
                return response.status, json.load(response)

        status, active_bridge = call("bridge", action="enable")
        assert status == 200 and active_bridge["key"]
        browser = os.environ.get("EARAI_PROJECT_SWITCH_BROWSER") == "1"
        if browser:
            status, before = call("browser", action="open", url=f"http://127.0.0.1:{site.server_port}")
            assert status == 200 and len(before["tabs"]) == 1

        def unchanged():
            status, snapshot = call("init", deferFiles=True)
            assert status == 200 and Path(snapshot["root"]) == a
            status, bridge = call("bridge", action="status")
            assert status == 200 and bridge == active_bridge
            if browser:
                status, frame = call("browser", action="frame")
                assert status == 200 and frame["tabs"] == before["tabs"]

        assert call("open", path=str(root / "missing"), deferFiles=True)[0] == 400
        unchanged()

        # Fail just the atomic preferences rename, without touching any live
        # profile, browser grant, or platform keychain.
        prefs = profile / "preferences.json"
        original = prefs.with_name("preferences.fixture-original")
        prefs.rename(original)
        prefs.mkdir()
        try:
            assert call("open", path=str(b), deferFiles=True)[0] == 400
            unchanged()
        finally:
            prefs.rmdir()
            original.rename(prefs)

        status, opened = call("open", path=str(b), deferFiles=True)
        assert status == 200 and Path(opened["root"]) == b
        assert Path(json.loads(prefs.read_text())["recent"][0]) == b
        assert call("bridge", action="status")[1]["key"] is None
        if browser:
            assert call("browser", action="frame")[1]["tabs"] == []
    finally:
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
print("PROJECT SWITCH PASS: missing/persist failures preserve A; valid B commits and revokes A")
