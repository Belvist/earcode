"""Change only appearance while a real model request is held in flight."""
from editor_controls import chat_action
import json
import os
from pathlib import Path
from queue import Queue
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from playwright.sync_api import expect, sync_playwright


gates = Queue()


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        gate = threading.Event()
        gates.put((gate, data))
        gate.wait(45)
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.end_headers()
            self.wfile.write(b'data: {"choices":[{"delta":{"content":"A year has 12 months."}}]}\n\ndata: [DONE]\n\n')
        except (BrokenPipeError, ConnectionResetError):
            pass


def run(browser, endpoint, base, lang, width, temporary=False):
    root, home = base / 'Workspace', base / 'Profile'
    root.mkdir()
    home.mkdir()
    (root / 'README.md').write_text('# Disposable workspace\n')
    (home / 'preferences.json').write_text(json.dumps({'settings': {
        'theme': 'dark', 'language': lang, 'endpoint': f'http://127.0.0.1:{endpoint.server_port}/v1',
        'model': 'fixture', 'context_limit': 8192, 'max_tokens': 512, 'mode': 'agent',
        'background_work': False, 'permit_commands': False, 'memory': False,
    }}))
    child = subprocess.Popen([os.environ.get('EARAI_EXE','target/release/earai'), '--web', str(root)],
                             env={**os.environ, 'EARAI_HOME': str(home), 'EARAI_DISABLE_UPDATE_CHECK': '1'},
                             stdout=subprocess.PIPE, text=True)
    page = browser.new_page(viewport={'width':width,'height':820})
    page.set_default_timeout(10000)
    sent = []
    full_settings = []
    page_errors = []
    page.on('pageerror', lambda e: page_errors.append(str(e)))
    page.on('request', lambda r: sent.append(r.post_data_json) if r.url.endswith('/api/send')
            else full_settings.append(r.post_data_json) if r.url.endswith('/api/settings') else None)
    gate = None
    locale = 'en' if lang == 'en' else 'ru'
    try:
        url = child.stdout.readline().strip()
        origin, token = url.split('#')
        def api(op, data=None, expected=200):
            req = Request(origin + 'api/' + op, data=json.dumps(data or {}).encode(),
                          headers={'X-EARAI':token, 'Content-Type': 'application/json'})
            try:
                with urlopen(req, timeout=5) as response:
                    assert expected == response.status, (op, response.status)
                    return json.load(response)
            except HTTPError as error:
                assert error.code == expected, (op, error.code, error.read())
                return None
        l = page.locator
        page.goto(url)
        expect(l('#status')).to_have_class('online')
        before = api('init')['settings']
        if temporary:
            if width > 740:
                l('#panelButton').click()
            chat_action(page, 'private', '#temporary')
            l('#modal button[type=submit]').click()
            expect(l('#temporary')).to_have_attribute('aria-pressed','true')
        prompt = l('#prompt')
        prompt.fill('Answer briefly: how many months are in a year?')
        prompt.press('Enter')
        gate, request = gates.get(timeout=15)
        active = api('list', {'private':temporary})[0]['id']
        turn = api('chat', {'id':active,'private':temporary})['turns'][0]
        assert turn['turn_id'] and request['model'] == before['model']
        assert len(sent) == 1
        if temporary:
            # Host's broad settings handler is still protected by its in-flight lease.
            api('settings', {'settings': {**before, 'model': 'must-not-change'}}, expected=400)
        prompt.fill('Draft for the current task')
        l('footer [data-do=settings]').press('Enter')
        expect(l('#runAppearance')).to_be_visible()
        expect(l('#runTheme')).to_have_value('dark')
        expect(l('#runAppearance p').first).to_contain_text('permissions' if lang == 'en' else 'разрешения')
        for selector in ('#keyField','#address','#modelId','#ctx','#commands'):
            assert l(selector).count() == 0
        l('#runTheme').select_option('light')
        expect(l('#runAppearanceState')).to_have_text('Appearance saved' if lang == 'en' else 'Оформление сохранено')
        expect(l('html')).not_to_have_class('dark')
        if screenshots := os.environ.get('EARAI_SCREENSHOTS'):
            page.screenshot(path=Path(screenshots) / f'appearance-{locale}-{width}.png', animations='disabled')
        assert api('init')['settings'] == {**before,'theme':'light'}
        assert json.loads((home / 'preferences.json').read_text())['settings']['theme'] == 'light'
        api('appearance', {'theme':'invalid-theme'}, expected=400)
        # Fields unrelated to appearance never undergo settings or credential processing.
        assert api('appearance', {'theme':'light','model':'not-a-model','endpoint':'not-a-url','forget_key':True}) == {'theme':'light'}
        assert api('init')['settings'] == {**before,'theme':'light'}
        assert not full_settings and len(sent) == 1 and gates.empty()
        assert api('chat', {'id':active,'private':temporary})['turns'][0]['turn_id'] == turn['turn_id']
        l('#runAppearance [data-do=close]').press('Enter')
        expect(prompt).to_have_value('Draft for the current task')
        # The existing footer shortcut works too; only its narrowly-scoped theme save is allowed.
        l('#theme').press('Enter')
        expect(l('html')).to_have_class('dark')
        assert api('init')['settings'] == before
        gate.set()
        expect(l('.prose').last).to_contain_text('A year has 12 months.')
        expect(l('#send')).to_have_attribute('title','Send (Enter)' if lang == 'en' else 'Отправить (Enter)')
        l('footer [data-do=settings]').press('Enter')
        expect(l('#preferences')).to_be_visible()
        expect(l('#address')).to_have_value(before['endpoint'])
        assert len(sent)==1 and gates.empty() and not full_settings and not page_errors, page_errors
        print(f'PASS {lang} {width}px, temporary={temporary}: theme persists during real turn, config/draft/turn unchanged')
    finally:
        if gate:
            gate.set()
        page.close()
        child.terminate()
        child.wait(timeout=10)


if __name__=='__main__':
    with ThreadingHTTPServer(('127.0.0.1',0),Provider) as model, sync_playwright() as p:
        threading.Thread(target=model.serve_forever,daemon=True).start()
        for engine, lang, width, temporary in ((p.webkit,'ru',1100,False),(p.chromium,'en',390,True)):
            with tempfile.TemporaryDirectory() as folder:
                b=engine.launch(headless=True)
                try:
                    run(b,model,Path(folder).resolve(),lang,width,temporary)
                finally:
                    b.close()
