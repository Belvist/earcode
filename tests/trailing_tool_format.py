"""Unexecuted tool JSON is not a successful turn; explanatory prose still is."""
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
        fixture = self.server
        fixture.calls += 1
        event = {"choices": [{"delta": {"content": fixture.reply}, "finish_reason": "stop"}]}
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n".encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
    root = Path(tmp).resolve()
    project, profile = root / "project", root / "profile"
    project.mkdir()
    profile.mkdir()
    (project / "fixture.txt").write_text("Fixture.\n")
    threading.Thread(target=model.serve_forever, daemon=True).start()
    (profile / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture",
        "mode": "agent", "language": "en", "memory": False,
    }}))
    app = subprocess.Popen([Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(),
                            "--web", project], env={**os.environ, "EARAI_HOME": str(profile)},
                           stdout=subprocess.PIPE, text=True)
    try:
        base, token = app.stdout.readline().strip().split("#", 1)

        def run(prompt, reply, calls):
            model.calls, model.reply = 0, reply
            req = Request(base + "api/send", data=json.dumps(dict(root=str(project), prompt=prompt)).encode(),
                          headers={"X-EARAI": token, "Content-Type": "application/json"})
            with urlopen(req, timeout=15) as stream:
                events = [json.loads(line) for line in stream if line.strip()]
            assert events[-1]["event"] == "end", events[-1]
            assert model.calls == calls, (prompt, model.calls, events)
            assert not any(e["event"] == "review" for e in events), events
            turn = events[-1]["chat"]["turns"][-1]
            assert not turn["steps"], turn
            assert not (project / "note.txt").exists()
            return events, turn

        fake_call = json.dumps({"tool": "write", "path": "note.txt", "content": "Expected.\n"})
        events, turn = run("Add note.txt with one short line.", "Done.\n" + fake_call, 3)
        assert [e["reason"] for e in events if e["event"] == "retry"] == ["format", "format"]
        assert turn["outcome"] == "incomplete" and not turn["answer"], turn
        assert "standalone tool call" in turn["error"] and "not run" in turn["error"], turn

        answer = "An empty file contains no text."
        _, turn = run("What is an empty file?", answer, 1)
        assert turn["outcome"] == "completed" and turn["answer"] == answer, turn

        example = "This is documentation, not a request to write a file:\n" + chr(96) * 3 + "json\n" + fake_call + "\n" + chr(96) * 3
        _, turn = run("Show a JSON example without running it.", example, 1)
        assert turn["outcome"] == "completed" and turn["answer"] == example, turn
    finally:
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
        model.shutdown()
    print("Trailing tool format PASS: bounded retries, no action, plain and fenced examples preserved")
