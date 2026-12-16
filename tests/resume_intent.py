"""Cold resume preserves work requirements without resurrecting mailbox consent."""
import json
import os
from pathlib import Path
from queue import Queue
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen

calls = Queue()


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        replies = Queue()
        calls.put((body, replies))
        reply = replies.get(timeout=20)
        content = reply if isinstance(reply, str) else json.dumps(reply)
        data = json.dumps({"choices": [{"delta": {"content": content}, "finish_reason": "stop"}]})
        try:
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"data: {data}\n\ndata: [DONE]\n\n".encode())
        except (BrokenPipeError, ConnectionResetError):
            pass


def wait_for(check):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if value := check():
            return value
        time.sleep(0.03)
    raise AssertionError("timed out waiting for resume fixture")


def first_turn(stream):
    for line in stream:
        if line.strip() and (event := json.loads(line))["event"] == "begin":
            return event["id"], event["turn_id"]
    raise AssertionError("no begin event")


def run_test():
    binary = os.getenv("EARAI_EXE", "target/debug/earai")
    with tempfile.TemporaryDirectory(dir="target") as tmp, ThreadingHTTPServer(
        ("127.0.0.1", 0), Provider
    ) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root, home = Path(tmp).resolve() / "workspace", Path(tmp).resolve() / "profile"
        root.mkdir()
        home.mkdir()
        (root / "sample.txt").write_text("resume-intent-fixture evidence\n")
        prefs = home / "preferences.json"
        cfg = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1", mode="agent",
                   model="fixture", auto_resume=True, background_work=False,
                   language="en", memory=False)
        prefs.write_text(json.dumps({"settings": cfg}))
        proc = None
        streams, replies = [], []

        def start():
            nonlocal proc
            proc = subprocess.Popen([binary, "--web", str(root)],
                                    env={**os.environ, "EARAI_HOME": str(home)},
                                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
            base, token = proc.stdout.readline().strip().split("#")

            def api(op, stream=False, **args):
                request = Request(base + "api/" + op, json.dumps(args).encode(), {
                    "X-EARAI": token, "Content-Type": "application/json",
                })
                response = urlopen(request, timeout=8)
                if stream:
                    streams.append(response)
                    return response
                with response:
                    return json.load(response)
            return api

        def model_request(marker):
            body, reply = calls.get(timeout=8)
            replies.append(reply)
            assert marker in json.dumps(body["messages"]), body
            return body, reply

        def tear_down(kill=False):
            if proc and proc.poll() is None:
                (proc.kill if kill else proc.terminate)()
                proc.wait(timeout=8)

        try:
            api = start()
            stopped_id, stopped_turn = first_turn(api(
                "send", stream=True, background=True, sharing=True,
                long_task=True, prompt="stop-before-crash-fixture",
            ))
            _, stop_reply = model_request("stop-before-crash-fixture")
            assert api("stop", run_chat=stopped_id, run_turn=stopped_turn)
            wait_for(lambda: not api("runs"))
            stop_reply.put("Should not resume.")
            assert api("chat", id=stopped_id)["turns"][-1]["outcome"] == "failed"

            interrupted_id, interrupted_turn = first_turn(api(
                "send", stream=True, background=True, sharing=True,
                long_task=True, prompt="resume-intent-fixture",
            ))
            _, interrupted_reply = model_request("resume-intent-fixture")
            saved = api("chat", id=interrupted_id)["turns"][-1]
            assert saved["long_task"] and saved["sharing_requested"]
            assert api("runs")[0]["sharing"] and not api("runs")[0]["relink_required"]

            tear_down(kill=True)
            interrupted_reply.put("Old process was killed.")
            changed = json.loads(prefs.read_text())
            changed["settings"]["model"] = "different-model"
            prefs.write_text(json.dumps(changed))
            api = start()
            assert not api("runs"), "a changed model must not inherit the task"
            assert api("chat", id=interrupted_id)["turns"][-1]["turn_id"] == interrupted_turn
            assert calls.empty(), "no provider request should leave on a mismatch"
            tear_down()

            changed["settings"]["model"] = cfg["model"]
            prefs.write_text(json.dumps(changed))
            api = start()
            body, resume_reply = model_request("resume-intent-fixture")
            resumed = api("chat", id=interrupted_id)["turns"][-1]
            assert resumed["long_task"] and resumed["sharing_requested"]
            assert resumed["resume_count"] == 1 and resumed["turn_id"] != interrupted_turn
            assert resumed["steer_lineage"] == saved["steer_lineage"]
            state = api("runs")
            assert len(state) == 1 and state[0]["id"] == interrupted_id
            assert state[0]["relink_required"] and not state[0]["sharing"]
            assert not any(t.get("function", {}).get("name") == "share" for t in body.get("tools", []))

            live_id, _ = first_turn(api(
                "send", stream=True, background=True, sharing=True, prompt="live-only-grant-fixture",
            ))
            _, sharing_reply = model_request("live-only-grant-fixture")
            sharing_reply.put({"tool": "share", "text": "must-not-reach-resumed-run"})
            pending, finish_live = model_request("live-only-grant-fixture")
            assert "Queued for 0 linked tasks" in json.dumps(pending["messages"])
            finish_live.put("Live check complete.")
            wait_for(lambda: api("chat", id=live_id)["turns"][-1].get("outcome"))

            resume_reply.put("All done.")
            body, plan_reply = model_request("resume-intent-fixture")
            assert "A long task needs both a plan and actual tool observations" in json.dumps(body["messages"])
            plan = {"tool": "plan", "items": ["Read fixture"], "done": 0}
            plan_reply.put(plan)
            _, read_reply = model_request("resume-intent-fixture")
            read_reply.put({"tool": "read", "path": "sample.txt"})
            body, finish_plan = model_request("resume-intent-fixture")
            assert "resume-intent-fixture evidence" in json.dumps(body["messages"])
            assert "must-not-reach-resumed-run" not in json.dumps(body["messages"])
            finish_plan.put({**plan, "done": 1})
            _, final_reply = model_request("resume-intent-fixture")
            final_reply.put("Fixture checked.")
            assert wait_for(lambda: api("chat", id=interrupted_id)["turns"][-1].get("outcome")) == "completed"
            assert len(api("chat", id=stopped_id)["turns"]) == 1
            print("Resume intent PASS: stop, crash, provider scope, long-task evidence and expired sharing grant")
        finally:
            for reply in replies:
                reply.put("Fixture cleanup.")
            tear_down()
            for stream in streams:
                stream.close()


if __name__ == "__main__":
    run_test()
