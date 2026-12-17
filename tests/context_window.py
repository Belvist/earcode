"""A model with a large training window, a smaller slot and a real context rejection."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen
from urllib.error import HTTPError

from playwright.sync_api import sync_playwright


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        body = {"data": [{"id": "slot", "context_length": 131072,
                          "meta": {"n_ctx": "8192", "n_ctx_train": 1048576}},
                         {"id": "cold", "meta": {"n_ctx_train": 262144}}]}
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        calls.append(data)
        n = len(calls)
        if n == 9:
            waiting.set()
            proceed.wait(timeout=12)
        if n == 5:
            self.send_response(400)
            self.end_headers()
            self.wfile.write(b'{"error":{"code":"context_length_exceeded"}}')
            return
        if n == 1:
            reply = {"tool": "plan", "items": ["Inspect modules", "Check compatibility"], "done": 0}
        elif n <= 11:
            reply = {"tool": "read", "path": f"module{n}.py"}
        elif n == 12:
            reply = {"tool": "plan", "items": ["Inspect modules", "Check compatibility"], "done": 2}
        else:
            reply = "Compatibility checked."
        text = json.dumps(reply) if isinstance(reply, dict) else reply
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        body = {"choices": [{"delta": {"content": text}, "finish_reason": "stop"}]}
        self.wfile.write(f"data: {json.dumps(body)}\n\ndata: [DONE]\n\n".encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider:
    root, profile = Path(tmp).resolve() / "demo", Path(tmp) / "profile"
    root.mkdir()
    profile.mkdir()
    for i in range(2, 12):
        (root / f"module{i}.py").write_text(f"# evidence-{i}!\n" + "# value example with a long annotation\n" * 78)
    calls = []
    waiting, proceed = threading.Event(), threading.Event()
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    prefs = profile / "preferences.json"
    prefs.write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{provider.server_port}/v1", "model": "slot",
        "language": "en", "context_auto": True, "context_limit": 65536,
        "max_tokens": 1024, "compact": True, "memory": False, "background_work": False,
    }}))
    app = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                           env={**os.environ, "EARAI_HOME": str(profile)}, stdout=subprocess.PIPE, text=True)
    try:
        url = app.stdout.readline().strip()
        base, token = url.split("#")

        def api(op, **args):
            request = Request(base + "api/" + op, json.dumps(args).encode(),
                              {"X-EARAI": token, "Content-Type": "application/json"})
            with urlopen(request, timeout=8) as response:
                return json.load(response)

        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1200, "height": 740})
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.set_default_timeout(12000)
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            assert "8,192" in page.inner_text("#context"), page.inner_text("#context")
            status = api("status")
            assert status["context"] == 8192 and status["trained"] == 1048576
            assert status["source"] == "runtime" and "context" not in status["model_info"][1]
            page.fill("#prompt", "Inspect modules and check compatibility. Keep API v7.")
            page.press("#prompt", "Enter")
            assert waiting.wait(timeout=8)
            run, = api("runs")
            try:
                api("compact", id=run["id"], turn_id="stale")
                raise AssertionError("stale request accepted")
            except HTTPError as error:
                assert error.code == 400
            page.click("#context")
            page.click('[data-do="compactTask"]')
            page.wait_for_selector("#toast:has-text('Compaction queued')")
            proceed.set()
            page.wait_for_selector('.prose:has-text("Compatibility checked.")')
            assert len(calls) == 13, len(calls)
            assert len(json.dumps(calls[5]["messages"])) < len(json.dumps(calls[4]["messages"]))
            assert "evidence-2!" not in json.dumps(calls[5]["messages"])
            assert "evidence-4!" in json.dumps(calls[5]["messages"])
            assert all("Keep API v7" in json.dumps(q["messages"]) for q in calls)
            assert calls[5]["max_tokens"] < calls[4]["max_tokens"]
            assert "evidence-8!" in json.dumps(calls[8]["messages"])
            assert "evidence-8!" not in json.dumps(calls[9]["messages"])
            assert "evidence-9!" in json.dumps(calls[9]["messages"])
            assert "evidence-11!" in json.dumps(calls[11]["messages"])
            assert "Inspect modules" in json.dumps(calls[11]["messages"])
            assert page.locator(".compactInfo summary").count() == 1
            assert not page.locator(".observations .step").count()
            page.click(".analysisGroup summary")
            page.wait_for_selector(".observations .step")
            assert page.locator(".observations .step").count() == 9
            assert api("init")["settings"]["max_tokens"] == 1024
            if os.getenv("EARAI_SHOT"):
                page.click(".analysisGroup > summary")
                page.screenshot(path=os.environ["EARAI_SHOT"])
            # Long transcripts are paged. Loading older turns must keep
            # the original transcript and the correct final answer.
            for i in range(18):
                page.fill("#prompt", f"Explain module {i}")
                page.press("#prompt", "Enter")
                page.wait_for_function("""n => {
                    const last = document.querySelector('#messages .turn:last-child')
                    return last && last.querySelector('.user').textContent.includes('Explain module ' + n)
                      && last.querySelector('.turnActions') && last.querySelector('.prose').textContent.includes('Compatibility checked.')
                }""", arg=i)
            assert page.locator("#messages .turn").count() == 16
            page.click(".olderTurns")
            assert page.locator("#messages .turn").count() == 19
            assert "Keep API v7" in page.locator("#messages .turn .user").first.inner_text()
            assert not page.locator(".observations .step").count()
            page.click('[data-do="settings"]:visible')
            page.click('#modal [data-section="2"]')
            page.fill("#ctx", "4096")
            assert page.get_attribute("#ctxAuto", "aria-pressed") == "false"
            page.click("#ctxAuto")
            page.wait_for_function("() => document.querySelector('#ctx').value === '8192'")
            page.wait_for_selector("#ctxHint:has-text('Training window')")
            assert "1,048,576" in page.inner_text("#ctxHint"), page.inner_text("#ctxHint")
            assert page.get_attribute("#ctxAuto", "aria-pressed") == "true"
            assert not errors, errors
            browser.close()
            print("Context PASS: allocated vs trained, meter, overflow retry, pinned scope, latest observation and lazy details")
    finally:
        app.terminate()
        app.wait(timeout=10)
        provider.shutdown()
