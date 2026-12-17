"""A real engine and UI: delay or lose a follow-up ACK after the engine accepted it."""
from editor_controls import chat_action
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright

release = threading.Event()
calls = {"task-a": [], "task-b": []}


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        raw = json.dumps(body["messages"])
        name = next(key for key in calls if key in raw)
        calls[name].append(raw)
        if len(calls[name]) == 1:
            release.wait(30)
        data = json.dumps({"choices": [{"delta": {"content": "Finished " + name}, "finish_reason": "stop"}]})
        self.send_response(200)
        self.end_headers()
        try:
            self.wfile.write(f"data: {data}\n\ndata: [DONE]\n\n".encode())
        except (BrokenPipeError, ConnectionResetError):
            pass


def api(base, token, op, **args):
    request = Request(base + "api/" + op, data=json.dumps(args).encode(), headers={
        "X-EARAI": token, "Content-Type": "application/json"})
    with urlopen(request, timeout=6) as response:
        return json.load(response)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    (root / "example.txt").write_text("fixture\n")
    settings = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1",
                    model="fixture", language="en", memory=False, background_work=False)
    (home / "preferences.json").write_text(json.dumps({"settings": settings}))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        base, token = url.split("#")
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1320, "height": 820})
            page.set_default_timeout(12000)
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.add_init_script("""(() => {
              const fetch = window.fetch.bind(window);
              window.steers = [];
              window.fetch = async (path, options) => {
                if (path !== '/api/steer') return fetch(path, options);
                const request = JSON.parse(options.body);
                window.steers.push(request);
                const hold = window.holdNextSteer;
                window.holdNextSteer = false;
                const response = await fetch(path, options);
                if (hold) {
                  const ok = await new Promise(resolve => {window.openSteer = resolve});
                  window.openSteer = null;
                  if (!ok) throw Error('Simulated lost ACK');
                }
                return response;
              };
            })()""")
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')

            def prompt(text):
                page.fill("#prompt", text)
                page.press("#prompt", "Enter")

            def switch(chat_id):
                page.click(f'#runTabs [data-do="chat"][data-value="{chat_id}"]:visible')
                page.wait_for_selector(f'#runTabs [data-value="{chat_id}"][aria-current="true"]')
                page.wait_for_function("() => document.querySelector('#prompt').placeholder.includes('running task')")

            prompt("task-a")
            page.wait_for_function("() => document.querySelector('#prompt').placeholder.includes('running task')")
            a = api(base, token, "runs")[0]["id"]
            chat_action(page, 'new', '#new')
            prompt("task-b")
            page.wait_for_function("() => document.querySelector('#prompt').placeholder.includes('running task')")
            b = next(r["id"] for r in api(base, token, "runs") if r["id"] != a)
            switch(a)

            page.evaluate("window.holdNextSteer = true")
            prompt("first instruction")
            page.wait_for_function("() => Boolean(window.openSteer)")
            switch(b)
            page.evaluate("window.openSteer(true)")
            switch(a)
            assert page.input_value("#prompt") == ""

            page.evaluate("window.holdNextSteer = true")
            prompt("second instruction")
            page.wait_for_function("() => Boolean(window.openSteer)")
            switch(b)
            page.evaluate("window.openSteer(false)")
            switch(a)
            assert page.input_value("#prompt") == "second instruction"
            page.press("#prompt", "Enter")
            page.wait_for_function("() => !document.querySelector('#prompt').value")
            steers = page.evaluate("window.steers")
            assert len(steers) == 3 and steers[1]["message_id"] == steers[2]["message_id"], steers
            assert all(item["id"] == a and item["turn_id"] == steers[0]["turn_id"] for item in steers)

            page.evaluate("window.holdNextSteer = true")
            prompt("third instruction")
            page.wait_for_function("() => Boolean(window.openSteer)")
            page.fill("#prompt", "separate newer draft")
            switch(b)
            page.evaluate("window.openSteer(true)")
            switch(a)
            assert page.input_value("#prompt") == "separate newer draft"

            page.evaluate("window.holdNextSteer = true")
            prompt("obsolete instruction")
            page.wait_for_function("() => Boolean(window.openSteer)")
            page.fill("#prompt", "obsolete instruction, edited")
            page.evaluate("window.openSteer(false)")
            page.wait_for_selector("#steer:enabled")
            assert page.input_value("#prompt") == "obsolete instruction, edited"
            assert page.locator("#toast:visible").count() == 0
            page.press("#prompt", "Enter")
            page.wait_for_function("() => !document.querySelector('#prompt').value")
            sent = page.evaluate("window.steers.slice(-2)")
            assert sent[0]["message_id"] != sent[1]["message_id"], sent
            assert sent[1]["text"] == "obsolete instruction, edited"

            release.set()
            page.wait_for_selector('.prose:has-text("Finished task-a")')
            assert page.locator(".followup").count() == 5
            assert "second instruction" in page.locator(".followup").nth(1).inner_text()
            assert not errors, errors
            browser.close()
    finally:
        release.set()
        proc.terminate()
        proc.wait(timeout=10)
print("Follow-up ACK across chat switches PASS")
