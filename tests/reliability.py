"""Exercise a real host across restarts with two disposable model endpoints."""
import hashlib
import json
import os
import platform
import subprocess
import tempfile
import threading
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, data, code=200):
        self.send_response(code)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path.startswith("/releases?"):
            assets = [{"name": n, "browser_download_url": origin + "/" + n}
                      for n in ("SHA256SUMS", asset)]
            self.reply(json.dumps([
                {"tag_name": "v99.0.0", "assets": []},
                {"tag_name": "v90.0.0", "assets": assets, "prerelease": beta_release}]).encode())
        elif self.path == "/" + asset:
            self.reply(b"incomplete archive")
        elif self.path == "/SHA256SUMS":
            self.reply(("a" * 64 + "  " + asset).encode())
        else:
            calls.append((self.path, self.headers.get("Authorization")))
            if self.path == "/a/models":
                self.reply(b'{"data":[{"id":"A","context_length":65536}]}')
            else:
                self.reply(b"{}", 404)

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        requests.append(request)
        if "tools" in request:
            self.reply(b"{}", 422)
        else:
            self.reply(b'data: {"choices":[{"delta":{"content":"Received."}}]}\n\ndata: [DONE]\n')


@contextmanager
def host():
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home), "EARAI_UPDATE_API": origin},
                            stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        base, token = url.split("#")

        def api(op, **data):
            req = Request(base + "api/" + op, data=json.dumps(data).encode(),
                          headers={"X-EARAI": token, "Content-Type": "application/json"})
            with urlopen(req, timeout=15) as r:
                if op == "send":
                    return [json.loads(row) for row in r if row.strip()][-1]
                return json.load(r)
        yield url, api
    finally:
        proc.terminate()
        proc.wait(timeout=8)


calls, requests = [], []
beta_release = False
arch = "arm64" if platform.machine() in ("arm64", "aarch64") else "x86_64"
asset = ("EARAI-macOS-arm64-local.zip" if platform.system() == "Darwin"
         else f"EARAI-90.0.0-linux-{arch}.tar.gz")
with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    origin = f"http://127.0.0.1:{server.server_port}"
    root, home = Path(tmp) / "workspace", Path(tmp) / "home"
    root.mkdir()
    home.mkdir()
    (root / "note.txt").write_text("one")
    prefs = home / "preferences.json"
    a = {"model": "A", "endpoint": origin + "/a", "language": "en"}
    b = {**a, "model": "B", "endpoint": origin + "/b"}
    prefs.write_text(json.dumps({"settings": a}))
    with host() as (url, api):
        assert api("init")["settings"]["model"] == "A"
        beta_release = True
        api("settings", settings={**a, "update_channel": "stable"})
        assert not api("update_check")["update"]
    with host() as (url, api):
        assert api("init")["settings"]["update_channel"] == "stable"
        assert not api("update_check")["update"]
        api("settings", settings={**a, "update_channel": "beta"})
        assert api("update_check")["latest"] == "v90.0.0"
        beta_release = False
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1180, "height": 790})
            page.set_default_timeout(8000)
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            page.fill("#prompt", "Keep my unsent draft")
            page.click("#updatePill")
            page.wait_for_selector("#toast:visible")
            assert not page.is_visible("#modal") and page.input_value("#prompt") == "Keep my unsent draft"
            page.click("#mode")
            page.wait_for_selector("[data-do=chooseMode]:visible")
            assert page.locator("[data-do=longTask]").count() == 0
            page.keyboard.press("Escape")
            page.fill("#prompt", "Implement a note. Keep my unsent draft")
            page.press("#prompt", "Enter")
            page.wait_for_selector("[data-do=resume]", timeout=30000)
            assert not page.is_visible("#taskStatus") and len(requests) == 4
            assert ["tools" in req for req in requests] == [True, False, False, False]
            page.click("[data-do=resume]")
            draft = page.input_value("#prompt")
            assert draft.startswith("Resume") and draft.endswith("Keep my unsent draft")
            page.click("[data-do=settings]")
            page.click("[data-section='6']")
            assert page.input_value("#updateChannel") == "beta"
            browser.close()
        requests.clear()
        api("settings", settings=a, api_key="FIXTURE_A")
        assert api("status")["online"] and calls[-1] == ("/a/models", "Bearer FIXTURE_A")
        assert api("init")["settings"]["context_limit"] == 65536
        assert api("status", endpoint=b["endpoint"])["manual"]
        assert calls[-1] == ("/b/models", None)
        api("settings", settings=b, api_key="FIXTURE_B")
        api("restore_settings")
        assert api("status")["online"] and calls[-1] == ("/a/models", "Bearer FIXTURE_A")
        api("settings", settings=b)
        assert api("status")["manual"] and calls[-1] == ("/b/models", "Bearer FIXTURE_B")
        result = api("send", prompt="manual model")
        assert result["chat"]["turns"][-1]["answer"] == "Received."
        assert len(requests) == 2 and requests[0]["messages"] == requests[1]["messages"]
        assert "tools" in requests[0] and "tools" not in requests[1]
        assert "FIXTURE_" not in json.dumps(api("init"))
        assert all(b"FIXTURE_" not in f.read_bytes() for f in home.rglob("*.json"))
        release = api("update_check")
        assert release["installable"] and release["latest"] == "v90.0.0"
        for version in ("v91.0.0", "v90.0.0"):
            try:
                api("update_install", latest=version)
            except HTTPError as e:
                assert e.code == 400
                error = json.load(e)["error"]
                assert ("Release changed" if version == "v91.0.0" else "Контрольная сумма") in error
            else:
                raise AssertionError("invalid update accepted")
        assert api("init")["settings"]["model"] == "B"
    # Optional platform integration, only a synthetic key scoped to this temp profile.
    if os.getenv("EARAI_TEST_KEYRING") == "1":
        with host() as (_, api):
            api("settings", settings=b, api_key="FIXTURE_PERSIST", remember_key=True)
            assert all(b"FIXTURE_" not in f.read_bytes() for f in home.rglob("*.json"))
        with host() as (_, api):
            try:
                assert not api("init")["has_key"]
                assert api("unlock_provider",endpoint=b["endpoint"])["has_key"]
                api("status")
                assert calls[-1] == ("/b/models", "Bearer FIXTURE_PERSIST")
            finally:
                api("settings", settings=b, forget_key=True)
            assert not api("init")["has_key"]
        print("System key storage round trip passed")
    # A disposable legacy fixture exercises the real Unlock button without
    # invoking system UI or using the user's keychain.
    before = prefs.read_bytes()
    saved = json.loads(before)
    saved["providers"] = [{"endpoint": b["endpoint"], "model": "B", "remember": True}]
    prefs.write_text(json.dumps(saved))
    legacy = home / "provider-keys.json"
    key_id = hashlib.sha256(os.fsencode(home.resolve()) + bytes(1) + b["endpoint"].encode()).hexdigest()
    legacy.write_text(json.dumps({key_id: "FIXTURE_CACHED"}))
    with host() as (url, api):
        assert not api("init")["has_key"]
        api("status")
        assert calls[-1] == ("/b/models", None)
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1180, "height": 790})
            page.set_default_timeout(12000)
            page.goto(url)
            page.locator("[data-do=settings]").first.click()
            page.wait_for_selector("#unlockProvider:visible")
            assert not api("init")["has_key"]
            page.click("#unlockProvider")
            page.wait_for_selector("#unlockProvider", state="hidden")
            assert api("init")["has_key"] and page.input_value("#keyField") == ""
            assert "FIXTURE_CACHED" not in page.content()
            browser.close()
        api("status")
        assert calls[-1] == ("/b/models", "Bearer FIXTURE_CACHED")
        api("settings", settings=b, api_key="FIXTURE_SESSION", remember_key=False)
        api("status")
        assert calls[-1] == ("/b/models", "Bearer FIXTURE_SESSION")
        assert json.loads(legacy.read_text())[key_id] == "FIXTURE_CACHED"
        assert "FIXTURE_" not in prefs.read_text()
    legacy.unlink()
    prefs.write_bytes(before)
    prefs.write_bytes(b"{")
    with host() as (url, api):
        data = api("init")
        assert data["recovered"] and data["settings"]["model"] == "B" and not data["has_key"]
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 390, "height": 844})
            page.set_default_timeout(8000)
            page.goto(url)
            page.locator("[data-do=settings]").first.evaluate("(b) => b.click()")
            # Restore the last persisted version before testing drafts.
            # Wait for the actual request, not an element on the previous page.
            page.click("[data-section='6']")
            with page.expect_response("**/api/init") as reloaded, page.expect_response("**/api/restore_settings") as restored:
                page.click("#restoreSettings")
            assert restored.value.ok and reloaded.value.ok
            page.wait_for_selector("#model span")
            page.wait_for_selector("#restoreSettings", state="detached")
            assert api("init")["settings"]["model"] == "A"
            page.locator("[data-do=settings]").first.evaluate("(b) => b.click()")
            page.fill("#address", "https://192.168.1.10:8000/v1")
            assert page.is_enabled("#teamSize") and "LAN" in page.inner_text("#endpointKind")
            page.click("[data-provider='3']")
            assert page.is_enabled("#teamSize")
            for index in range(7):
                page.click(f"[data-section='{index}']")
                assert page.locator(".prefPages").evaluate("e=>e.scrollWidth<=e.clientWidth+1"), index
            browser.close()
        damaged = next((home / "chats").glob("*/")) / "txn-damaged-0.json"
        damaged.write_text("{")
        assert api("read", path="note.txt")["content"] == "one"
        try:
            api("save", path="note.txt", before="one", after="two")
        except HTTPError as e:
            assert e.code == 400
        else:
            raise AssertionError("unresolved journal did not block writes")
        assert (root / "note.txt").read_text() == "one" and damaged.read_text() == "{"
    server.shutdown()
print("RELIABILITY PASS: provider switch, manual model, retry, settings recovery, update checks, mobile, journal")
