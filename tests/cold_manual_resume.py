"""A cold continuation must retain accepted restrictions even with auto-resume off."""
import json
import os
import tempfile
import threading
from pathlib import Path
from http.server import ThreadingHTTPServer
from uuid import uuid4
from playwright.sync_api import expect, sync_playwright
from steer_recovery import Provider, begin, calls, run, setup


class ListingProvider(Provider):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')


def main():
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), ListingProvider) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root, home = Path(tmp) / "fixture", Path(tmp) / "profile"
        root.mkdir()
        home.mkdir()
        (home / "preferences.json").write_text(json.dumps({"settings": {
            "endpoint": f"http://127.0.0.1:{server.server_port}/v1", "model": "fixture",
            "language": "en", "auto_resume": False, "background_work": False,
            "mode": "agent", "memory": False,
        }}))
        binary = os.environ.get("EARAI_EXE", "target/debug/earai")
        proc = run(binary, root, home)
        gate = None
        try:
            api = setup(proc)
            original = "Inspect local test project."
            amendments = ["Keep the public API unchanged.", "Do not edit fixture.py."]
            with api("send", stream=True, background=True, prompt=original) as stream:
                chat, turn = begin(stream)
                _, gate = calls.get(timeout=8)
                for amendment in amendments:
                    request = dict(id=chat, turn_id=turn, text=amendment, message_id=str(uuid4()))
                    assert api("steer", **request) == {"accepted": True}
                    assert api("steer", **request) == {"accepted": True}
                assert not api("chat", id=chat)["turns"][-1]["steps"]
                proc.kill()
                proc.wait(timeout=8)
                gate.set()
            proc = run(binary, root, home)
            url = proc.stdout.readline().strip()
            with sync_playwright() as pw:
                browser = pw.chromium.launch(executable_path=os.environ.get("QA_CHROMIUM"))
                page = browser.new_page()
                sends = []
                page.on("request", lambda request: sends.append(1) if request.url.endswith("/api/send") else None)
                page.goto(url)
                page.wait_for_selector("#status.online", state='attached', timeout=6000)
                history = page.locator('[data-do="chat"][data-value="' + chat + '"]:visible').first
                if not page.locator('[data-do="resume"]').is_visible():
                    if not history.is_visible():
                        page.locator('[data-do="history"]:visible').first.click(timeout=4000)
                    history.click(timeout=4000)
                page.locator('[data-do="resume"]').click(timeout=4000)
                expected = "Resume this task. First check current files and unfinished steps.\n\n" + "\n\n".join([original] + amendments)
                expect(page.locator("#prompt")).to_have_value(expected, timeout=1500)
                assert not sends and calls.empty(), "Preparing a draft must never call the model"
                browser.close()
        finally:
            if gate:
                gate.set()
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=8)
    print("PASS: cold manual continuation restores both accepted follow-ups exactly once, without resending.")


if __name__ == "__main__":
    main()
