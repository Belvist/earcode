"""Checking an unsaved endpoint or model must not alter active model budgets."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen


class ModelList(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        assert self.path == "/v1/models"
        contexts = self.server.model_contexts
        if self.headers.get("Authorization") == "Bearer fixture-draft":
            contexts = {"active": 1024}
        body = json.dumps({"data": [
            {"id": name, "context_length": limit}
            for name, limit in contexts.items()
        ]}).encode()
        if self.server.hold:
            self.server.entered.set()
            assert self.server.release.wait(timeout=8)
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(body)


with (
    tempfile.TemporaryDirectory() as tmp,
    ThreadingHTTPServer(("127.0.0.1", 0), ModelList) as active,
    ThreadingHTTPServer(("127.0.0.1", 0), ModelList) as alternate,
):
    active.model_contexts = {"active": 4096, "draft": 1024}
    alternate.model_contexts = {"active": 1024}
    for server in active, alternate:
        server.hold = False
        server.entered, server.release = threading.Event(), threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
    root, home = (Path(tmp).resolve() / name for name in ("project", "profile"))
    root.mkdir()
    home.mkdir()
    prefs = home / "preferences.json"
    endpoint = f"http://127.0.0.1:{active.server_port}/v1"
    prefs.write_text(json.dumps({"settings": {
        "endpoint": endpoint, "model": "active", "context_auto": True,
        "context_limit": 8192, "max_tokens": 6000, "background_work": False,
    }}))
    binary = os.getenv("EARAI_EXE", "target/debug/earai")
    proc = subprocess.Popen(
        [binary, "--web", root], env={**os.environ, "EARAI_HOME": str(home)},
        stdout=subprocess.PIPE, text=True,
    )
    try:
        base, token = proc.stdout.readline().strip().split("#")

        def api(op, **data):
            request = Request(base + "api/" + op, json.dumps(data).encode(), {
                "X-EARAI": token, "Content-Type": "application/json",
            })
            with urlopen(request, timeout=10) as reply:
                return json.load(reply)

        def budgets():
            saved = json.loads(prefs.read_text())["settings"]
            return saved["context_limit"], saved["max_tokens"]

        assert api("status", endpoint=endpoint, model="draft")["context"] == 1024
        assert budgets() == (8192, 6000), ("same endpoint, draft model", budgets())
        assert api("status", endpoint=f"http://127.0.0.1:{alternate.server_port}/v1", model="active")["context"] == 1024
        assert budgets() == (8192, 6000), ("draft endpoint, same model", budgets())
        assert api("status", endpoint=endpoint, model="active", api_key="fixture-draft")["context"] == 1024
        assert budgets() == (8192, 6000), ("draft credentials", budgets())
        saved = json.loads(prefs.read_text())["settings"]
        with ThreadPoolExecutor(max_workers=1) as pool:
            active.hold = True
            delayed = pool.submit(api, "status")
            try:
                assert active.entered.wait(timeout=5)
                api("settings", settings={**saved, "model": "draft"})
                api("settings", settings=saved)
            finally:
                active.hold = False
                active.release.set()
            assert delayed.result(timeout=5)["context"] == 4096
        assert budgets() == (8192, 6000), ("delayed A→B→A probe", budgets())
        assert api("status")["context"] == 4096
        assert budgets() == (4096, 2048), budgets()
        print("Provider context PASS: draft model, endpoint, and key stay read-only; delayed old epoch ignored; active refresh persists")
    finally:
        proc.terminate()
        proc.wait(timeout=5)
        for server in active, alternate:
            server.shutdown()
