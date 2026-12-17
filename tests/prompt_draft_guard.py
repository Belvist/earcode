"""Project transitions and quit protect unsent composers; drafts remain in memory only."""
from editor_controls import chat_action, command
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import threading

from playwright.sync_api import expect, sync_playwright


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(b'data: {"choices":[{"delta":{"content":"Fixture answer."},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n')


def exercise(browser, root, provider, native):
    a, b, home = (root / name for name in ("workspace-a", "workspace-b", "profile"))
    for folder in a, b, home:
        folder.mkdir(parents=True)
    (a / "first.py").write_text("first = 1\n")
    (a / "second.py").write_text("second = 2\n")
    (home / "preferences.json").write_text(json.dumps({"settings": {
        "endpoint": f"http://127.0.0.1:{provider.server_port}/v1", "model": "fixture",
        "language": "en", "mode": "chat", "background_work": False, "auto_resume": False,
    }}))
    env = {**os.environ, "EARAI_HOME": str(home), "EARAI_DISABLE_UPDATE_CHECK": "1"}
    env.pop("EARAI_API_KEY", None)
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", a],
                            env=env, stdout=subprocess.PIPE, text=True)
    try:
        assert select.select([proc.stdout], [], [], 10)[0], "fixture did not start"
        url = proc.stdout.readline().strip()
        page = browser.new_page(viewport={"width": 1320, "height": 820})
        page.set_default_timeout(8000)
        if native:
            page.add_init_script("""
                window.draftSignals = [];
                window.webkit = {messageHandlers: {earai: {postMessage(value) {
                    if (value === 'clean' || value === 'dirty') draftSignals.push(value)
                }}}};
            """)
        opens, sends = [], []
        page.on("request", lambda req: (
            opens.append(req.post_data_json) if req.url.endswith("/api/open") else
            sends.append(req.post_data_json) if req.url.endswith("/api/send") else None
        ))
        page.goto(url)
        loc = page.locator
        expect(loc("#status.online")).to_have_count(1)
        prompt = loc("#prompt")
        tag = loc("#attachments [data-do=remove]")

        def quit_guard(dirty):
            if native:
                page.wait_for_function("(expected) => draftSignals.at(-1) === expected",
                                       arg="dirty" if dirty else "clean")
            else:
                assert page.evaluate("""() => {
                    const e = new Event('beforeunload', {cancelable:true});
                    window.dispatchEvent(e);
                    return e.defaultPrevented;
                }""") == dirty

        def attach(name):
            loc("#plus").click()
            loc(f'#results [data-do=add][data-value="{name}"]').click()
            expect(tag).to_have_attribute("data-value", name)

        def choose(path):
            if native:
                # Mock the native folder picker callback; all other app
                # behavior is real web UI and uses the Rust loopback backend.
                page.evaluate("(path) => window.earaiFolder(path)", str(path))
            else:
                loc("#project").click()
                loc("#popup [data-do=pick]").click()
                loc("#path").fill(str(path))
                loc("#modal button[type=submit]").click()

        modal = loc("#modal")
        submit = modal.locator("button[type=submit]")
        quit_guard(False)
        prompt.fill("Seed the existing chat.")
        prompt.press("Enter")
        expect(page.get_by_text("Fixture answer.", exact=True)).to_be_visible()
        expect(loc("#send")).to_be_enabled()

        named, unnamed = "Unsent existing-chat marker", "Unsent new-chat marker"
        prompt.fill(named)
        quit_guard(True)
        attach("first.py")
        chat_action(page, 'new', '#new')
        expect(prompt).to_have_value("")
        expect(tag).to_have_count(0)
        quit_guard(True)  # Only an inactive chat has a draft.

        choose(b)
        expect(modal).to_contain_text("Switch project?")
        modal.get_by_role("button", name="Cancel", exact=True).click()
        expect(modal).not_to_be_visible()
        assert not opens

        # An attachment alone counts; restoring and removing the last draft
        # must remove the dirty signal (no stale inactive entry).
        attach("second.py")
        chat_row = loc('#chats [data-do=chat]').first
        chat_row.click()
        expect(prompt).to_have_value(named)
        expect(tag).to_have_attribute("data-value", "first.py")
        prompt.fill("")
        tag.click()
        expect(tag).to_have_count(0)
        quit_guard(True)  # The new-chat attachment still exists.
        chat_action(page, 'new', '#new')
        expect(tag).to_have_attribute("data-value", "second.py")
        tag.click()
        expect(tag).to_have_count(0)
        quit_guard(False)

        prompt.fill(unnamed)
        attach("second.py")
        chat_row.click()
        expect(prompt).to_have_value("")
        prompt.fill(named)
        attach("first.py")

        choose(root / "missing")
        expect(submit).to_have_text("Switch and discard drafts")
        with page.expect_response("**/api/open") as failed:
            submit.click()
        assert not failed.value.ok
        expect(loc("#toast")).to_be_visible()
        expect(loc("#project")).to_have_attribute("title", str(a))
        expect(prompt).to_have_value(named)
        expect(tag).to_have_attribute("data-value", "first.py")
        quit_guard(True)
        chat_action(page, 'new', '#new')
        expect(prompt).to_have_value(unnamed)
        expect(tag).to_have_attribute("data-value", "second.py")

        choose(b)
        expect(submit).to_have_text("Switch and discard drafts")
        with page.expect_response("**/api/open") as committed:
            submit.click()
        assert committed.value.ok
        expect(loc("#project")).to_have_attribute("title", str(b))
        expect(prompt).to_have_value("")
        expect(tag).to_have_count(0)
        quit_guard(False)

        choose(a)
        expect(loc("#project")).to_have_attribute("title", str(a))
        expect(prompt).to_have_value("")
        command(page, 'history', '#recent')
        loc('#popup [data-do=chat]').click()
        expect(loc("#crumb")).to_have_text("Seed the existing chat.")
        expect(prompt).to_have_value("")
        expect(tag).to_have_count(0)
        quit_guard(False)
        assert [entry["path"] for entry in opens] == list(map(str, (root / "missing", b, a)))
        assert len(sends) == 1
        chat_files = list((home / "chats").rglob("*.json"))
        assert len(chat_files) == 1
        saved = chat_files[0].read_text()
        assert named not in saved and unnamed not in saved
        page.close()
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=5)


with (tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider,
      sync_playwright() as pw):
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
    try:
        for native in (False, True):
            exercise(browser, Path(tmp).resolve() / ("native" if native else "web"), provider, native)
    finally:
        browser.close()
print("prompt draft guard: cancel/failure preserve both composers, successful switch discards, quit guard clears")
