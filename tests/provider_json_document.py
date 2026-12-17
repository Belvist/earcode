"""Non-streaming chat-completion fallbacks are JSON documents, not JSON lines."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
from subprocess import DEVNULL, PIPE, Popen, TimeoutExpired
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.request import Request, urlopen


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers['Content-Length']))
        reply = json.dumps({
            'choices': [{'message': {'role': 'assistant', 'content': 'Ready now.'},
                         'finish_reason': self.server.reason}],
        }, indent=2 if self.server.pretty else None).encode()
        self.server.calls += 1
        self.send_response(200)
        self.send_header('Content-Type', 'application/json; charset=UTF-8')
        self.send_header('Content-Length', str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)


def run(pretty, reason):
    with TemporaryDirectory() as scratch, ThreadingHTTPServer(('127.0.0.1', 0), Provider) as provider:
        provider.pretty, provider.reason, provider.calls = pretty, reason, 0
        Thread(target=provider.serve_forever, daemon=True).start()
        tmp = Path(scratch).resolve()
        repo, home = tmp / 'project', tmp / 'profile'
        repo.mkdir()
        home.mkdir()
        (home / 'preferences.json').write_text(json.dumps({'settings': {
            'endpoint': f'http://127.0.0.1:{provider.server_port}/v1', 'model': 'fixture',
            'mode': 'chat', 'memory': False, 'background_work': False,
        }}))
        env = {'PATH': os.environ['PATH'], 'HOME': str(tmp), 'EARAI_HOME': str(home),
               'EARAI_DISABLE_UPDATE_CHECK': '1'}
        proc = Popen([os.environ['EARAI_EXE'], '--web', str(repo)], env=env,
                     stdout=PIPE, stderr=DEVNULL, text=True)
        try:
            address, token = proc.stdout.readline().strip().split('#')
            assert address.startswith('http://127.0.0.1:')
            req = Request(address + 'api/send', data=json.dumps({
                'mode': 'chat', 'root': str(repo), 'prompt': 'Say Ready now.'}).encode(),
                headers={'Content-Type': 'application/json', 'X-EARAI': token})
            with urlopen(req, timeout=15) as reply:
                events = [json.loads(line) for line in reply if line.strip()]
            turn = next(event['chat']['turns'][-1] for event in events if event['event'] == 'end')
            assert provider.calls == 1, provider.calls
            if reason == 'stop':
                assert turn.get('answer') == 'Ready now.' and turn.get('outcome') == 'completed', (turn.get('outcome'),turn.get('error'))
            else:
                assert turn.get('outcome') == 'failed' and 'Модель не завершила ответ' in turn.get('error',''), turn.get('outcome')
            print(f'PASS pretty={pretty} finish={reason}')
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except TimeoutExpired:
                proc.kill()
                proc.wait()
            provider.shutdown()


if __name__ == '__main__':
    for case in [(False, 'stop'), (True, 'stop'), (True, 'content_filter')]:
        run(*case)
