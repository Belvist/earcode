"""A delayed review failure can only restore controls on its original card."""
from editor_controls import chat_action, command
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from playwright.sync_api import sync_playwright


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        path = "a.py" if b"task-a" in raw else "b.py"
        text = json.dumps({"tool": "edit", "path": path, "old": "price = 80", "new": "price = 81"})
        event = json.dumps({"choices": [{"delta": {"content": text}, "finish_reason": "stop"}]})
        payload = ("data: " + event + "\n\ndata: [DONE]\n\n").encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    for path in ("a.py", "b.py"):
        (root / path).write_text("price = 80\n")
    settings = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1", model="fixture",
                    runtime="python", language="en", memory=False, background_work=False)
    (home / "preferences.json").write_text(json.dumps({
        "settings": settings, "lab_required": [str(root)],
    }))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1320, "height": 820})
            page.set_default_timeout(12000)
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.add_init_script("""(() => {
              const fetch = window.fetch.bind(window);
              window.decisions = [];
              window.reviewErrors = [];
              window.fetch = (path, options) => {
                if (path !== '/api/review') return fetch(path, options);
                const index = window.decisions.push(JSON.parse(options.body)) - 1;
                return new Promise(resolve => {
                  window.reviewErrors[index] = message =>
                    resolve(new Response(JSON.stringify({error:message}), {status:400}));
                });
              };
            })()""")
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            deny = page.locator('.review [data-do="deny"]')
            approve = page.locator('.review [data-do="approve"]')
            compare = page.locator('.review [data-do="lab"]')
            page.fill("#prompt", "task-a")
            page.press("#prompt", "Enter")
            page.wait_for_selector('.review:has-text("a.py")')
            review_a = deny.get_attribute("data-value")
            deny.click()
            page.wait_for_function("() => Boolean(window.reviewErrors[0])")
            chat_action(page, 'new', '#new')
            page.wait_for_selector("#reviewNotice", state="hidden")
            assert page.locator("#changeButton .reviewDot").is_hidden()
            page.fill("#prompt", "task-b")
            page.press("#prompt", "Enter")
            page.wait_for_selector('.review:has-text("b.py")')
            review_b = deny.get_attribute("data-value")
            assert not page.locator("#reviewNotice").evaluate("el => el.hidden")
            command(page, 'changes', '#changeButton')
            assert page.locator('.review:has-text("b.py")').evaluate("(el) => el === document.activeElement")
            assert page.evaluate("window.decisions.length") == 1
            assert approve.is_disabled() and not compare.is_disabled()
            deny.click()
            page.wait_for_function("() => Boolean(window.reviewErrors[1])")
            assert deny.is_disabled() and compare.is_disabled()
            page.evaluate("""async () => {
              window.reviewErrors[0]('Late error from A');
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }""")
            assert page.locator("#toast:visible").count() == 0
            assert deny.is_disabled() and approve.is_disabled() and compare.is_disabled()
            page.evaluate("window.reviewErrors[1]('Current error from B')")
            page.wait_for_selector('#toast:has-text("Current error from B")')
            assert not deny.is_disabled() and approve.is_disabled() and not compare.is_disabled()
            first, second = page.evaluate("window.decisions")
            assert first["id"] == review_a and second["id"] == review_b and review_a != review_b
            assert first["run_chat"] != second["run_chat"] and first["run_turn"] != second["run_turn"]
            assert (root / "a.py").read_text() == (root / "b.py").read_text() == "price = 80\n"
            assert not errors, errors
            browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
print("Review failure isolation across chats PASS")
