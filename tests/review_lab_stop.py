"""Opt-in, offline Docker regression: stopping an owner run stops its review Lab."""
import concurrent.futures
import contextlib
import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from uuid import uuid4


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True, timeout=8)


def wait_for(predicate, seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if value := predicate():
            return value
        time.sleep(0.05)
    raise AssertionError("fixture wait timed out")


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        reply = (json.dumps({"tool": "edit", "path": "price.py", "old": "price = 80",
                             "new": "price = 81"})
                 if b"fixture-review-stop" in body else "A new task completed.")
        event = json.dumps({"choices": [{"delta": {"content": reply}, "finish_reason": "stop"}]})
        payload = ("data: " + event + "\n\ndata: [DONE]\n\n").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


if os.environ.get("EARAI_DOCKER_TESTS") != "1":
    raise SystemExit("SKIP: set EARAI_DOCKER_TESTS=1 to use cached local Docker")
docker("image", "inspect", "python:3.12-slim")
marker = "earai-review-test-" + uuid4().hex


def containers(all_states=False):
    opts = ["--all"] if all_states else []
    output = docker("ps", *opts, "--no-trunc", "--format", "{{.ID}}\t{{.Names}}\t{{.Command}}")
    return [
        cid for line in output.splitlines()
        for cid, name, command in [line.split("\t", 2)]
        if name.startswith("earai-") and marker in command and re.fullmatch(r"[0-9a-f]{64}", cid)
    ]


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
    threading.Thread(target=model.serve_forever, daemon=True).start()
    root, home = Path(tmp) / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    source = root / "price.py"
    source.write_text("price = 80\n")
    (home / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture",
        "language": "en", "background_work": False,
    }}))
    proc = subprocess.Popen(
        [os.environ.get("EARAI_EXE", "target/debug/earai"), "--web", str(root)],
        env=dict(os.environ, EARAI_HOME=str(home)),
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
    )
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=1)
    try:
        assert select.select([proc.stdout], [], [], 10)[0], "fixture app did not start"
        base, token = proc.stdout.readline().strip().split("#")
        assert base.startswith("http://127.0.0.1:"), "fixture is not loopback"

        def request(op, **data):
            req = Request(base + "api/" + op, data=json.dumps(data).encode(),
                          headers={"X-EARAI": token, "Content-Type": "application/json"})
            return urlopen(req, timeout=10)

        def json_request(op, **data):
            try:
                with request(op, **data) as response:
                    return response.status, json.load(response)
            except HTTPError as response:
                with response:
                    return response.code, json.load(response)

        def events(prompt):
            with request("send", prompt=prompt, background=True, mode="agent") as response:
                yield from (json.loads(line) for line in response if line.strip())

        target = {}
        with contextlib.closing(events("fixture-review-stop")) as stream:
            for event in stream:
                if event["event"] == "begin":
                    target.update(run_chat=event["id"], run_turn=event["turn_id"])
                if event["event"] == "review":
                    review = event["step"]["id"]
                    break
            else:
                raise AssertionError("fixture did not create an edit review")
        assert len(target) == 2
        first = uuid4().hex
        report = pool.submit(json_request, "lab_run", **target, id=review, runtime="python",
                             lab_run_id=first, command=f"sleep 25 # {marker}")
        wait_for(containers, 8)
        status, body = json_request("review", **target, id=review, approve=True)
        assert status == 400 and "Lab is busy" in body["error"], (status, body)
        assert source.read_text() == "price = 80\n", "approval slipped through the Lab lease"
        # Older unscoped clients and a stale review must not stop this job.
        assert json_request("lab_stop") == (200, False)
        assert json_request("lab_stop", **target, id="stale-review") == (200, False)
        assert not report.done(), "stale Stop affected the active review"
        assert json_request("lab_stop", **target, id=review) == (200, False)
        assert json_request("lab_stop", **target, id=review, lab_run_id=first) == (200, True)
        status, body = report.result(timeout=3)
        assert status == 400 and "Остановлено" in body["error"], (status, body)
        wait_for(lambda: not containers(), 8)
        # Restart the same comparison, then cancel via its exact parent run.
        second = uuid4().hex
        report = pool.submit(json_request, "lab_run", **target, id=review, runtime="python",
                             lab_run_id=second, command=f"sleep 25 # {marker}")
        wait_for(containers, 8)
        assert json_request("lab_stop", **target, id=review, lab_run_id=first) == (200, False)
        assert not report.done(), "old comparison cancelled a new comparison for the same review"
        status, _ = json_request("stop", **target)
        assert status == 200, "owner Stop was not accepted"
        try:
            status, body = report.result(timeout=3)
        except concurrent.futures.TimeoutError as exc:
            raise AssertionError("review Lab kept running after its parent task stopped") from exc
        assert status == 400 and "Остановлено" in body["error"], (status, body)
        wait_for(lambda: not containers(), 8)
        assert source.read_text() == "price = 80\n"
        wait_for(lambda: not json_request("runs")[1], 3)
        assert any(e["event"] == "end" and e["chat"]["turns"][-1]["outcome"] == "completed"
                   for e in events("fixture-independent"))
        print("REVIEW LAB STOP PASS")
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5)
        pool.shutdown(wait=True, cancel_futures=True)
        if remaining := containers(all_states=True):
            docker("rm", "-f", *remaining)
