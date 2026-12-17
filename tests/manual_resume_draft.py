"""Real loopback Agent: manual Continue preserves an undispatched follow-up for owner review."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
from queue import Queue
import subprocess
import tempfile
import threading
from urllib.request import Request, urlopen

from playwright.sync_api import expect, sync_playwright


calls, provider_finished = Queue(), Queue()


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        reply = Queue()
        calls.put((body, reply))
        text, reason = reply.get(timeout=15)
        event = {"choices": [{"delta": {"content": text}, "finish_reason": reason}]}
        try:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.wfile.write(("data: " + json.dumps(event) + "\n\ndata: [DONE]\n\n").encode())
        except (BrokenPipeError, ConnectionResetError):
            pass
        finally:
            provider_finished.put(text)


with (tempfile.TemporaryDirectory() as tmp,
      ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider,
      sync_playwright() as pw):
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    base = Path(tmp).resolve()
    root, home = base / "workspace", base / "profile"
    root.mkdir()
    home.mkdir()
    (home / "preferences.json").write_text(json.dumps({"settings": {
        "language": "en", "mode": "agent", "model": "fixture", "memory": False,
        "background_work": False, "endpoint": f"http://127.0.0.1:{provider.server_port}/v1",
    }}))
    env = {**os.environ, "EARAI_HOME": str(home)}
    env.pop("EARAI_API_KEY", None)
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env=env, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        base_url, token = url.split("#")

        def api(op, **args):
            req = Request(base_url + "api/" + op, data=json.dumps(args).encode(),
                          headers={"X-EARAI": token, "Content-Type": "application/json"})
            with urlopen(req, timeout=6) as response:
                return json.load(response)

        browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
        page = browser.new_page(viewport={"width": 1320, "height": 820})
        page.set_default_timeout(10000)
        sends = []
        page.on("request", lambda r: sends.append(r.post_data_json) if r.url.endswith("/api/send") else None)
        page.goto(url)
        page.wait_for_selector("#status.online", state='attached')
        prompt = page.locator("#prompt")
        original = "Review fixture without changing files."
        delivered = "Delivered marker from earlier attempt."
        skipped = "Undispatched marker from interrupted attempt."

        def submit(text):
            prompt.fill(text)
            prompt.press("Enter")
            expect(prompt).to_have_value("")

        submit(original)
        _, first = calls.get(timeout=10)
        expect(prompt).to_have_attribute("placeholder", "Update the running task…")
        submit(delivered)
        first.put(("Earlier answer.", "stop"))
        body, second = calls.get(timeout=10)
        assert delivered in json.dumps(body["messages"])
        submit(skipped)
        assert skipped not in json.dumps(body["messages"])
        # Keep the provider blocked so the accepted follow-up remains queued.
        page.locator("#send").click()
        resume = page.locator('.notice [data-do="resume"]')
        expect(resume).to_be_visible()
        latest = api("list")[0]["id"]
        turn = api("chat", id=latest)["turns"][-1]
        assert turn["outcome"] == "failed"
        expect(page.locator('#taskLifecycle')).to_have_attribute('data-phase', 'stopped')
        expect(page.locator('#taskLifecycleLabel')).to_have_text('Task stopped')
        steps = [(s["state"], s["result"]) for s in turn["steps"] if s["kind"] == "instruction"]
        assert steps == [("ok", delivered), ("skipped", skipped)], steps
        assert calls.empty()
        second.put(("Late provider reply.", "stop"))
        assert provider_finished.get(timeout=8) == "Earlier answer."
        assert provider_finished.get(timeout=8) == "Late provider reply."
        assert api("chat", id=latest)["turns"][-1] == turn
        expect(page.get_by_text("Late provider reply.", exact=True)).to_have_count(0)
        history = page.locator(".followup").filter(has_text=skipped)
        expect(history).to_contain_text("Not delivered to the model")
        resume.click()
        expect(prompt).to_have_value("Resume this task. First check current files and unfinished steps.\n\n"
                                     + original + "\n\n" + delivered + "\n\n" + skipped)
        expect(page.locator("#toast")).to_contain_text("Follow-ups not delivered to the model are included in the draft for your review")
        expect(history).to_be_visible()
        assert len(sends) == 1 and calls.empty() and len(api("chat", id=latest)["turns"]) == 1
        browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=5)
print("manual continuation draft keeps accepted follow-ups and explains prior non-delivery, without resending")
