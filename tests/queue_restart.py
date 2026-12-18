"""Cold queue recovery: no inference or effects before an explicitly reviewed restart."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
from queue import Empty, Queue
import select
import subprocess
import tempfile
import threading
import time
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener

from playwright.sync_api import expect, sync_playwright

from editor_controls import chat_action


class LocalModel(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        body = b'{"data":[{"id":"fixture"}]}'
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        replies = Queue()
        self.server.requests.put((body["messages"], replies))
        try:
            answer = replies.get(timeout=30)
        except Empty:
            self.send_error(504)
            return
        payload = json.dumps({"choices": [{"delta": {"content": answer}, "finish_reason": "stop"}]})
        try:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.wfile.write(f"data: {payload}\n\ndata: [DONE]\n\n".encode())
        except (BrokenPipeError, ConnectionResetError):
            pass


def wait_for(probe):
    end = time.monotonic() + 8
    while time.monotonic() < end:
        if value := probe():
            return value
        time.sleep(0.02)
    raise AssertionError("fixture state did not settle")


def event(stream, kind):
    for line in stream:
        if line.strip() and (row := json.loads(line))["event"] == kind:
            return row
    raise AssertionError(f"stream ended before {kind}")


def check(binary, browser, other_project):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), LocalModel) as model:
        base_dir = Path(tmp).resolve()
        project, other, home = (base_dir / p for p in ("Invoice fixture", "Other project", "profile"))
        for directory in (project, other, home):
            directory.mkdir()
        (project / "input.txt").write_text("Current task input\n")
        (other / "input.txt").write_text("Unrelated project input\n")
        (home / "preferences.json").write_text(json.dumps({"settings": {
            "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture",
            "mode": "agent", "auto_resume": True, "background_work": False, "memory": False,
            "language": "en", "permit_commands": False,
        }}))
        model.requests = Queue()
        threading.Thread(target=model.serve_forever, daemon=True).start()
        pid = None
        inputs = []

        @contextmanager
        def engine(root):
            nonlocal pid
            env = {k: v for k, v in os.environ.items() if not k.startswith("EARAI_")}
            env.update(EARAI_HOME=str(home), EARAI_DISABLE_UPDATE_CHECK="1", NO_PROXY="127.0.0.1")
            with subprocess.Popen([binary, "--web", "--port", "0", root], env=env,
                                  stdout=subprocess.PIPE, text=True) as proc:
                try:
                    pid = proc
                    assert select.select([proc.stdout], [], [], 8)[0], "engine did not start"
                    url = proc.stdout.readline().strip()
                    address, token = url.split("#", 1)

                    def api(op, stream=False, **data):
                        req = Request(address + "api/" + op, json.dumps(data).encode(), {
                            "X-EARAI": token, "Content-Type": "application/json",
                        })
                        reply = build_opener(ProxyHandler({})).open(req, timeout=10)
                        if stream:
                            return reply
                        with reply:
                            return json.load(reply)

                    yield api, url
                finally:
                    if proc.poll() is None:
                        proc.terminate()
                    proc.wait(timeout=8)

        def task(api, root, prompt, after=None):
            with api("send", stream=True, root=str(root), mode="agent", background=True,
                     prompt=prompt, files=["input.txt"], after_turn=after) as stream:
                return event(stream, "begin")  # observer disconnects; owner task may continue

        def record(api, item):
            return api("chat", id=item["id"], root=str(project))["turns"][-1]

        def reject(api, op, **payload):
            try:
                api(op, **payload)
            except HTTPError as error:
                assert error.code == 400
                with error:
                    return json.load(error)["error"]
            raise AssertionError(f"accepted stale {op}")

        def next_request(marker):
            messages, replies = model.requests.get(timeout=8)
            inputs.append(replies)
            assert marker in str(messages), messages
            return replies

        try:
            with engine(project) as (api, _):
                lead = task(api, project, "lead-task-restart-fixture")
                old_reply = next_request("lead-task-restart-fixture")
                dependent = task(api, project, "dependent-queued-draft", lead["turn_id"])
                tail = task(api, project, "tail-queued-draft", dependent["turn_id"])
                for member, prerequisite in ((dependent, lead), (tail, dependent)):
                    assert record(api, member)["waiting"] is True
                    assert any(row["turn_id"] == member["turn_id"] and row["waiting"] == prerequisite["turn_id"]
                               for row in api("runs"))
                    with api("watch", stream=True, id=member["id"], turn_id=member["turn_id"]) as stream:
                        assert event(stream, "begin")["turn_id"] == member["turn_id"]
                assert reject(api, "stop", run_chat=tail["id"], run_turn=lead["turn_id"]) == "This task has changed"
                assert model.requests.empty(), "queued work sent a provider request"
                if other_project:
                    # Stop the tail normally so a subsequent cold reconciliation only
                    # marks the actual orphan. Stop must not affect either predecessor.
                    assert api("stop", run_chat=tail["id"], run_turn=tail["turn_id"])
                    assert wait_for(lambda: record(api, tail).get("outcome")) == "failed"
                    assert record(api, dependent)["waiting"] and len(api("runs")) == 2
                pid.kill()
                assert pid.wait(timeout=8) != 0
                old_reply.put("Old process is gone.")

            with engine(other if other_project else project) as (api, url):
                if other_project:
                    assert api("init")["root"] == str(other)
                    assert reject(api, "chat", id=dependent["id"], root=str(other))
                    assert not api("runs") and model.requests.empty()
                    assert api("open", path=str(project), deferFiles=True)["root"] == str(project)
                    assert not api("runs")
                else:
                    # The predecessor can resume with the normal cold-start flow.
                    # Neither dependent may guess that a new run satisfies the old edge.
                    next_reply = next_request("lead-task-restart-fixture")
                    assert wait_for(lambda: any(row["id"] == lead["id"] for row in api("runs")))
                    replacement = record(api, lead)
                    assert replacement["steer_lineage"] == lead["turn_id"]
                    assert replacement["turn_id"] != lead["turn_id"]
                    assert all(row["id"] == lead["id"] for row in api("runs"))
                for member, prerequisite in ((dependent, lead), (tail, dependent)):
                    row = record(api, member)
                    assert row.get("waiting", False) is False and row.get("outcome"), (
                        "orphaned queued request after restart", row)
                    assert row["turn_id"] == member["turn_id"] and row["files"] == ["input.txt"]
                    assert row["prompt"] in ("dependent-queued-draft", "tail-queued-draft")
                    if other_project and member is tail:
                        assert row["outcome"] == "failed"
                    else:
                        assert row["outcome"] == "incomplete" and "did not start" in row["error"]
                        assert row["steps"] == [] and not row["usage"]
                        assert row["after_turn"] == prerequisite["turn_id"]
                assert model.requests.empty() and (project / "input.txt").read_text() == "Current task input\n"
                saved = [record(api, x) for x in (dependent, tail)]

                if not other_project:
                    next_reply.put(json.dumps({"tool": "read", "path": "input.txt"}))
                    next_request("Current task input").put("Prerequisite checked and finished.")
                    wait_for(lambda: not api("runs"))
                    completed = record(api, lead)
                    assert completed["outcome"] == "completed", completed
                    assert [step["kind"] for step in completed["steps"]] == ["read"]
                    assert [record(api, x) for x in (dependent, tail)] == saved
                for member in (dependent, tail):
                    for _ in range(2):
                        assert reject(api, "watch", id=member["id"], turn_id=member["turn_id"]) == "Task has finished"
                    assert len(api("chat", id=member["id"])["turns"]) == 1
                page = browser.new_page(viewport={"width": 1380, "height": 850})
                try:
                    page.set_default_timeout(10000)
                    page.goto(url)
                    expect(page.locator("#project")).to_have_attribute("title", str(project))
                    chat_action(page, "history", '.chatHead [data-do="history"]')
                    history = page.locator('#popup[data-menu="editorHistory"]')
                    expect(history).to_be_visible()
                    history.locator(f'[data-do="chat"][data-value="{dependent["id"]}"]').click()
                    expect(page.locator(".notice")).to_contain_text("did not start")
                    prompt = page.locator("#prompt")
                    prompt.fill("Unsent owner draft")
                    page.locator('.notice [data-do="resume"]').click()
                    expect(page.locator("#modal")).to_contain_text("Replace")
                    page.keyboard.press("Escape")
                    expect(prompt).to_have_value("Unsent owner draft")
                    prompt.fill("")
                    page.locator('.notice [data-do="resume"]').click()
                    assert "dependent-queued-draft" in prompt.input_value()
                    expect(page.locator("#attachments")).to_contain_text("input.txt")
                    assert not api("runs") and model.requests.empty()
                    assert [record(api, x) for x in (dependent, tail)] == saved
                finally:
                    page.close()

            with engine(project) as (api, _):
                assert [record(api, x) for x in (dependent, tail)] == saved
                assert all(row["id"] == lead["id"] for row in api("runs"))
                if other_project:  # lead never ran when its project was merely opened
                    next_request("lead-task-restart-fixture").put("Done.")
                    wait_for(lambda: not api("runs"))
                assert model.requests.empty()
        finally:
            for reply in inputs:
                reply.put("fixture cleanup")
            model.shutdown()


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("run without Python optimization")
    exe = Path(os.environ.get("EARAI_EXE", "target/release/earai")).resolve(strict=True)
    with sync_playwright() as pw:
        browser = (pw.chromium if os.environ.get("CHROMIUM") else pw.webkit).launch()
        try:
            for alternate in (False, True):
                check(exe, browser, alternate)
                print("PASS", "project open with exact Stop" if alternate else "cold resumed prerequisite",
                      "two different queue edges, no replay; saved drafts and repeat reconnects")
        finally:
            browser.close()
