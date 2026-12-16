"""A durable rollback remains eligible for one exact detached cold resume."""
import copy
import json
import os
from pathlib import Path
from queue import Queue
import select
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen
from uuid import uuid4

calls = Queue()


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        reply_slot = Queue()
        calls.put((json.dumps(body["messages"], ensure_ascii=False), reply_slot))
        answer = reply_slot.get(timeout=20)
        content = answer if isinstance(answer, str) else json.dumps(answer)
        payload = json.dumps({"choices": [{"delta": {"content": content}, "finish_reason": "stop"}]})
        try:
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"data: {payload}\n\ndata: [DONE]\n\n".encode())
        except (BrokenPipeError, ConnectionResetError):
            pass


def eventually(check):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.03)
    raise AssertionError("timed out waiting for rollback fixture")


def run_test():
    binary = Path(os.environ.get("EARAI_EXE", "target/debug/earai")).resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(
        ("127.0.0.1", 0), Provider
    ) as server:
        root = Path(tmp).resolve()
        project, profile = root / "project", root / "profile"
        project.mkdir()
        profile.mkdir()
        sample = project / "sample.txt"
        sample.write_text("original\n")
        prefs = profile / "preferences.json"
        prefs.write_text(json.dumps({"settings": {
            "endpoint": f"http://127.0.0.1:{server.server_port}/v1",
            "model": "fixture", "auto_resume": False, "background_work": False,
            "memory": False, "mode": "agent",
        }}))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        proc = None
        replies = []

        def start(fault=None):
            nonlocal proc
            env = dict(os.environ, EARAI_HOME=str(profile))
            env.pop("EARAI_FAULTPOINT", None)
            if fault:
                env["EARAI_FAULTPOINT"] = fault
            proc = subprocess.Popen([str(binary), "--web", str(project)], env=env,
                                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
            assert select.select([proc.stdout], [], [], 8)[0], "EarCode startup timed out"
            base, token = proc.stdout.readline().strip().split("#")

            def api(op, stream=False, **args):
                request = Request(base + "api/" + op, json.dumps(args).encode(), {
                    "X-EARAI": token, "Content-Type": "application/json",
                })
                response = urlopen(request, timeout=10)
                if stream:
                    return response
                with response:
                    return json.load(response)
            return api

        def inference():
            body, reply = calls.get(timeout=8)
            replies.append(reply)
            return body, reply

        def stop(kill=False):
            if proc and proc.poll() is None:
                (proc.kill if kill else proc.terminate)()
                proc.wait(timeout=8)

        try:
            api = start("apply-mid")
            with api("send", stream=True, prompt="Change sample.txt to revised.", background=True,
                     autonomous=True, allow_untested=True, root=str(project)) as response:
                begin = next(event for line in response if line.strip()
                             if (event := json.loads(line))["event"] == "begin")
                chat, predecessor = begin["id"], begin["turn_id"]
                _, first_answer = inference()
                followup = "continuation-marker-42: verify after recovery."
                assert api("steer", id=chat, turn_id=predecessor,
                           message_id=str(uuid4()), text=followup)["accepted"]
                first_answer.put("Outdated answer.")
                _, edit_answer = inference()
                edit_answer.put({"tool": "edit", "path": "sample.txt",
                                 "old": "original", "new": "revised"})
                _, finalize = inference()
                finalize.put("Revised.")
                assert proc.wait(timeout=8) == 137
            assert sample.read_text() == "revised\n", "fault must come after an applied patch"

            # First recovery repairs files and saves metadata, but cannot start
            # a new request: simulate a crash/exit between these milestones.
            api = start()
            assert not api("runs") and calls.empty()
            rolled = api("chat", id=chat)["turns"][-1]
            assert rolled["turn_id"] == predecessor and rolled["outcome"] == "rolled_back"
            assert rolled.get("recovered_for_resume") is True
            assert sample.read_text() == "original\n"
            assert not list(profile.rglob("txn-*.json"))
            stop(kill=True)

            # A legacy rolled-back row and a stopped row are not fresh work.
            chat_path = next(profile.rglob(f"{chat}.json"))
            real = json.loads(chat_path.read_text())
            historical = {}
            for outcome in ("rolled_back", "failed"):
                prior = copy.deepcopy(real)
                prior["id"] = str(uuid4())
                historical[outcome] = prior["id"]
                row = prior["turns"][-1]
                row.update({"turn_id": str(uuid4()), "outcome": outcome})
                row["steer_lineage"] = row["turn_id"]
                row.pop("recovered_for_resume", None)
                if outcome == "failed":
                    row["error"] = "Остановлено"
                chat_path.with_name(prior["id"] + ".json").write_text(json.dumps(prior))

            settings = json.loads(prefs.read_text())
            settings["settings"]["auto_resume"] = True
            prefs.write_text(json.dumps(settings))
            api = start()
            body, inspect = inference()
            assert body.count(followup) == 1, body
            assert [entry["id"] for entry in api("runs")] == [chat]
            replacement = api("chat", id=chat)["turns"][-1]
            assert replacement["turn_id"] != predecessor and replacement["steer_lineage"] == predecessor
            assert replacement["resume_count"] == 1 and not replacement.get("recovered_for_resume")
            inspect.put({"tool": "read", "path": "sample.txt"})
            body, done = inference()
            assert "original" in body and body.count(followup) == 1
            done.put("BLOCKED: no new patch was reviewed; only checked current file state.")
            eventually(lambda: not api("runs"))
            final = api("chat", id=chat)["turns"]
            assert len(final) == 2 and final[-1]["outcome"] == "incomplete"
            assert all(s["kind"] not in ("edit", "write") for s in final[-1]["steps"])
            assert sample.read_text() == "original\n"
            assert all(len(api("chat", id=chat_id)["turns"]) == 1 for chat_id in historical.values())
            stop()
            api = start()
            assert not api("runs") and calls.empty()
            assert len(api("chat", id=chat)["turns"]) == 2
            print("Resume after rollback PASS: real patch rollback, exact lineage/steering, no replay or historical resurrection")
        finally:
            for reply in replies:
                reply.put("fixture cleanup")
            stop()


if __name__ == "__main__":
    run_test()
