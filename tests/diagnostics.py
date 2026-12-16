"""Diagnostics bundle: redacted settings, log file, doctor report."""
import json, os, subprocess, tempfile, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen


class Stub(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        body = b'{"data":[{"id":"demo"}]}' if self.path.endswith('/models') else b'{}'
        self.send_response(200 if self.path.endswith('/models') else 404)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        ln = int(self.headers.get('Content-Length', 0))
        self.rfile.read(ln)
        body = b'data: {"choices":[{"delta":{"content":"ok"}}]}\n\ndata: [DONE]\n'
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def run_app(home, root, extra_env=None):
    env = {**os.environ, 'EARAI_HOME': str(home)}
    if extra_env:
        env.update(extra_env)
    proc = subprocess.Popen([os.getenv('EARAI_EXE', 'target/release/earai'), '--web', str(root)], env=env, stdout=subprocess.PIPE, text=True)
    url = proc.stdout.readline().strip()
    base, token = url.split('#')
    return proc, base, token


def api(base, token, op, **data):
    req = Request(base + 'api/' + op, data=json.dumps(data).encode(), headers={'X-EARAI': token, 'Content-Type': 'application/json'})
    with urlopen(req, timeout=30) as r:
        return json.load(r)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1', 0), Stub) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root = Path(tmp) / 'ws'
    root.mkdir()
    (root / 'a.txt').write_text('a')
    ep = f'http://127.0.0.1:{server.server_port}/v1'
    home = Path(tmp) / 'home'
    home.mkdir()
    (home / 'preferences.json').write_text(json.dumps({'settings': {'endpoint': ep, 'model': 'demo', 'language': 'en'}}))
    proc, base, token = run_app(home, root)
    try:
        saved = api(base, token, 'settings', settings={'endpoint': ep, 'model': 'demo', 'language': 'en'}, api_key='SESSIONSECRET999')
        assert saved['model'] == 'demo'
        bundle = api(base, token, 'doctor')
        text = json.dumps(bundle)
        assert 'SESSIONSECRET999' not in text, 'diagnostics leaked the API key'
        assert bundle['version'] and 'log_tail' in bundle and 'recent_errors' in bundle
        assert bundle['settings']['endpoint'] == ep
        log_file = home / 'logs' / 'app.log'
        assert log_file.exists() and 'startup' in log_file.read_text(), 'log file missing startup line'
        assert 'python' in text
    finally:
        proc.terminate()
        proc.wait(timeout=8)
    # EARAI_LOG=0 disables file logging entirely.
    home2 = Path(tmp) / 'home2'
    home2.mkdir()
    (home2 / 'preferences.json').write_text(json.dumps({'settings': {'endpoint': ep, 'model': 'demo', 'language': 'en'}}))
    proc, base, token = run_app(home2, root, {'EARAI_LOG': '0'})
    try:
        assert api(base, token, 'doctor')['version']
        assert not (home2 / 'logs' / 'app.log').exists()
    finally:
        proc.terminate()
        proc.wait(timeout=8)
    print('DIAGNOSTICS PASS: redacted bundle, log file, opt-out')