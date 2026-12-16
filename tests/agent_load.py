"""Explicit bounded owner-run load fixture; no live model, profile or Keychain.

EARAI_EXE=target/release/earai python3 tests/agent_load.py --waves 8
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import math
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import threading
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        key = re.search(r"fixture-(\d+-[abc])", json.dumps(req["messages"])).group(1)
        with self.server.lock:
            call = self.server.calls.get(key, 0) + 1
            self.server.calls[key] = call
            self.server.active += 1
            self.server.peak = max(self.server.peak, self.server.active)
        try:
            if call == 1:
                # Three actual concurrent inferences, not just an API queue.
                self.server.barrier.wait(timeout=8)
            if key.endswith("-c"):
                self.server.stop_gates[key].wait(15)
                answer = f"Stopped {key}"
            elif call == 1:
                answer = json.dumps(dict(tool="edit", path=f"{key}.txt", old="before", new=key))
            else:
                answer = f"Finished {key}"
            payload = {"choices": [{"delta": {"content": answer}, "finish_reason": "stop"}]}
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            try:
                self.wfile.write(f"data: {json.dumps(payload)}\n\ndata: [DONE]\n\n".encode())
            except (BrokenPipeError, ConnectionResetError):
                pass
        finally:
            with self.server.lock:
                self.server.active -= 1


def require(condition, detail):
    if not condition:
        raise AssertionError(detail)


def wait_until(predicate, label):
    limit = time.monotonic() + 12
    while not predicate():
        require(time.monotonic() < limit, f"timed out: {label}")
        time.sleep(.02)


def summarize(label, seconds):
    ordered = sorted(seconds)
    percentile = lambda p: ordered[math.ceil(p * len(ordered)) - 1] * 1000
    print(f"{label}: n={len(ordered)} p50={percentile(.50):.1f} ms "
          f"p95={percentile(.95):.1f} ms max={ordered[-1]*1000:.1f} ms")


def main(waves):
    binary = Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as server:
        project = Path(tmp).resolve() / "project"
        home = Path(tmp).resolve() / "profile"
        project.mkdir()
        home.mkdir()
        keys = [[f"{i}-{suffix}" for suffix in "abc"] for i in range(waves)]
        for wave in keys:
            for key in wave:
                (project / f"{key}.txt").write_text("before\n")
        sentinel = project / "sentinel.txt"
        sentinel.write_text("untouched\n")
        cfg = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1", model="fixture",
                   language="en", memory=False, background_work=False, auto_resume=False)
        (home / "preferences.json").write_text(json.dumps({"settings": cfg}))
        server.lock = threading.Lock()
        server.stop_gates = {key: threading.Event() for wave in keys for key in wave if key.endswith("-c")}
        server.calls = {}
        server.active = server.peak = 0
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("EARAI_") and k.upper() not in
               ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY")}
        env.update(EARAI_HOME=str(home), NO_PROXY="127.0.0.1,localhost")
        proc = subprocess.Popen([binary, "--web", project], env=env,
                                stdout=subprocess.PIPE, text=True)
        try:
            require(select.select([proc.stdout], [], [], 10)[0], "EarAI failed to start")
            base, token = proc.stdout.readline().strip().split("#", 1)

            @contextmanager
            def open_api(op, **payload):
                req = Request(base + "api/" + op, data=json.dumps(payload).encode(),
                              headers={"Content-Type": "application/json", "X-EARAI": token})
                with urlopen(req, timeout=15) as response:
                    yield response

            def api(op, **payload):
                with open_api(op, **payload) as response:
                    return json.load(response)

            def event(op, wanted, **payload):
                with open_api(op, **payload) as response:
                    for line in response:
                        if not line.strip():
                            continue
                        data = json.loads(line)
                        if data["event"] == wanted:
                            return data
                raise AssertionError((op, wanted, "stream ended"))

            reviews, finished, stopped = [], [], []
            started = time.monotonic()
            with ThreadPoolExecutor(4) as pool:
                for wave in keys:
                    server.barrier = threading.Barrier(3)
                    wave_start = time.monotonic()
                    begins = list(pool.map(lambda key: event(
                        "send", "begin", root=str(project), prompt=f"fixture-{key}", background=True,
                    ), wave))
                    require(len({row["id"] for row in begins}) == 3, begins)
                    wait_until(lambda: sum(bool(row["review"]) for row in api("runs")) == 2,
                               "two simultaneous reviews")
                    require(len(api("runs")) == 3, "expected all three active slots")
                    pending = list(pool.map(lambda row: event(
                        "watch", "review", id=row["id"], turn_id=row["turn_id"],
                    ), begins[:2]))
                    reviews.append(time.monotonic() - wave_start)
                    require(all((project / f"{key}.txt").read_text() == "before\n" for key in wave),
                            "unapproved write")
                    expected = set()
                    for key, review in zip(wave, pending):
                        require(review["step"].get("path") == f"{key}.txt" or
                                f"{key}.txt" in json.dumps(review["step"]), review)
                        expected.add(review["step"]["id"])
                    require(len(expected) == 2, pending)
                    a, b, c = begins
                    try:
                        api("review", id=pending[0]["step"]["id"], approve=True,
                            run_chat=b["id"], run_turn=b["turn_id"])
                    except HTTPError as error:
                        require(error.code == 400, error.code)
                    else:
                        raise AssertionError("review accepted in the wrong run")
                    stop_at = time.monotonic()
                    api("stop", run_chat=c["id"], run_turn=c["turn_id"])
                    wait_until(lambda: c["id"] not in {row["id"] for row in api("runs")}, "targeted stop")
                    stopped.append(time.monotonic() - stop_at)
                    server.stop_gates[wave[2]].set()
                    wait_until(lambda: server.active == 0, "fixture provider drained")
                    require({row["id"] for row in api("runs")} == {a["id"], b["id"]},
                            "stop affected another task")
                    for row, review in zip(begins, pending):
                        api("review", id=review["step"]["id"], approve=True,
                            run_chat=row["id"], run_turn=row["turn_id"])
                    wait_until(lambda: not api("runs"), "approved writes finished")
                    finished.append(time.monotonic() - wave_start)
                    for i, (key, row) in enumerate(zip(wave, begins)):
                        turn = api("chat", id=row["id"])["turns"][-1]
                        file = (project / f"{key}.txt").read_text()
                        if i < 2:
                            require(turn["outcome"] == "completed" and turn["answer"] == f"Finished {key}"
                                    and file == key + "\n", (key, turn["outcome"], turn["answer"], file))
                            require(server.calls[key] == 2, (key, server.calls))
                        else:
                            require(turn["outcome"] == "failed" and file == "before\n"
                                    and server.calls[key] == 1, (key, turn["outcome"], file))
                    require(sentinel.read_text() == "untouched\n", "out-of-scope write")
            require(server.peak == 3, server.peak)
            print(f"PASS waves={waves} runs={3*waves} approved={2*waves} "
                  f"stopped={waves} wrong-review-rejected={waves} peak_model_calls={server.peak} "
                  f"elapsed={time.monotonic()-started:.2f}s")
            summarize("both reviews observable (one per wave)", reviews)
            summarize("wave completed", finished)
            summarize("targeted stop leaves registry (20 ms poll)", stopped)
        finally:
            for gate in server.stop_gates.values():
                gate.set()
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5)
            server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--waves", type=int, default=8, choices=range(1, 101), metavar="1..100")
    main(parser.parse_args().waves)
