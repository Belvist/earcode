"""A detached agent's approved editor open must not affect the selected chat."""
from editor_controls import chat_action
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen

from playwright.sync_api import expect, sync_playwright

release = threading.Event()
calls_a = 0


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        global calls_a
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if "task-a" in json.dumps(body["messages"]):
            calls_a += 1
            content = (json.dumps({"tool": "show_file", "action": "editor", "path": "a.txt", "line": 1})
                       if calls_a == 1 else "Finished A")
        else:
            release.wait(25)
            content = "Finished B"
        data = json.dumps({"choices": [{"delta": {"content": content}, "finish_reason": "stop"}]})
        self.send_response(200)
        self.end_headers()
        try:
            self.wfile.write(f"data: {data}\n\ndata: [DONE]\n\n".encode())
        except (BrokenPipeError, ConnectionResetError):
            pass


def runs(base, token):
    request = Request(base + "api/runs", data=b"{}", headers={
        "X-EARAI": token, "Content-Type": "application/json"})
    with urlopen(request, timeout=6) as response:
        return json.load(response)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    (root / "a.txt").write_text("A source\n")
    (root / "b.txt").write_text("B source\n")
    (home / "preferences.json").write_text(json.dumps({"settings": dict(
        endpoint=f"http://127.0.0.1:{server.server_port}/v1", model="fixture",
        language="en", memory=False, background_work=False)}))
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
              window.fetch = async (path, options) => {
                const response = await fetch(path, options);
                if (path === '/api/read' && window.holdAgentRead &&
                    JSON.parse(options.body).path === 'a.txt') {
                  const success = await new Promise(resolve => {window.releaseAgentRead = resolve});
                  window.holdAgentRead = false;
                  window.releaseAgentRead = null;
                  if (!success) throw Error('Late read failed');
                }
                return response;
              };
            })()""")
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            page.click('#tree [data-value="b.txt"]')
            b_tab = page.locator('#drawer #tabs [data-do="tab"][data-value="b.txt"][aria-pressed="true"]')
            editor = page.locator("#drawer .cm-content")
            messages = page.locator("#messages .user .userPrompt")
            expect(b_tab).to_be_visible()
            expect(editor).to_be_visible()
            expect(editor.locator(".cm-line").first).to_have_text("B source")
            page.click('#drawer [data-do="edit"]')
            editor.press("Home")
            page.keyboard.insert_text("unsaved B ")
            expect(editor.locator(".cm-line").first).to_have_text("unsaved B B source")
            draft = editor.inner_text()

            page.fill("#prompt", "task-b")
            page.press("#prompt", "Enter")
            page.wait_for_function("() => document.querySelector('#prompt').placeholder.includes('running task')")
            chat_b = runs(base, token)[0]["id"]
            chat_action(page, 'new', '#new')
            page.fill("#prompt", "task-a")
            page.press("#prompt", "Enter")
            page.wait_for_selector(".review [data-do=approve]")
            page.evaluate("window.holdAgentRead = true")
            page.click(".review [data-do=approve]")
            page.wait_for_function("() => Boolean(window.releaseAgentRead)")

            b_run = f'#runTabs [data-do="chat"][data-value="{chat_b}"]'
            page.click(b_run)
            expect(messages.filter(has_text="task-b")).to_be_visible()
            expect(b_tab).to_be_visible()
            page.evaluate("""async ok => {
              window.releaseAgentRead(ok);
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }""", not os.getenv("FAIL_READ"))
            expect(b_tab).to_be_visible()
            expect(editor).to_be_visible()
            assert editor.inner_text() == draft
            assert page.locator('#tabs [data-value="a.txt"]').count() == 0
            assert page.locator("#toast:visible").count() == 0
            expect(messages.filter(has_text="task-b")).to_be_visible()
            expect(messages.filter(has_text="task-a")).to_have_count(0)
            assert (root / "b.txt").read_text() == "B source\n"
            assert not errors, errors
            browser.close()
    finally:
        release.set()
        proc.terminate()
        proc.wait(timeout=10)
print("Detached show-file read PASS")
