"""Background agent cycle: idle app improves the project by itself."""
import json, os, subprocess, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen


class Stub(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', '22')
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"demo"}]}')

    def do_POST(self):
        ln = int(self.headers.get('Content-Length', 0))
        body = json.loads(self.rfile.read(ln))
        messages = body.get('messages', [])
        last = str(messages[-1].get('content', '') if messages else '')
        joined = ' '.join(str(m.get('content', '')) for m in messages)
        if 'Фоновая проверка проекта' in joined:
            if last.startswith('Tool result (edit)'):
                reply = 'Improved.'
            elif last.startswith('Tool result (read)'):
                reply = '{"tool":"edit","path":"total.py","old":"a - b","new":"a + b"}'
            else:
                reply = '{"tool":"read","path":"total.py"}'
        else:
            reply = 'ok'
        data = json.dumps({'choices': [{'delta': {'content': reply}}]})
        payload = f'data: {data}\n\ndata: [DONE]\n'.encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.send_header('Content-Length', str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def api(base, token, op, **data):
    req = Request(base + 'api/' + op, data=json.dumps(data).encode(), headers={'X-EARAI': token, 'Content-Type': 'application/json'})
    with urlopen(req, timeout=30) as r:
        return json.load(r)


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1', 0), Stub) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    root = Path(tmp) / 'ws'
    root.mkdir()
    home = Path(tmp) / 'home'
    home.mkdir()
    (root / 'total.py').write_text('def total(a,b):\n    return a - b\n')
    (root / 'test_total.py').write_text("import unittest, total\nclass T(unittest.TestCase):\n def test_total(self):self.assertEqual(total.total(2,3),5)\n")
    ep = f'http://127.0.0.1:{server.server_port}/v1'
    (home / 'preferences.json').write_text(json.dumps({'settings': {
        'endpoint': ep, 'model': 'demo', 'language': 'en', 'background_work': True,
    }}))
    env = {**os.environ, 'EARAI_HOME': str(home), 'EARAI_BG_IDLE_SECS': '1', 'EARAI_BG_INTERVAL_SECS': '3600'}
    proc = subprocess.Popen([os.getenv('EARAI_EXE', 'target/release/earai'), '--web', str(root)], env=env, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        base, token = url.split('#')
        deadline = time.time() + 120
        done = None
        while time.time() < deadline:
            time.sleep(2)
            for chat in api(base, token, 'list'):
                if str(chat.get('title', '')).startswith('Фоновая проверка'):
                    detail = api(base, token, 'chat', id=chat['id'])
                    if detail['turns'] and detail['turns'][-1].get('outcome') == 'completed':
                        done = detail
                    break
            if done:
                break
        assert done, 'background cycle never completed a turn'
        assert 'a + b' in (root / 'total.py').read_text()
        assert any(s.get("suite_passed") for s in done["turns"][-1]["steps"])
        print('BACKGROUND PASS: idle cycle inspected, edited and completed')
    finally:
        proc.terminate()
        proc.wait(timeout=8)