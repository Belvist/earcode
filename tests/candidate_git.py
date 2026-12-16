"""Exercise autonomous Git observations through the real local HTTP API."""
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
        self.rfile.read(int(self.headers["Content-Length"]))
        self.server.host_observations.append((self.server.project / "sample.txt").read_text())
        reply = next(self.server.replies, "Candidate checked.")
        content = reply if isinstance(reply, str) else json.dumps(reply)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        event = {"choices": [{"delta": {"content": content}}]}
        self.wfile.write(f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n".encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
    root = Path(tmp).resolve()
    project, profile = root / "project", root / "profile"
    project.mkdir()
    profile.mkdir()
    sample = project / "sample.txt"
    sample.write_text("starting text\n")
    host_only = project / "host-only.txt"
    host_only.write_text("original host text\n")

    def git(*args):
        return subprocess.check_output(
            ["git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false",
             "-c", "user.email=fixture@example.invalid", "-c", "user.name=Fixture", *args],
            cwd=project, env={**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"},
            text=True,
        )

    git("init", "-q")
    git("add", "--", "sample.txt", "host-only.txt")
    git("commit", "-qm", "fixture")
    host_only.write_text("unrelated host working-tree change\n")
    assert git("status", "--porcelain").splitlines() == [" M host-only.txt"]

    model.project = project
    model.host_observations = []
    model.replies = iter([
        {"tool": "edit", "path": "sample.txt", "old": "starting text", "new": "candidate text"},
        {"tool": "git", "action": "status"},
        {"tool": "git", "action": "diff"},
        "Candidate checked.",
    ])
    threading.Thread(target=model.serve_forever, daemon=True).start()
    (profile / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{model.server_port}/v1",
        "model": "fixture", "mode": "agent",
    }}))
    binary = Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve()
    app = subprocess.Popen([binary, "--web", project], env={**os.environ, "EARAI_HOME": str(profile)},
                           stdout=subprocess.PIPE, text=True)
    try:
        base, token = app.stdout.readline().strip().split("#", 1)
        req = Request(base + "api/send", data=json.dumps(dict(
            root=str(project), prompt="Edit sample.txt and report candidate status and diff.",
            autonomous=True, allow_untested=True, background=True,
        )).encode(), headers={"X-EARAI": token, "Content-Type": "application/json"})
        with urlopen(req, timeout=15) as stream:
            events = [json.loads(line) for line in stream if line.strip()]
        assert events[-1]["event"] == "end", events
        assert not any(e["event"] == "review" for e in events)
        turn = events[-1]["chat"]["turns"][-1]
        assert turn["outcome"] == "completed", turn
        status, diff = [s["result"] for s in turn["steps"] if s["kind"] == "git"]
        for result in (status, diff):
            assert "Isolated candidate" in result and "starting snapshot" in result, result
            assert "not Git status of the original checkout" in result, result
            assert "M sample.txt" in result and "host-only.txt" not in result, result
        assert "-starting text\n" in diff and "+candidate text\n" in diff, diff
        assert model.host_observations == ["starting text\n"] * 4, model.host_observations
        assert sample.read_text() == "candidate text\n"
        assert host_only.read_text() == "unrelated host working-tree change\n"
    finally:
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
    model.shutdown()
    print("Candidate Git PASS: status and diff observed the autonomous edit, not host-only changes")
