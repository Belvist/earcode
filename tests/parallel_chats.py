"""Exercise two real UI tasks, provider retries, conflicting writes and cold restart."""
from editor_controls import chat_action
import json
import os
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright

calls = {}
gates = {key: threading.Event() for key in ("design", "logic", "cold1", "cold2", "stop")}
race = threading.Barrier(2, timeout=15)
read = {"tool": "read", "path": "a.txt"}
edit = {"tool": "edit", "path": "a.txt", "old": "before", "new": "after"}
plan = {"tool": "plan", "items": ["Inspect fixture", "Check result"]}


def native(name, args, index=0):
    return {"index": index, "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def event(self, delta, reason):
        data = json.dumps({"choices": [{"delta": delta, "finish_reason": reason}]})
        self.wfile.write(f"data: {data}\n\n".encode())
        self.wfile.flush()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        text = json.dumps(body["messages"], ensure_ascii=False)
        key = next(k for k in (*gates, "race1", "race2", "retry", "reconnect") if "case-" + k in text)
        calls.setdefault(key, []).append(body)
        n = len(calls[key])
        self.send_response(200)
        self.end_headers()
        try:
            if key == "reconnect":
                reply = "Provider recovered."
            elif key == "design":
                if n == 1:
                    self.event({"content": "Inspecting the fixture.", "tool_calls": [native("read", {"path": "a.txt"})]}, "tool_calls")
                    return
                if n == 4:
                    self.event({"reasoning_content": "fixture only\n" * 180}, None)
                    gates[key].wait(45)
                reply = {2: plan, 3: {"tool": "list"}, 4: {**read, "path": "b.txt", "update": "Checking the second file."},
                         5: {**plan, "done": 2}}.get(n, "Design finished.")
            elif key == "logic":
                reply = ({"tool": "share", "text": "Use the existing layout"} if n == 1
                         else edit if n == 2 else "Logic finished.")
            elif key == "retry":
                if n == 1:
                    self.event({"tool_calls": [native("edit", edit), native("edit", edit, 1)]}, "tool_calls")
                    return
                reply = {2: "Opening the fixture.\n" + json.dumps(edit), 3: read}.get(n, "Retry finished.")
            elif key.startswith("race"):
                if n == 2:
                    race.wait()
                reply = {**edit, "new": key} if n == 1 else "Commit."
            else:
                if n == 1:
                    gates[key].wait(45)
                reply = "Resumed."
            self.event({"content": reply if isinstance(reply, str) else json.dumps(reply)}, "stop")
            self.wfile.write(b"data: [DONE]\n\n")
        except (ConnectionResetError, BrokenPipeError):
            pass


def start():
    global proc, base, token, url
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    url = proc.stdout.readline().strip()
    base, token = url.split("#")


def api(op, **args):
    req = Request(base + "api/" + op, data=json.dumps(args).encode(),
                  headers={"X-EARAI": token, "Content-Type": "application/json"})
    with urlopen(req, timeout=15) as res:
        if op == "send":
            return next(json.loads(line)["id"] for line in res if line.strip())
        return json.load(res)


def rejected(op, **args):
    try:
        api(op, **args)
    except HTTPError as error:
        assert error.code == 400
        return
    raise AssertionError(f"Unexpected success for {op}")


def until(condition):
    deadline = time.monotonic() + 18
    while not condition():
        if time.monotonic() > deadline:
            raise AssertionError((api("runs"), {k: len(v) for k, v in calls.items()}))
        time.sleep(.05)


def turn(cid):
    return api("chat", id=cid)["turns"][-1]


def connect_during_retry(server):
    # The reserved loopback socket is bound but deliberately not listening.
    req = Request(base + "api/send", data=json.dumps(dict(prompt="case-reconnect", background=True)).encode(),
                  headers={"X-EARAI": token, "Content-Type": "application/json"})
    with urlopen(req, timeout=15) as stream:
        for line in stream:
            if not line.strip():
                continue
            event = json.loads(line)
            if event["event"] == "retry":
                assert event["reason"] == "connect" and event["delay"] == 2 and event["budget"] == 8
                server.server_activate()
                threading.Thread(target=server.serve_forever, daemon=True).start()
            if event["event"] == "end":
                turn = event["chat"]["turns"][-1]
                assert turn["outcome"] == "completed" and turn["answer"] == "Provider recovered."
                return
    raise AssertionError("Lost task while reconnecting")


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(
        ("127.0.0.1", 0), Model, bind_and_activate=False) as server:
    server.server_bind()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    target = root / "a.txt"
    target.write_text("before\n")
    (root / "b.txt").write_text("sample\n")
    cfg = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1", model="fixture",
               language="en", memory=False, auto_resume=True, background_work=False)
    (home / "preferences.json").write_text(json.dumps({"settings": cfg}))
    start()
    try:
        connect_during_retry(server)
        with sync_playwright() as pw:
            browser = (pw.firefox if os.getenv("FIREFOX") else pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1320, "height": 820})
            page.set_default_timeout(12000)
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            if page.locator("#linkTasks").is_visible():
                page.click("#linkTasks")
            else:
                page.click("#editorCommands")
                page.click('#popup [data-do="linkTasks"]')
            assert page.locator("#linkTasks").get_attribute("aria-pressed") == "true"
            page.fill("#prompt", "case-design")
            page.press("#prompt", "Enter")
            page.click(".thinking > summary")
            # The browser dispatches details.toggle asynchronously. Measure
            # after the lazy content actually exists, even under CI load.
            page.wait_for_function("""() => {
                const pre = document.querySelector('.thinking[open] pre')
                return pre && pre.textContent.includes('fixture only')
            }""")
            assert page.eval_on_selector(".thinking pre", "e => e.scrollHeight > e.clientHeight && e.clientHeight <= 225")
            assert page.locator(".progressNote").inner_text() == "Inspecting the fixture."
            assert page.locator(".analysisGroup").count() == 1
            assert page.locator(".analysisGroup").evaluate("e => !e.open && e.offsetHeight <= 34")
            page.click("#taskStatus > summary")
            assert "Inspect fixture" in page.inner_text("#taskStatus")
            page.screenshot(path=".preview/parallel-chats.png")
            design = api("runs")[0]["id"]
            page.fill("#prompt", "keep my draft")
            chat_action(page, 'new', '#new')
            page.fill("#prompt", "case-logic")
            page.press("#prompt", "Enter")
            page.wait_for_selector(".review")
            assert len(api("runs")) == 2
            logic = next(r["id"] for r in api("runs") if r["id"] != design)
            page.click(f'#runTabs [data-do="chat"][data-value="{design}"]:visible')
            page.wait_for_selector(".thinking")
            assert page.input_value("#prompt") == "keep my draft"
            gates["design"].set()
            page.wait_for_selector('.prose:has-text("Design finished.")')
            assert len(api("runs")) == 1
            assert "Use the existing layout" in json.dumps(calls["design"][-1])
            assert "fixture only" not in json.dumps(turn(design))
            assert page.locator(".progressNote").count() == 2
            page.click(f'#runTabs [data-do="chat"][data-value="{logic}"]:visible')
            page.wait_for_selector(".review")
            assert not errors, errors
            page.close()
            page = browser.new_page()
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.set_default_timeout(12000)
            page.add_init_script(r"""(() => {
              const fetch = window.fetch.bind(window);
              window.testWatches = [];
              window.testSends = 0;
              window.fetch = async (path, options) => {
                if (path === '/api/send') window.testSends++;
                const watching = path === '/api/watch';
                const first = watching && !window.testWatches.length;
                if (watching) window.testWatches.push(JSON.parse(options.body));
                const response = await fetch(path, options);
                if (!first || !response.ok) return response;
                const reader = response.body.getReader();
                const decoder = new TextDecoder();
                const encoder = new TextEncoder();
                let partial = '';
                return new Response(new ReadableStream({
                  async pull(controller) {
                    const {done, value} = await reader.read();
                    if (done) return controller.close();
                    partial += decoder.decode(value, {stream: true});
                    const lines = partial.split('\n');
                    partial = lines.pop();
                    for (const line of lines) {
                      controller.enqueue(encoder.encode(line + '\n'));
                      if (line.trim() && JSON.parse(line).event === 'review') {
                        controller.close();
                        await reader.cancel();
                        return;
                      }
                    }
                  }
                }));
              };
            })()""")
            page.goto(url)
            page.wait_for_selector("[data-do=reconnectRun]")
            assert page.locator("[data-do=resume]").count() == 0
            assert page.evaluate("window.testWatches.length") == 1
            assert page.evaluate("window.testSends") == 0
            same_turn = turn(logic)["turn_id"]
            rejected("watch", id=logic, turn_id="different-turn")
            page.fill("#prompt", "keep this draft while reconnecting")
            page.click("[data-do=reconnectRun]")
            page.wait_for_selector(".review")
            watches = page.evaluate("window.testWatches")
            assert len(watches) == 2 and all(
                w["id"] == logic and w["turn_id"] == same_turn for w in watches
            ), watches
            assert page.evaluate("window.testSends") == 0
            assert page.input_value("#prompt") == "keep this draft while reconnecting"
            assert [r["id"] for r in api("runs")] == [logic]
            page.click(".review [data-do=approve]")
            page.wait_for_selector('.prose:has-text("Logic finished.")')
            assert target.read_text() == "after\n"
            page.click(".editLink")
            assert "a.txt" in page.inner_text(".changes")
            assert not errors, errors
            browser.close()
        target.write_text("before\n")
        retry = api("send", prompt="case-retry", background=True)
        until(lambda: not api("runs"))
        assert "tools" not in calls["retry"][1] and target.read_text() == "before\n"
        steps = turn(retry)["steps"]
        assert [s["kind"] for s in steps] == ["progress", "read"], steps
        assert steps[0]["result"] == "Opening the fixture."
        ids = [api("send", prompt="case-race" + i, background=True, autonomous=True, allow_untested=True, root=str(root)) for i in "12"]
        until(lambda: not api("runs"))
        outcomes = [turn(cid)["outcome"] for cid in ids]
        assert sorted(outcomes) == ["completed", "conflict"], outcomes
        assert target.read_text().strip() == "race" + str(1 + outcomes.index("completed"))
        cold = [api("send", prompt="case-cold" + i, background=True) for i in "12"]
        until(lambda: "cold1" in calls and "cold2" in calls)
        stopped = api("send", prompt="case-stop", background=True)
        until(lambda: "stop" in calls)
        rejected("send", prompt="case-stop", background=True)
        rejected("stop")
        rejected("stop", run_chat=cold[0], run_turn=turn(cold[1])["turn_id"])
        api("stop", run_chat=stopped, run_turn=turn(stopped)["turn_id"])
        until(lambda: {j["id"] for j in api("runs")} == set(cold))
        assert turn(stopped)["outcome"] == "failed"
        proc.kill()
        proc.wait()
        start()
        until(lambda: all(turn(cid).get("resume_count") == 1 and turn(cid).get("outcome") for cid in cold))
        assert all(turn(cid)["answer"] == "Resumed." for cid in cold)
        assert len(calls["logic"]) == 3 and len(calls["stop"]) == 1
        print("Parallel chats PASS: provider restart, notes, bounded display, drafts, replay, approvals, retry, CAS conflict, cold restart")
    finally:
        for gate in gates.values():
            gate.set()
        proc.terminate()
        proc.wait()
        if "reconnect" in calls:
            server.shutdown()
