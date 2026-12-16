"""Review the current scope and actual final paths through the real agent API."""
import json
import os
import subprocess
import tempfile
import threading
import uuid
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen

FOLLOWUP = "Use the finalized wording in a.txt and retain the approved change in z.txt."


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        messages = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["messages"]
        fixture = self.server
        finish = "stop"
        if messages[0]["content"].startswith("Read-only reviewer."):
            reply = "Inspect both fixture files."
        elif "independent verifier" in messages[0]["content"]:
            fixture.reviews.append(messages[1]["content"])
            if len(fixture.reviews) == 1:
                fixture.review_started.set()
                fixture.release_review.wait(10)
            reply = "VERDICT: OK"
            finish = fixture.reviewer_finish
        else:
            reply = next(fixture.actions, "Finished.")
        content = reply if isinstance(reply, str) else json.dumps(reply)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        event = {"choices": [{"delta": {"content": content}, "finish_reason": finish}]}
        try:
            self.wfile.write(f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n".encode())
        except (BrokenPipeError, ConnectionResetError):
            pass


def edit(path, old, new):
    return dict(tool="edit", path=path, old=old, new=new)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as mock:
    root = Path(tmp).resolve()
    project, profile = root / "project", root / "profile"
    project.mkdir()
    profile.mkdir()
    (project / "a.txt").write_text("before a\n")
    (project / "z.txt").write_text("before z\n")
    mock.actions = iter([
        edit("a.txt", "before a", "intermediate a"),
        edit("z.txt", "before z", "final z"),
        "Initial changes done.",
        edit("a.txt", "intermediate a", "final a"),
        "Revised changes done.",
    ])
    mock.reviews = []
    mock.reviewer_finish = "stop"
    mock.review_started, mock.release_review = threading.Event(), threading.Event()
    threading.Thread(target=mock.serve_forever, daemon=True).start()
    (profile / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{mock.server_port}/v1", "model": "fixture", "mode": "agent",
    }}))
    app = subprocess.Popen([Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(),
                            "--web", project], env={**os.environ, "EARAI_HOME": str(profile)},
                           stdout=subprocess.PIPE, text=True)
    try:
        base, token = app.stdout.readline().strip().split("#", 1)

        def api(op, **args):
            req = Request(base + "api/" + op, data=json.dumps(args).encode(),
                          headers={"X-EARAI": token, "Content-Type": "application/json"})
            with urlopen(req, timeout=15) as stream:
                return ([json.loads(line) for line in stream if line.strip()]
                        if op == "send" else json.load(stream))

        with ThreadPoolExecutor(max_workers=1) as pool:
            run = pool.submit(api, "send", root=str(project), background=True, autonomous=True, allow_untested=True,
                              prompt="Edit a.txt and z.txt, then verify both.", team=1)
            try:
                assert mock.review_started.wait(8), mock.reviews
                assert (project / "a.txt").read_text() == "before a\n"
                chat_id = api("list")[0]["id"]
                turn_id = api("chat", id=chat_id)["turns"][-1]["turn_id"]
                assert api("steer", run_chat=chat_id, run_turn=turn_id, id=chat_id, turn_id=turn_id,
                           message_id=str(uuid.uuid4()), text=FOLLOWUP)["accepted"]
            finally:
                mock.release_review.set()
            events = run.result(timeout=12)
        assert events[-1]["event"] == "end", events[-1]
        turn = events[-1]["chat"]["turns"][-1]
        assert turn["outcome"] == "completed", turn
        assert len(mock.reviews) == 2, mock.reviews
        assert FOLLOWUP not in mock.reviews[0]
        latest = mock.reviews[1]
        assert FOLLOWUP in latest and "intermediate a" not in latest, latest
        assert 'modify "a.txt"' in latest and "-before a\n+final a\n" in latest, latest
        assert 'modify "z.txt"' in latest and "-before z\n+final z\n" in latest, latest
        steps = [s for s in turn["steps"] if s["kind"] == "verifier"]
        assert len(steps) == 1 and steps[0]["state"] == "ok", steps
        assert steps[0]["changeset_sha"] in latest
        assert (project / "a.txt").read_text() == "final a\n"
        assert (project / "z.txt").read_text() == "final z\n"

        # A normal-looking exact OK token with a truncated finish cannot
        # approve a fresh autonomous change.
        mock.actions = iter([edit("a.txt", "final a", "unverified a"), "Changed."])
        mock.reviewer_finish = "length"
        events = api("send", root=str(project), background=True, autonomous=True, allow_untested=True,
                     prompt="Edit a.txt and verify it.", team=1)
        assert events[-1]["event"] == "end", events[-1]
        turn = events[-1]["chat"]["turns"][-1]
        assert turn["outcome"] == "verification_unavailable", turn
        assert any(s["kind"] == "verifier" and s["state"] == "error" for s in turn["steps"]), turn
        assert (project / "a.txt").read_text() == "final a\n"
    finally:
        app.terminate()
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait(timeout=5)
        mock.shutdown()
    print("Verifier scope PASS: current scope and both net edits reviewed; stale and truncated verdicts rejected")
