"""Real owner stream fan-out, one synthetic EarCode run, no external services."""
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import threading
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.server.calls += 1
        if self.server.calls == 1:
            if not self.server.propose.wait(8):
                self.send_error(504)
                return
            answer = json.dumps(dict(tool="edit", path="sample.txt", old="before", new="after"))
        else:
            answer = "Fixture completed."
        data = {"choices": [{"delta": {"content": answer}, "finish_reason": "stop"}]}
        body = f"data: {json.dumps(data)}\n\ndata: [DONE]\n\n".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def expect_event(stream, kind):
    for line in stream:
        if line.strip():
            event = json.loads(line)
            if event.get("event") == kind:
                return event
    raise AssertionError(f"stream closed before {kind}")


def main():
    binary = Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        folder = Path(tmp).resolve()
        project, profile = folder / "project", folder / "profile"
        project.mkdir()
        profile.mkdir()
        target = project / "sample.txt"
        target.write_text("before\n")
        (profile / "preferences.json").write_text(json.dumps({"settings": {
            "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture",
            "mode": "agent", "background_work": False, "permit_commands": False,
        }}))
        model.calls, model.propose = 0, threading.Event()
        threading.Thread(target=model.serve_forever, daemon=True).start()
        env = {k: v for k, v in os.environ.items() if not k.startswith("EARAI_")
               and k.upper() not in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY")}
        env.update(EARAI_HOME=str(profile), NO_PROXY="127.0.0.1,localhost")
        app = subprocess.Popen([binary, "--web", project], env=env, stdout=subprocess.PIPE,
                               text=True)
        try:
            assert select.select([app.stdout], [], [], 8)[0], "EarCode did not start"
            base, token = app.stdout.readline().strip().split("#")
            opener = build_opener(ProxyHandler({}))

            def api(op, **data):
                request = Request(base + "api/" + op, data=json.dumps(data).encode(),
                                  headers={"Content-Type": "application/json", "X-EARAI": token})
                return opener.open(request, timeout=10)

            def rejects(**payload):
                try:
                    with api("watch", **payload):
                        raise AssertionError(f"observer unexpectedly accepted: {payload}")
                except HTTPError as error:
                    assert error.code == 400, error.code
                    return json.load(error)["error"]

            with ExitStack() as stack:
                primary = stack.enter_context(api(
                    "send", root=str(project), background=True, mode="agent",
                    prompt="Change sample.txt's before marker to after.", autonomous=False,
                ))
                begin = expect_event(primary, "begin")
                scope = {"id": begin["id"], "turn_id": begin["turn_id"]}
                assert rejects(id=scope["id"]) == "This task has changed"
                assert rejects(id=scope["id"], turn_id="different") == "This task has changed"
                one, two, closing = [stack.enter_context(api("watch", **scope)) for _ in range(3)]
                assert all(expect_event(stream, "begin") == begin for stream in (one, two, closing))
                assert rejects(**scope) == "Too many views are watching this task"
                closing.close()
                model.propose.set()
                reviews = [expect_event(stream, "review") for stream in (primary, one, two)]
                assert reviews[0] == reviews[1] == reviews[2], reviews
                assert target.read_text() == "before\n"
                with api("review", id=reviews[0]["step"]["id"], approve=True,
                         run_chat=scope["id"], run_turn=scope["turn_id"]) as res:
                    assert res.status == 200
                ends = [expect_event(stream, "end") for stream in (primary, one, two)]
                assert ends[0] == ends[1] == ends[2], ends
                turn = ends[0]["chat"]["turns"][-1]
                assert turn["outcome"] == "completed" and turn["answer"] == "Fixture completed.", turn
                assert target.read_text() == "after\n"
                assert model.calls == 2, model.calls
            print("MULTI VIEW PASS: 3 remaining views, one shared review/end, exactly 2 model calls, "
                  "missing/stale watches and fifth view rejected")
        finally:
            model.propose.set()
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)
            model.shutdown()


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("run without Python optimization")
    main()
