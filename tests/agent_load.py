"""Bounded owner-run load/soak; disposable profile, no live model or Keychain.

EARAI_EXE=target/release/earai python3 tests/agent_load.py --waves 8
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager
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
from urllib.parse import urlsplit
import time
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener


class ModelServer(ThreadingHTTPServer):
    daemon_threads = True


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
                self.server.barrier.wait(timeout=15)
            if key.endswith("-c"):
                self.server.stop_gates[key].wait(self.server.hold_seconds + 35)
                answer = f"Stopped {key}"
            elif key.endswith("-a") and call == 1:
                answer = json.dumps(dict(tool="read", path="sentinel.txt"))
            elif self.server.outage and key.endswith("-a") and call == 3:
                self.send_response(503)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            elif call == (2 if key.endswith("-a") else 1):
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
    limit = time.monotonic() + 18
    while not predicate():
        require(time.monotonic() < limit, f"timed out: {label}")
        time.sleep(.02)


def summarize(label, seconds):
    ordered = sorted(seconds)
    percentile = lambda p: ordered[math.ceil(p * len(ordered)) - 1] * 1000
    print(f"{label}: n={len(ordered)} p50={percentile(.50):.1f} ms "
          f"p95={percentile(.95):.1f} ms max={ordered[-1]*1000:.1f} ms")


def resident_kib(pid):
    """Current engine RSS; not the stub, browser, other system work or peak-on-host."""
    result = subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True,
                            text=True, timeout=5, check=True,
                            env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"})
    return int(result.stdout.strip())


def main(waves, hold_seconds, outage):
    binary = Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp, ModelServer(("127.0.0.1", 0), Model) as server:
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
                   language="en", mode="agent", memory=False, background_work=False,
                   auto_resume=False, permit_commands=False)
        (home / "preferences.json").write_text(json.dumps({"settings": cfg}))
        server.lock = threading.Lock()
        server.stop_gates = {key: threading.Event() for wave in keys for key in wave if key.endswith("-c")}
        server.calls = {}
        server.active = server.peak = 0
        server.hold_seconds, server.outage = hold_seconds, outage
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        scratch_home = home.parent / "home"
        scratch_home.mkdir()
        env = {"PATH": "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin",
               "HOME": str(scratch_home), "EARAI_HOME": str(home), "TMPDIR": str(home.parent),
               "NO_PROXY": "127.0.0.1,localhost"}
        proc = None

        def start():
            nonlocal proc
            proc = subprocess.Popen([binary, "--web", project], env=env,
                                    stdout=subprocess.PIPE, text=True)
            require(select.select([proc.stdout], [], [], 35)[0], "EarCode startup timeout")
            url = urlsplit(proc.stdout.readline().strip())
            require(url.scheme == "http" and url.hostname == "127.0.0.1" and url.fragment,
                    "expected owner endpoint on IPv4 loopback")
            return f"http://127.0.0.1:{url.port}/", url.fragment

        def close():
            nonlocal proc
            if proc is None:
                return
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=5)
            proc.stdout.close()
            proc = None

        try:
            base, token = start()

            @contextmanager
            def open_api(op, **payload):
                req = Request(base + "api/" + op, data=json.dumps(payload).encode(),
                              headers={"Content-Type": "application/json", "X-EARAI": token})
                with build_opener(ProxyHandler({})).open(req, timeout=18) as response:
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

            def rejects(op, **payload):
                try:
                    api(op, **payload)
                except HTTPError as error:
                    with error:
                        require(error.code == 400, (op, error.code))
                else:
                    raise AssertionError(f"{op} unexpectedly succeeded")

            def persisted(cid):
                turns = api("chat", id=cid)["turns"]
                require(len(turns) == 1, (cid, "ghost duplicate/missing turn", len(turns)))
                return turns[0]

            terminal = {}
            reviews, finished, stopped, holds = [], [], [], []
            rss = [resident_kib(proc.pid)]
            initial_rss = rss[0]
            started = time.monotonic()
            with ThreadPoolExecutor(4) as pool:
                for wave_no, wave in enumerate(keys, 1):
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
                    for row in begins:
                        require(persisted(row["id"])["turn_id"] == row["turn_id"], "changed turn")
                        rejects("watch", id=row["id"], turn_id="stale")
                    steps_before = persisted(a["id"])["steps"]
                    read = [step for step in steps_before
                            if step["kind"] == "read" and "sentinel.txt" in step["title"]]
                    require(len(read) == 1, ("expected one completed read before hold", steps_before))
                    hold_start = time.monotonic()
                    if hold_seconds:
                        # Real wall-clock idle/pending time, not a simulated clock.
                        while time.monotonic() - hold_start < hold_seconds:
                            time.sleep(min(5, max(0, hold_seconds - (time.monotonic() - hold_start))))
                            require({row["id"] for row in api("runs")} == {row["id"] for row in begins},
                                    "lost active run during hold")
                            rss.append(resident_kib(proc.pid))
                    holds.append(time.monotonic() - hold_start)

                    # The original owner request and first review observers have already
                    # disconnected. Resume the same runs from new independent streams.
                    with ExitStack() as stack:
                        observers = [stack.enter_context(open_api(
                            "watch", id=row["id"], turn_id=row["turn_id"],
                        )) for row in begins]
                        rejects("review", id=pending[0]["step"]["id"], approve=True,
                                run_chat=b["id"], run_turn=b["turn_id"])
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
                        for i, (key, row, stream) in enumerate(zip(wave, begins, observers)):
                            events = [json.loads(line) for line in stream if line.strip()]
                            ends = [item for item in events if item["event"] == "end"]
                            starts = [item for item in events if item["event"] == "begin"]
                            require(starts == [row], (key, "wrong begin on reattach", starts))
                            require(len(ends) == 1, (key, "expected exactly one terminal event", len(ends)))
                            seen_retry = [item.get("status") for item in events if item["event"] == "retry"]
                            require(seen_retry == ([503] if outage and i == 0 else []), (key, seen_retry))
                            saved = persisted(row["id"])
                            end_turn = ends[0]["chat"]["turns"][-1]
                            require(end_turn["turn_id"] == row["turn_id"] and saved == end_turn,
                                    (key, "terminal snapshot did not survive in persisted chat"))
                            file = (project / f"{key}.txt").read_text()
                            if i < 2:
                                restored = [item["step"]["id"] for item in events if item["event"] == "review"]
                                require(restored == [pending[i]["step"]["id"]], (key, "review changed", restored))
                                require(saved["outcome"] == "completed" and saved["answer"] == f"Finished {key}"
                                        and file == key + "\n", (key, saved["outcome"], saved["answer"], file))
                                if i == 0:
                                    replayed = [item["step"] for item in events
                                                if item["event"] == "step" and item["step"]["kind"] == "read"]
                                    require(replayed == read and read[0] in saved["steps"],
                                            (key, "prior progress was duplicated or lost after retry"))
                                require(server.calls[key] == (3 + int(outage) if i == 0 else 2),
                                        (key, server.calls[key]))
                                rejects("review", id=pending[i]["step"]["id"], approve=True,
                                        run_chat=row["id"], run_turn=row["turn_id"])
                            else:
                                require(saved["outcome"] == "failed" and file == "before\n"
                                        and server.calls[key] == 1, (key, saved["outcome"], file))
                            rejects("watch", id=row["id"], turn_id=row["turn_id"])
                            terminal[row["id"]] = saved

                    rss.append(resident_kib(proc.pid))
                    require(sentinel.read_text() == "untouched\n", "out-of-scope write")
                    if hold_seconds:
                        print(f"wave={wave_no}/{waves} completed hold_s={holds[-1]:.2f} "
                              f"rss_kib={rss[-1]} peak_rss_kib={max(rss)}", flush=True)

            idle_rss = rss[-1]
            close()
            base, token = start()
            require(not api("runs"), "completed/stopped runs reappeared on cold restart")
            for cid, previous in terminal.items():
                require(persisted(cid) == previous, (cid, "persisted turn changed on restart"))
            for wave in keys:
                for index, key in enumerate(wave):
                    expected = key if index < 2 else "before"
                    require((project / f"{key}.txt").read_text() == expected + "\n",
                            (key, "workspace differs after restart"))
            require(sentinel.read_text() == "untouched\n", "out-of-scope write after restart")
            require(server.peak == 3, server.peak)
            print(f"PASS waves={waves} runs={3*waves} approved={2*waves} "
                  f"stopped={waves} wrong-review-rejected={waves} peak_model_calls={server.peak} "
                  f"provider_503={waves if outage else 0} restart_turns={len(terminal)} "
                  f"elapsed={time.monotonic()-started:.2f}s hold_total={sum(holds):.2f}s")
            print(f"engine_rss_kib: samples={len(rss)} startup={initial_rss} "
                  f"peak_sample={max(rss)} final_idle={idle_rss} after_restart={resident_kib(proc.pid)}")
            summarize("both reviews observable (one per wave)", reviews)
            summarize("wave completed", finished)
            summarize("targeted stop leaves registry (20 ms poll)", stopped)
        finally:
            for gate in server.stop_gates.values():
                gate.set()
            close()
            server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--waves", type=int, default=8, choices=range(1, 101), metavar="1..100")
    parser.add_argument("--hold-seconds", type=int, default=0, choices=range(0, 121), metavar="0..120",
                        help="Real wall-clock hold per wave before reconnecting to settled reviews")
    parser.add_argument("--outage", action="store_true",
                        help="Inject an HTTP 503 before one approved job completes in each wave")
    args = parser.parse_args()
    main(args.waves, args.hold_seconds, args.outage)
