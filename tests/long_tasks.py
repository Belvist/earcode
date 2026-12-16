"""Agent lifecycle against a scripted local provider and a disposable workspace."""
import json
import os
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen

calls, replies = [], []


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        calls.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        reply = replies.pop(0) if replies else "No action."
        if reply is None:
            # Complete-looking JSON with finish_reason=length must never execute.
            reply, reason = edit, "length"
        else:
            reason = "stop"
        content = reply if isinstance(reply, str) else json.dumps(reply)
        self.send_response(200)
        self.end_headers()
        data = json.dumps({"choices": [{"delta": {"content": content}, "finish_reason": reason}]})
        self.wfile.write(f"data: {data}\n\ndata: [DONE]\n".encode())


def api(op, **args):
    request = Request(base + "api/" + op, data=json.dumps(args).encode(),
                      headers={"X-EARAI": token, "Content-Type": "application/json"})
    with urlopen(request, timeout=30) as response:
        if op != "send":
            return json.load(response)
        events = [json.loads(line) for line in response if line.strip()]
        assert events[-1]["event"] == "end", events[-1]
        return events[-1]["chat"], events


plan = {"tool": "plan", "items": ["Survey fixtures", "Record finding"], "done": 0}
read = {"tool": "read", "path": "n0.txt"}
edit = {"tool": "edit", "path": "answer.txt", "old": "pending", "new": "found"}
with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    target = root / "answer.txt"
    target.write_text("pending\n")
    for i in range(18):
        (root / f"n{i}.txt").write_text(f"marker-{i:02d}\n" + ("пример example " * 10 + "\n") * 20)
    cfg = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1", model="fixture",
               context_limit=4096, max_tokens=768, language="en", step_limit=32)
    (home / "preferences.json").write_text(json.dumps({"settings": cfg}))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)},
                            stdout=subprocess.PIPE, text=True)
    try:
        base, token = proc.stdout.readline().strip().split("#")
        task = dict(prompt="Survey the fixture and record the finding", autonomous=True, allow_untested=True, root=str(root))
        replies.extend([plan, "All done.", read])
        replies.extend({**read, "path": f"n{i}.txt"} for i in range(1, 18))
        replies.extend([read, {**plan, "done": 1}, {**read, "path": "answer.txt"},
                        edit, {**plan, "done": 2}, "Recorded."])
        chat, events = api("send", **task)
        turn = chat["turns"][-1]
        print("Survey:", turn["outcome"], len(calls), "calls,", len(turn["steps"]),
              "steps, file:", target.read_text().strip(), turn["error"])
        assert target.read_text() == "found\n" and turn["outcome"] == "completed" and not replies
        assert turn["saved_tokens"] > 0 and all(s["state"] == "ok" for s in turn["steps"])
        compacted = json.dumps(calls[20]["messages"])
        assert "marker-00" not in compacted and "Survey fixtures" in compacted
        assert "marker-00" in calls[21]["messages"][-1]["content"]
        assert [e["pass"] for e in events if e["event"] == "thinking"] == list(range(1, len(calls)+1))
        api("undo", id=chat["id"], step=next(s["id"] for s in turn["steps"] if s["kind"] == "edit"))
        assert target.read_text() == "pending\n"
        calls.clear()
        replies.extend([plan, edit, "Done.", "Done.", "Done."])
        chat, _ = api("send", **task)
        blocked = chat["turns"][-1]
        assert blocked["outcome"] == "incomplete" and not blocked["answer"] and len(calls) == 5
        assert blocked["steps"][-1]["state"] == "undone" and target.read_text() == "pending\n"
        calls.clear()
        replies.extend([plan, "BLOCKED: Which file?"])
        chat, _ = api("send", **task)
        assert len(calls) == 2 and chat["turns"][-1]["outcome"] == "incomplete"
        # Lost access is sometimes reported before the model even tries
        # reading. Give it one diagnostic opportunity, never a retry loop.
        direct = {**task, "prompt": "Fix answer.txt to record the finding"}
        calls.clear()
        replies.extend(["BLOCKED: no file access", {**read, "path":"answer.txt"}, edit, "Done."])
        chat, events = api("send", **direct)
        turn = chat["turns"][-1]
        assert turn["outcome"] == "completed" and target.read_text() == "found\n"
        assert len(calls) == 4 and "No project action" in calls[1]["messages"][-1]["content"]
        assert sum(e.get("reason") == "inspect" for e in events) == 1
        api("undo", id=chat["id"], step=next(s["id"] for s in turn["steps"] if s["kind"] == "edit"))
        for reasons in (["BLOCKED: no access", "BLOCKED: permission required"], ["BLOCKED: Which file?"]):
            calls.clear()
            replies.extend(reasons)
            chat, _ = api("send", **direct)
            turn = chat["turns"][-1]
            assert len(calls) == len(reasons) and turn["outcome"] == "incomplete"
            assert not turn["steps"] and target.read_text() == "pending\n"
        api("settings", settings={**cfg, "step_limit": 6})
        calls.clear()
        # Agent mode ignores the stored step limit: past the old cap of
        # 6 the run continues and finishes once the plan completes.
        replies.extend([plan] + [{**read, "path": f"n{i}.txt"} for i in range(4)] + [edit, {**plan, "done": 2}, "Done."])
        chat, _ = api("send", **task)
        assert len(calls) == 8 and "tools" not in calls[-1]
        assert chat["turns"][-1]["outcome"] == "completed" and target.read_text() == "found\n"
        api("undo", id=chat["id"], step=next(s["id"] for s in chat["turns"][-1]["steps"] if s["kind"] == "edit"))
        assert target.read_text() == "pending\n"
        calls.clear()
        replies.extend(["Done.", plan] + [{**read, "line": i//18+1, "count": 2, "path": f"n{i%18}.txt"} for i in range(76)] +
                       [{**plan, "done": 2}, "Done."])
        chat, events = api("send", **task, long_task=True)
        assert chat["turns"][-1]["outcome"] == "completed" and not replies
        assert len(calls) == 80 and "tools" not in calls[-1]
        assert not any(e.get("reason") == "inspect-more" for e in events)
        assert all(e["limit"] == 1000 for e in events if e["event"] == "thinking")
        assert api("init")["settings"]["step_limit"] == 6
        calls.clear()
        replies.extend([{"tool": "delegate", "role": "explore", "task": "Inspect n0.txt"},
                        "Guess.", read, "Observed marker-00.", "Reported."])
        chat, _ = api("send", **task)
        assert len(calls) == 5 and "Observed marker-00" in chat["turns"][-1]["steps"][0]["result"]
        calls.clear()
        replies.extend([None, read, "Inspected."])
        chat, _ = api("send", **task)
        assert len(calls) == 3 and [s["kind"] for s in chat["turns"][-1]["steps"]] == ["read"]
        assert target.read_text().strip() == "pending" and chat["turns"][-1]["calls"] == 3
        calls.clear()
        replies.append("A short reply.")
        chat, _ = api("send", prompt="What is a fixture?")
        assert len(calls) == 1 and chat["turns"][-1]["answer"] == "A short reply."
        print("LONG TASKS PASS: compact, re-read, rollback, blockers, budget, delegation, short answers")
    finally:
        proc.terminate()
        proc.wait(timeout=5)
