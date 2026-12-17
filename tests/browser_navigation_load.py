"""Bounded EARAI browser-pane UX load on a synthetic loopback site only.

EARAI_EXE=target/release/earai python3 tests/browser_navigation_load.py --waves 8
"""
from editor_controls import select_surface
import argparse
from collections import Counter
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import math
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import threading
import time

from playwright.sync_api import expect, sync_playwright


class Site(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == "/v1/models":
            body = b'{"data":[{"id":"fixture"}]}'
            content_type = "application/json"
        elif re.fullmatch(r"/(?:anchor-[ab]|slow-\d+|skipped-\d+|draft-\d+)", self.path):
            with self.server.lock:
                self.server.visits[self.path] += 1
            if self.path.startswith("/slow-"):
                if not self.server.gates[self.path].wait(8):
                    self.send_error(504)
                    return
                time.sleep(.12)
            label = self.path[1:]
            body = f'<!doctype html><meta charset=utf-8><title>{label}</title><h1>{label}</h1>'.encode()
            content_type = "text/html; charset=utf-8"
        else:
            self.send_error(404)
            return
        try:
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass


def summary(label, samples):
    ordered = sorted(samples)
    def percentile(p):
        return ordered[math.ceil(len(ordered) * p) - 1] * 1000
    print(f"{label}: n={len(samples)} p50={percentile(.5):.1f} ms "
          f"p95={percentile(.95):.1f} ms max={ordered[-1]*1000:.1f} ms")


def scenario(page, server, origin, waves):
    page.set_default_timeout(8000)
    expect.set_options(timeout=8000)
    address = page.locator("#addressBar")
    launch = page.locator("#launchUrl")
    status = page.locator("#webNavigationStatus")
    tabs = page.locator(".webTab button[data-web=switch]")
    errors, requests, opens, switches = [], [], [], []
    page.on("pageerror", lambda e: errors.append(str(e)))

    def record(request):
        if request.url.endswith("/api/browser") and request.method == "POST":
            payload = request.post_data_json
            if payload["action"] in ("open", "new"):
                requests.append((payload["action"], payload["url"]))
    page.on("request", record)

    def tab_url(url):
        return page.locator(f'.webTab button[data-web=switch][title="{url}"]')

    def active(url):
        return page.locator(f'.webTab.showing button[data-web=switch][title="{url}"]')

    def switch(url):
        start = time.monotonic()
        tab_url(url).click()
        expect(active(url)).to_be_visible()
        switches.append(time.monotonic() - start)

    def launch_tab(url):
        launch.fill(url)
        launch.press("Enter")
        expect(active(url)).to_be_visible()
        expect(status).to_be_hidden()

    def seen(path):
        with server.lock:
            return server.visits[path]

    anchor_a, anchor_b = origin + "/anchor-a", origin + "/anchor-b"
    expect(launch).to_be_visible()
    launch_tab(anchor_a)
    a_id = tab_url(anchor_a).get_attribute("data-tab")
    page.locator('[data-web=new]').click()
    launch_tab(anchor_b)
    b_id = tab_url(anchor_b).get_attribute("data-tab")
    assert a_id and b_id and a_id != b_id
    target = anchor_a
    for i in range(waves):
        switch(target)
        expect(address).to_have_value(target)
        path = f"/slow-{i}"
        url = origin + path
        address.fill(url)
        tick = time.monotonic()
        address.press("Enter")
        expect(page.locator("#webNav")).to_have_attribute("aria-busy", "true")
        expect(status).to_be_visible()
        deadline = time.monotonic() + 5
        while not seen(path):
            assert time.monotonic() < deadline, (i, path, "fixture never saw navigation")
            time.sleep(.01)
        # Burst of real form submit attempts while the original is in flight.
        skipped = origin + f"/skipped-{i}"
        address.fill(skipped)
        for _ in range(3):
            address.press("Enter")
        draft = origin + f"/draft-{i}"
        address.fill(draft)
        address.evaluate("(el) => el.setSelectionRange(3, 9)")
        expect(page.locator("#webNav button[title='Перейти']")).to_be_disabled()
        server.gates[path].set()
        expect(active(url)).to_be_visible()
        expect(status).to_be_hidden()
        opens.append(time.monotonic() - tick)
        expect(address).to_have_value(draft)
        assert address.evaluate("el => [el.selectionStart, el.selectionEnd]") == [3, 9], i
        expect(active(url)).to_have_attribute("data-tab", a_id)
        expect(tab_url(anchor_b)).to_have_attribute("data-tab", b_id)
        assert not seen(f"/skipped-{i}") and not seen(f"/draft-{i}"), i
        address.press("Escape")
        expect(address).to_have_value(url)
        switch(anchor_b)
        expect(address).to_have_value(anchor_b)
        expect(tabs).to_have_count(2)
        target = url
    assert requests == [("new", anchor_a), ("new", anchor_b)] + [
        ("open", origin + f"/slow-{i}") for i in range(waves)], requests
    assert server.visits == Counter({"/anchor-a": 1, "/anchor-b": 1, **{
        f"/slow-{i}": 1 for i in range(waves)}}), server.visits
    assert not errors, errors
    print(f"PASS waves={waves} switches={len(switches)} local_pages={waves+2} "
          f"duplicate_submissions_suppressed={waves*3} draft_destinations_not_opened={waves} "
          "draft_selection_preserved=true JavaScript_errors=0")
    summary("switch to visible expected tab", switches)
    summary("slow navigation to visible tab and idle address (includes 120 ms fixture delay)", opens)


def main(waves, engine):
    binary = Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        root = Path(tmp).resolve()
        project, home = root / "project", root / "profile"
        project.mkdir()
        home.mkdir()
        (project / "fixture.txt").write_text("Browser navigation fixture.\n")
        origin = f"http://127.0.0.1:{server.server_port}"
        (home / "preferences.json").write_text(json.dumps({"settings": {
            "endpoint": origin + "/v1", "model": "fixture", "language": "ru",
            "memory": False, "auto_resume": False, "background_work": False,
        }}))
        server.lock = threading.Lock()
        server.visits = Counter()
        server.gates = {f"/slow-{i}": threading.Event() for i in range(waves)}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        env = {k: v for k, v in os.environ.items() if not k.startswith("EARAI_")
               and k.upper() not in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY")}
        env.update(EARAI_HOME=str(home), NO_PROXY="127.0.0.1,localhost")
        app = subprocess.Popen([binary, "--web", project], env=env,
                               stdout=subprocess.PIPE, text=True)
        try:
            assert select.select([app.stdout], [], [], 10)[0], "EARAI did not start"
            url = app.stdout.readline().strip()
            with sync_playwright() as playwright:
                browser = getattr(playwright, engine).launch()
                try:
                    page = browser.new_page(viewport={"width": 1360, "height": 836})
                    page.goto(url)
                    select_surface(page, 'canvas')
                    scenario(page, server, origin, waves)
                finally:
                    browser.close()
        finally:
            for gate in server.gates.values():
                gate.set()
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)
            server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--waves", type=int, default=8, choices=range(1, 13), metavar="1..12")
    parser.add_argument("--engine", default="webkit", choices=("webkit", "chromium"))
    args = parser.parse_args()
    if not __debug__:
        parser.error("run without Python optimization to enable fixture assertions")
    main(args.waves, args.engine)
