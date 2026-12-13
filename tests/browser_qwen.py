"""Opt-in live Qwen test. Only approve reading and clicking one local test button."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen
from urllib.error import HTTPError
import json
import os
import secrets
import subprocess
import tempfile
import threading
import time

code = secrets.token_hex(3).upper()
class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(('<title>Local test</title><button onclick="document.title='
                          "'Ready';document.body.innerText='Result: " + code +
                          "'\">Show result</button>").encode())

    def log_message(self, *args):
        pass

with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1', 0), Fixture) as http:
    threading.Thread(target=http.serve_forever,daemon=True).start()
    origin = f'http://127.0.0.1:{http.server_port}'
    root = Path(tmp) / 'project'
    root.mkdir()
    app = subprocess.Popen([os.getenv('EARAI_EXE', 'target/release/earai'), '--web', root],
                           env={**os.environ, 'EARAI_HOME': tmp+'/profile'},
                           stdout=subprocess.PIPE, text=True)
    base, token = app.stdout.readline().strip().split('#')
    def call(op, data=None, stream=False):
        req = Request(base + 'api/'+op, json.dumps(data or {}).encode(),
                      {'X-EARAI':token, 'Content-Type':'application/json'})
        try:
            response = urlopen(req,timeout=480)
        except HTTPError as e:
            raise RuntimeError(e.read().decode()) from e
        return response if stream else json.load(response)

    started = False
    try:
        if not call('status')['online']:
            print('Starting local driver',flush=True)
            call('up')
            started = True
        print('Local model',call('status')['models'],flush=True)
        cfg = call('init')['settings']
        cfg.update(reasoning=0,max_tokens=256,temperature=0)
        call('settings',{'settings':cfg})
        call('browser',{'action':'new','url':origin})
        prompt = ('Проверь открытую страницу с помощью инструмента browser. Сначала вызови read, '
                  'затем нажми кнопку Show result через click. Ответь только кодом из Result на странице.')
        events = call('send',{'browser':True, 'prompt':prompt},True)
        answer = ''
        for raw in events:
            if not raw.strip():
                continue
            e = json.loads(raw)
            if e['event']=='review':
                step = e['step']
                title = step['title']
                ok = step['kind']=='browser' and title in [
                    'Прочитать страницу\n'+origin,
                    'Нажать · [1] button Show result\n'+origin]
                print('Review', title[:90], ok, flush=True)
                call('review',{'id':step['id'],'approve':ok})
            if e['event']=='step':
                print(e['step']['state'],e['step']['result'][:90],flush=True)
            if e['event']=='error':
                raise RuntimeError(e['message'])
            if e['event']=='end':
                turn = e['chat']['turns'][-1]
                answer = turn['answer']
                assert not turn['error'],turn['error']
        print('Model output',answer[:120],flush=True)
        assert call('browser',{'action':'frame'})['tabs'][0]['title']=='Ready'
        assert code in answer.upper()
        print('LIVE BROWSER PASS',flush=True)
    finally:
        try:
            call('stop')
            call('browser',{'action':'reset'})
        finally:
            try:
                if started:
                    for retry in range(12):
                        try:
                            call('down')
                            break
                        except RuntimeError as err:
                            if retry==11 or 'Дождитесь' not in str(err):
                                raise
                            time.sleep(.25)
            finally:
                app.terminate()
                app.wait()
                http.shutdown()
