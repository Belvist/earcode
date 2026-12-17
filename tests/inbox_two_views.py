"""An already-open idle owner view discovers a later background review in another view."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright


class Model(BaseHTTPRequestHandler):
    calls = 0
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        Model.calls += 1
        reply = ("Done." if Model.calls > 1 else
                 json.dumps({"tool": "edit", "path": "example.py", "old": "price = 80", "new": "price = 81"}))
        event = json.dumps({"choices": [{"delta": {"content": reply}, "finish_reason": "stop"}]})
        data = ("data: " + event + "\n\ndata: [DONE]\n\n").encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    source = root / "example.py"
    source.write_text("price = 80\n")
    (home / "preferences.json").write_text(json.dumps({"settings": {
        "language": "en", "model": "fixture", "endpoint": f"http://127.0.0.1:{server.server_port}/v1",
        "memory": False, "background_work": False,
    }}))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        base, token = url.split("#")
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            a = browser.new_page(viewport={"width": 1320, "height": 820})
            b = browser.new_page(viewport={"width": 1320, "height": 820})
            errors, watches, sends = [], [], []
            for page in (a, b):
                page.set_default_timeout(12000)
                page.on("pageerror", lambda error: errors.append(str(error)))
                page.on("request", lambda request:
                        sends.append(request.post_data_json) if request.url.endswith("/api/send") else None)
            a.on("request", lambda request:
                 watches.append(request.post_data_json) if request.url.endswith("/api/watch") else None)
            # Headless engines differ in visibility for open pages. Exercise both
            # states explicitly, independently of which wrapper page is foreground.
            a.add_init_script("""(() => {
              window.inboxReads = 0;
              window.mockHidden = false;
              Object.defineProperty(document, 'hidden', {get: () => window.mockHidden});
              const fetch = window.fetch.bind(window);
              window.fetch = (url, options) => {
                if (url === '/api/runs') window.inboxReads++;
                return fetch(url, options);
              };
              window.setMockHidden = value => {
                window.mockHidden = value;
                document.dispatchEvent(new Event('visibilitychange'));
              };
            })()""")
            a.goto(url)
            a.wait_for_selector("#status.online", state='attached')
            a.wait_for_function("() => window.inboxReads > 0")
            a.fill("#prompt", "Keep this draft in the first view")
            assert a.locator("#runTabs").is_hidden()
            assert a.locator("#runTabs").bounding_box() is None
            assert a.locator("#shell.code-only #codeDeck").is_visible()

            b.goto(url)
            b.wait_for_selector("#status.online", state='attached')
            b.fill("#prompt", "Prepare the price edit")
            b.press("#prompt", "Enter")
            b.wait_for_selector(".review [data-do=approve]")
            review = b.locator(".review [data-do=approve]").get_attribute("data-value")
            inbox = a.locator("#runTabs button:has(b)")
            inbox.wait_for()
            assert a.locator("#shell.code-only #codeDeck").is_visible()
            assert len(sends) == 1 and not watches
            assert a.locator(".review").count() == 0
            assert a.input_value("#prompt") == "Keep this draft in the first view"
            assert a.locator("#prompt").evaluate("(el) => document.activeElement === el")

            a.evaluate("window.setMockHidden(true)")
            hidden_count = a.evaluate("window.inboxReads")
            a.wait_for_timeout(1850)
            assert a.evaluate("window.inboxReads") == hidden_count
            a.evaluate("window.setMockHidden(false)")
            a.wait_for_function("n => window.inboxReads > n", arg=hidden_count, timeout=1000)

            run_id = inbox.get_attribute("data-value")
            inbox.click()
            a.wait_for_selector(f'.review [data-do=approve][data-value="{review}"]')
            assert b.locator(f'.review [data-do=approve][data-value="{review}"]').is_visible()
            assert len(sends) == 1 and len(watches) == 1 and watches[0]["id"] == run_id
            req = Request(base + "api/chat", data=json.dumps({"id": run_id}).encode(),
                          headers={"X-EARAI": token, "Content-Type": "application/json"})
            with urlopen(req, timeout=5) as response:
                assert watches[0]["turn_id"] == json.load(response)["turns"][-1]["turn_id"]
            assert source.read_text() == "price = 80\n"
            assert not errors, errors
            browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
print("Idle owner inbox discovers another view's exact review PASS")
