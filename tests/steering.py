"""Real UI and engine with a delayed local provider, no external credentials."""
import json
import os
import subprocess
import tempfile
import threading
import uuid
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright

release = threading.Event()
started = threading.Event()
parallel = threading.Barrier(2, timeout=8)
calls, helpers = [], []
read = {"tool": "read", "path": "answer.txt"}
edit = {"tool": "edit", "path": "answer.txt", "old": "pending", "new": "verified"}


def respond(messages):
    if "autonomous subagent" in messages[0]["content"]:
        role = messages[1]["content"]
        helpers.append(role)
        if len(messages) == 2:
            parallel.wait()
            return read
        if role == "Prepare edit" and messages[-1]["content"].startswith("Tool result (run)"):
            return "Fixed in copy; tests pass."
        if role == "Prepare edit" and messages[-1]["content"].startswith("Tool result (edit)"):
            return {"tool": "run", "command": "python3 -c \"print('ok')\""}
        if "pending" not in messages[-1]["content"]:
            return "BLOCKED: Cannot inspect answer.txt"
        return edit if role == "Prepare edit" else "Observed pending in answer.txt"
    calls.append(messages)
    if scenario in ("live", "stop"):
        if len(calls) == 1:
            started.set()
            release.wait(20)
            return edit
        return "Updated in place."
    if scenario == "compact":
        if len(calls) == 9:
            started.set()
            release.wait(15)
            return edit
        if len(calls) <= 120:
            return {"tool": "read", "path": "data.txt", "line": len(calls), "count": 1}
        return "Survey finished."
    if scenario == "interrupted":
        return edit if len(calls) == 1 else "Connection restored."
    if scenario == "review":
        return edit if len(calls) == 1 else "Review withdrawn."
    if scenario == "editor":
        return ({"tool": "show_file", "action": "editor", "path": "answer.txt", "line": 1}
                if len(calls) == 1 else "Location sent.")
    if scenario == "retry":
        return [{"tool": "read", "path": "absent.txt"}, "All done.", read, "Done.",
                edit, "Fixed."][len(calls) - 1]
    delegate = {"tool": "delegate", "await": False}
    if len(calls) == 1:
        return {**delegate, "role": "implementation", "task": "Prepare edit"}
    if len(calls) == 2:
        return {**delegate, "role": "explore", "task": "Inspect answer"}
    if len(calls) in (3, 4):
        return "Done already."
    evidence = json.dumps(messages)
    if "Applied in disposable copy" not in evidence or "Observed pending" not in evidence:
        return "BLOCKED: Lost a helper result."
    return edit if len(calls) == 5 else "Implemented."


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        reply = respond(body["messages"])
        content = reply if isinstance(reply, str) else json.dumps(reply)
        data = json.dumps({"choices": [{"delta": {"content": content}, "finish_reason": "stop"}]})
        if scenario == "interrupted" and len(calls) == 1:
            # A complete-looking tool object on an unfinished stream must
            # never execute or be appended to the retry request.
            data = json.dumps({"choices": [{"delta": {"content": content}}]})
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"data: {data}\n\n".encode())
            return
        self.send_response(200)
        self.end_headers()
        try:
            self.wfile.write(f"data: {data}\n\ndata: [DONE]\n".encode())
        except (ConnectionResetError, BrokenPipeError):
            pass


def api(op, **args):
    request = Request(base + "api/" + op, data=json.dumps(args).encode(),
                      headers={"X-EARAI": token, "Content-Type": "application/json"})
    with urlopen(request, timeout=30) as response:
        if op != "send":
            return json.load(response)
        events = [json.loads(line) for line in response if line.strip()]
        assert events[-1]["event"] == "end", events[-1]
        return events[-1]["chat"]


def reject(**args):
    try:
        api("steer", **args)
    except HTTPError as error:
        assert error.code == 400
        return
    raise AssertionError("Accepted a stale follow-up")


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    target = root / "answer.txt"
    target.write_text("pending\n")
    cfg = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1", model="fixture", language="en")
    (home / "preferences.json").write_text(json.dumps({"settings": cfg}))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        base, token = url.split("#")
        scenario = "live"
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1240, "height": 820})
            page.set_default_timeout(12000)
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            for scenario in ("live", "stop"):
                started.clear()
                release.clear()
                calls.clear()
                page.fill("#prompt", "Review my file")
                page.press("#prompt", "Enter")
                assert started.wait(10)
                page.fill("#prompt", "Do not edit. Report only.")
                page.wait_for_selector("#steer:visible")
                page.press("#prompt", "Enter")
                page.wait_for_selector("#pendingInstruction:visible")
                chat = api("chat", id=api("list")[0]["id"])
                turn_id = chat["turns"][-1]["turn_id"]
                msg = dict(id=chat["id"], turn_id=turn_id, message_id=str(uuid.uuid4()), text="Keep the file.")
                reject(**{**msg, "turn_id": str(uuid.uuid4())})
                if scenario == "live":
                    assert api("steer", **msg)["accepted"] and api("steer", **msg)["accepted"]
                    if os.getenv("EARAI_STEERING_SNAPSHOT"):
                        page.screenshot(path=os.environ["EARAI_STEERING_SNAPSHOT"])
                    release.set()
                    page.wait_for_selector('.prose:has-text("Updated in place.")')
                    page.wait_for_selector("#taskStatus", state="hidden")
                    assert len(calls) == 2
                    assert "Do not edit. Report only." in json.dumps(calls[-1])
                    assert json.dumps(calls[-1]).count("Keep the file.") == 1
                    assert page.locator(".followup").count() == 2
                else:
                    page.click("#send")
                    page.wait_for_selector("#taskStatus", state="hidden")
                    release.set()
                    page.wait_for_timeout(200)
                    assert len(calls) == 1
                reject(**msg)
                saved = api("chat", id=chat["id"])["turns"]
                assert len(saved) == (1 if scenario == "live" else 2)
                assert all(s["kind"] == "instruction" for s in saved[-1]["steps"])
                assert saved[-1]["steps"][0]["state"] == ("ok" if scenario == "live" else "skipped")
                assert target.read_text() == "pending\n" and not errors, errors
            page.click("[data-do=resume]")
            assert "Do not edit. Report only." in page.input_value("#prompt")
            assert len(calls) == 1
            scenario = "review"
            calls.clear()
            page.fill("#prompt", "Review the pending result")
            page.press("#prompt", "Enter")
            page.wait_for_selector(".review [data-do=approve]")
            page.fill("#prompt", "Cancel this edit and report.")
            page.click("#steer")
            page.wait_for_selector('.prose:has-text("Review withdrawn.")')
            page.wait_for_selector("#taskStatus", state="hidden")
            assert "Cancel this edit and report." in json.dumps(calls[-1])
            assert not page.locator(".review").count() and target.read_text() == "pending\n"
            scenario = "editor"
            calls.clear()
            page.fill("#prompt", "Show answer.txt")
            page.press("#prompt", "Enter")
            page.wait_for_selector(".review [data-do=approve]")
            assert "EarCode · answer.txt:1" in page.inner_text(".review")
            page.click(".review [data-do=approve]")
            page.wait_for_selector('#drawer .cm-content:has-text("pending")')
            page.wait_for_selector('.prose:has-text("Location sent.")')
            scenario = "parallel"
            calls.clear()
            page.fill("#prompt", "Fix answer.txt")
            page.press("#prompt", "Enter")
            page.wait_for_selector(".review [data-do=approve]")
            cards = page.locator(".helperStep")
            assert cards.count() == 2 and not page.locator(".helperStep .spin").count()
            cards.first.locator("summary").click()
            assert "pending" in cards.first.inner_text() and "verified" in cards.first.inner_text()
            page.click(".review [data-do=approve]")
            page.wait_for_selector('.prose:has-text("Implemented.")')
            page.wait_for_selector("#taskStatus", state="hidden")
            assert cards.count() == 2 and target.read_text().strip() == "verified"
            current = api("chat", id=api("list")[0]["id"])
            step = next(s for s in current["turns"][-1]["steps"] if s["kind"] == "edit")
            api("undo", id=current["id"], step=step["id"])
            assert target.read_text().strip() == "pending"
            helpers.clear()
            assert not errors, errors
            browser.close()

        scenario = "interrupted"
        calls.clear()
        chat = api("send", prompt="Read only", root=str(root))
        assert len(calls) == 2 and calls[0] == calls[1] and not chat["turns"][-1]["steps"]
        assert chat["turns"][-1]["answer"] == "Connection restored." and target.read_text().strip() == "pending"

        for scenario in ("retry", "parallel"):
            calls.clear()
            chat = api("send", prompt="Fix answer.txt", autonomous=True, allow_untested=True, root=str(root))
            turn = chat["turns"][-1]
            assert turn["outcome"] == "completed" and len(calls) == 6, turn
            if scenario == "parallel":
                assert sorted(helpers) == sorted(["Inspect answer"] * 2 + ["Prepare edit"] * 4), helpers
                jobs = [s for s in turn["steps"] if s["kind"] == "await_delegate"]
                assert len(jobs) == 2 and all(s["state"] == "ok" for s in jobs)
                assert {s["job_id"] for s in jobs} == {s["id"] for s in turn["steps"] if s.get("background")}
            else:
                assert turn["steps"][0]["state"] == "error"
            assert target.read_text() == "verified\n"
            changes = [s for s in turn["steps"] if s["kind"] == "edit"]
            assert len(changes) == 1
            api("undo", id=chat["id"], step=changes[0]["id"])
            assert target.read_text() == "pending\n"
        # The follow-up must remain in the pinned brief even once the engine
        # has evicted the file contents visible when it originally arrived.
        scenario = "compact"
        started.clear()
        release.clear()
        calls.clear()
        api("settings", settings={**cfg, "context_limit": 4096, "max_tokens": 768})
        (root / "data.txt").write_text("".join(f"record-{i:03d}-" + "z" * 290 + "\n" for i in range(125)))
        with ThreadPoolExecutor(max_workers=1) as executor:
            result = executor.submit(api, "send", prompt="Survey the dataset", root=str(root))
            assert started.wait(12)
            current = api("chat", id=api("list")[0]["id"])
            api("steer", id=current["id"], turn_id=current["turns"][-1]["turn_id"],
                message_id=str(uuid.uuid4()), text="Preserve answer.txt throughout the survey.")
            release.set()
            turn = result.result(timeout=30)["turns"][-1]
        assert turn["outcome"] == "completed" and turn["saved_tokens"] > 0
        assert len(calls) == 121 and turn["calls"] == 121
        assert all("Preserve answer.txt" in json.dumps(msgs) for msgs in calls[9:])
        assert "record-000-" not in json.dumps(calls[-1])
        assert target.read_text() == "pending\n"
        print("COMPACTION PASS: 121 inferences, update pinned across all 112 remaining calls")
        print("STEERING PASS: stale action discarded, stop, dedup, repair, overlapping helpers, edit and undo")
    finally:
        release.set()
        proc.terminate()
        proc.wait(timeout=8)
