"""Real isolated Chromium navigation: busy state, draft preservation and persistent errors."""
from editor_controls import select_surface
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from playwright.sync_api import sync_playwright

release = threading.Event()


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/slow":
            release.wait(20)
            title = "Slow fixture"
        else:
            title = "Next fixture"
        page = f"<!doctype html><title>{title}</title><p>{title}</p>".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)


with tempfile.TemporaryDirectory() as tmp, socket.socket() as unavailable, ThreadingHTTPServer(
    ("127.0.0.1", 0), Site
) as server:
    unavailable.bind(("127.0.0.1", 0))  # reserved but not listening
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    (root / "example.txt").write_text("fixture\n")
    (home / "preferences.json").write_text(json.dumps({"settings": {"language": "en"}}))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        site = f"http://127.0.0.1:{server.server_port}"
        broken = f"http://127.0.0.1:{unavailable.getsockname()[1]}/retry"
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1320, "height": 820})
            page.set_default_timeout(15000)
            errors, navigations = [], []
            page.on("pageerror", lambda error: errors.append(str(error)))

            def record(request):
                if request.url.endswith("/api/browser") and request.method == "POST":
                    args = request.post_data_json
                    if args["action"] in ("new", "open"):
                        navigations.append((args["action"], args["url"]))

            page.on("request", record)
            page.goto(url)
            select_surface(page, 'canvas')
            page.fill("#launchUrl", site + "/slow")
            page.press("#launchUrl", "Enter")
            page.wait_for_selector('#webNavigationStatus:has-text("Opening page")')
            assert page.locator("#launchPage").get_attribute("aria-busy") == "true"
            page.fill("#launchUrl", site + "/next")
            page.press("#launchUrl", "Enter")
            page.locator("#launchUrl").evaluate("(field) => field.setSelectionRange(7, 10)")
            release.set()
            page.wait_for_selector('.webTab.showing:has-text("Slow fixture")')
            page.wait_for_selector("#webNavigationStatus", state="hidden")
            assert page.input_value("#addressBar") == site + "/next"
            assert page.locator("#addressBar").evaluate("(field) => [field.selectionStart, field.selectionEnd]") == [7, 10]
            assert navigations == [("new", site + "/slow")], navigations
            page.press("#addressBar", "Enter")
            page.wait_for_selector('.webTab.showing:has-text("Next fixture")')
            assert navigations[-1] == ("open", site + "/next")

            page.fill("#addressBar", broken)
            page.press("#addressBar", "Enter")
            page.wait_for_selector('#webNav[aria-busy="false"]')
            status = page.locator("#webNavigationStatus")
            assert status.is_visible() and "Opening page" not in status.inner_text(), status.inner_text()
            assert page.input_value("#addressBar") == broken
            page.wait_for_timeout(4000)  # beyond the transient hint's 3.7s lifetime
            assert page.locator("#webNavigationStatus").is_visible()
            assert "Call log" not in page.locator("#webNavigationStatus").inner_text()
            page.fill("#addressBar", site + "/next")
            page.press("#addressBar", "Enter")
            page.wait_for_selector("#webNavigationStatus", state="hidden")
            assert page.locator(".webTab.showing").inner_text() == "Next fixture"
            assert not errors, errors
            browser.close()
    finally:
        release.set()
        proc.terminate()
        proc.wait(timeout=10)
print("Browser navigation status and draft PASS")
