"""An agent can only propose a typed theme; the exact owner approval applies it."""
import json
import os
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        task = body["messages"][-1]["content"]
        if task.startswith("Tool result"):
            reply = "Finished."
        elif "fixture-raw" in task:
            reply = {"tool": "settings", "endpoint": "changed"}
        elif "fixture-system" in task:
            reply = {"tool": "suggest_preference", "theme": "system"}
        elif "fixture-extra" in task:
            reply = {"tool": "suggest_preference", "theme": "light", "permit_commands": True}
        else:
            reply = {"tool": "suggest_preference", "theme": "dark" if "fixture-dark" in task else "light"}
        event = {"choices": [{"delta": {"content": reply if isinstance(reply, str) else json.dumps(reply)},
                              "finish_reason": "stop"}]}
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n".encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
    root = Path(tmp).resolve()
    project, profile = root / "project", root / "profile"
    project.mkdir()
    profile.mkdir()
    threading.Thread(target=model.serve_forever, daemon=True).start()
    prefs_path = profile / "preferences.json"
    prefs_path.write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture",
        "mode": "agent", "theme": "dark", "permit_commands": False, "memory": False,
    }}))
    app = subprocess.Popen([Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(),
                            "--web", project], env={**os.environ, "EARAI_HOME": str(profile)},
                           stdout=subprocess.PIPE, text=True)
    try:
        base, token = app.stdout.readline().strip().split("#", 1)

        def api(op, **args):
            req = Request(base + "api/" + op, data=json.dumps(args).encode(),
                          headers={"X-EARAI": token, "Content-Type": "application/json"})
            return urlopen(req, timeout=15)

        def saved():
            return json.loads(prefs_path.read_text())

        # The server may fill other initial defaults before the first turn.
        with api("init") as init:
            assert json.load(init)["settings"]["theme"] == "dark"
        original = saved()

        def run(task, approve=None, theme=None):
            reviews, steps = [], []
            with api("send", root=str(project), prompt=task, autonomous=True) as stream:
                for line in stream:
                    if not line.strip():
                        continue
                    item = json.loads(line)
                    if item["event"] == "review":
                        reviews.append(item["step"])
                        assert approve is not None
                        assert item["step"]["kind"] == "suggest_preference"
                        assert "→" in item["step"]["title"] and "theme_applied" not in item["step"]
                        assert saved()["settings"]["theme"] == ("light" if theme == "dark" else "dark")
                        try:
                            api("review", id="wrong-review", approve=True)
                        except HTTPError as error:
                            assert error.code == 400
                        else:
                            raise AssertionError("Approved a wrong review ID")
                        with api("review", id=item["step"]["id"], approve=approve) as result:
                            assert json.load(result) is True
                    elif item["event"] == "step":
                        steps.append(item["step"])
                    elif item["event"] == "end":
                        break
            assert bool(reviews) == (approve is not None), (task, reviews, steps)
            assert steps, task
            if theme:
                assert any(s["state"] == "ok" and s.get("theme_applied") == theme for s in steps), steps
            elif approve is False:
                assert any(s["state"] == "declined" for s in steps), steps
            else:
                assert any(s["state"] == "error" for s in steps), steps

        run("fixture-raw")
        run("fixture-extra")
        run("fixture-system")
        run("fixture-light", approve=False)
        assert saved() == original, saved()
        run("fixture-light", approve=True, theme="light")
        changed = saved()
        assert changed["settings"]["theme"] == "light"
        changed["settings"]["theme"] = "dark"
        assert changed == original, changed
        run("fixture-dark", approve=True, theme="dark")
        assert saved() == original, saved()
    finally:
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
        model.shutdown()
    print("Preference proposal PASS: exact owner approval changes only theme; denial and other settings blocked")
