"""Loopback Browser consent still requires the legacy autonomy gate."""
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        page = b'<!doctype html><title>Scope fixture</title><main style="height:2000px">Synthetic scope marker</main>'
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)

    def do_POST(self):
        messages = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["messages"]
        done = sum(str(x.get("content", "")).startswith("Tool result (browser)") for x in messages)
        actions = [
            {"tool": "browser", "action": "read"},
            {"tool": "browser", "action": "find", "text": "Synthetic scope marker"},
            {"tool": "browser", "action": "scroll", "dy": 300},
            {"tool": "browser", "action": "reload"},
        ]
        reply = json.dumps(actions[min(done, len(actions) - 1)])
        event = json.dumps({"choices": [{"delta": {"content": reply}, "finish_reason": "stop"}]})
        body = ("data: " + event + "\n\ndata: [DONE]\n\n").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as fixture:
    threading.Thread(target=fixture.serve_forever, daemon=True).start()
    root, profile = Path(tmp) / "project", Path(tmp) / "profile"
    root.mkdir()
    profile.mkdir()
    site = f"http://127.0.0.1:{fixture.server_port}"
    (profile / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": site + "/v1", "model": "fixture", "language": "en",
        "mode": "agent", "background_work": False,
    }}))
    app = subprocess.Popen(
        [os.environ.get("EARAI_EXE", "target/debug/earai"), "--web", str(root)],
        env=dict(os.environ, EARAI_HOME=str(profile)),
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
    )
    try:
        assert select.select([app.stdout], [], [], 10)[0], "test app failed to start"
        base, token = app.stdout.readline().strip().split("#")
        assert base.startswith("http://127.0.0.1:")

        def api(op, **data):
            return urlopen(Request(
                base + "api/" + op, data=json.dumps(data).encode(),
                headers={"X-EARAI": token, "Content-Type": "application/json"},
            ), timeout=20)

        def first_review(enabled, autonomous=False):
            automatic = []
            with api("send", mode="agent", prompt="Check synthetic scope", browser=enabled,
                     autonomous=autonomous, root=str(root.resolve())) as stream:
                for line in stream:
                    if not line.strip():
                        continue
                    event = json.loads(line)
                    if event["event"] == "step" and event["step"].get("automatic") is True:
                        automatic.append(event["step"]["kind"])
                    if event["event"] == "review":
                        with api("stop") as stopped:
                            assert json.load(stopped) is True
                        for final in stream:
                            if final.strip() and json.loads(final)["event"] == "end":
                                break
                        return automatic, event["step"]["kind"]
            raise AssertionError("task did not ask for explicit approval")

        with api("browser", action="open", url=site) as browser:
            assert json.load(browser)["tabs"]
        with api("browser", action="task_scope") as scoped:
            assert json.load(scoped) == {"scope": None}
        assert first_review(True) == ([], "browser")
        assert first_review(True, autonomous=True) == (["browser"] * 3, "browser")
        assert first_review(False, autonomous=True) == ([], "browser")
        print("BROWSER SCOPE PASS: localhost still requires explicit Browser consent and autonomy")
    finally:
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
