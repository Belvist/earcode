"""Keep review Lab cancellation bound to its original run after detaching the chat."""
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
        self.rfile.read(int(self.headers["Content-Length"]))
        edit = json.dumps({"tool": "edit", "path": "sample.py", "old": "price = 80", "new": "price = 81"})
        event = json.dumps({"choices": [{"delta": {"content": edit}, "finish_reason": "stop"}]})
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
    (root / "sample.py").write_text("price = 80\n")
    (home / "preferences.json").write_text(json.dumps({"settings": dict(
        endpoint=f"http://127.0.0.1:{server.server_port}/v1", model="fixture",
        runtime="python", language="en", memory=False, background_work=False)}))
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
              const json = body => new Response(JSON.stringify(body));
              window.labCalls = [];
              window.fetch = async (path, options) => {
                if (path === '/api/lab_info') return json({auto: 'python', required: false, images: [
                  {key: 'python', available: true, command: 'python -m unittest', image: 'fixture'}
                ]});
                if (path === '/api/lab_run' || path === '/api/lab_stop') {
                  window.labCalls.push({path, body: JSON.parse(options.body)});
                  if (window.labCalls.length === 1)
                    return new Promise((_, reject) => {window.endFirstComparison = reject});
                  if (window.labCalls.length === 2)
                    return new Promise((_, reject) => {window.finishDelayedStop = reject});
                  if (path === '/api/lab_run') return new Promise(() => {});
                  return json(true);
                }
                const response = await fetch(path, options);
                if (path !== '/api/send' || !response.ok) return response;
                const reader = response.body.getReader();
                let ended = false;
                return new Response(new ReadableStream({
                  start(controller) {
                    window.detachRun = () => {
                      ended = true;
                      controller.close();
                      return reader.cancel();
                    };
                  },
                  async pull(controller) {
                    const {done, value} = await reader.read();
                    if (ended) return;
                    if (done) controller.close();
                    else controller.enqueue(value);
                  }
                }));
              };
            })()""")
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            page.fill("#prompt", "Adjust price")
            page.press("#prompt", "Enter")
            review = page.locator(".review .labCompare")
            review_id = review.get_attribute("data-value")
            review.click()
            page.click("#labRun:enabled")
            page.wait_for_function("() => Boolean(window.endFirstComparison)")
            page.click("#labStop")
            page.wait_for_function("() => Boolean(window.finishDelayedStop)")
            page.evaluate("window.endFirstComparison(Error('First comparison ended'))")
            page.click("#labRun:enabled")
            page.wait_for_function("() => window.labCalls.length === 3")
            page.evaluate("""async () => {
              window.finishDelayedStop(Error('Late stop from the first comparison'));
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }""")
            assert page.locator("#modalError:visible").count() == 0
            page.evaluate("window.detachRun()")
            page.wait_for_selector("[data-do=reconnectRun]")
            page.click("#labStop")
            page.wait_for_function("() => window.labCalls.length === 4")
            page.click('#lab [data-do="close"]')
            page.wait_for_function("() => window.labCalls.length === 5")
            first, first_stop, start, stop, close = page.evaluate("window.labCalls")
            assert first["path"] == start["path"] == "/api/lab_run"
            assert first_stop["path"] == stop["path"] == close["path"] == "/api/lab_stop"
            keys = ("id", "run_chat", "run_turn", "root", "lab_run_id")
            assert start["body"]["id"] == first["body"]["id"] == review_id
            assert all(start["body"][key] for key in keys)
            assert all(first["body"][key] == first_stop["body"][key] for key in keys)
            assert first["body"]["lab_run_id"] != start["body"]["lab_run_id"]
            assert all(start["body"][key] == stop["body"][key] == close["body"][key] for key in keys)
            assert not errors, errors
            browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
print("Review Lab modal scope PASS")
