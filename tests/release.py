"""Fresh-profile acceptance of the packaged macOS app and its browser helpers."""
import json
import os
import secrets
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen
from urllib.error import HTTPError
from playwright.sync_api import sync_playwright


class LocalModel(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"demo"}]}')

    def do_POST(self):
        messages = json.loads(self.rfile.read(int(self.headers['Content-Length'])))['messages']
        requests.append(messages)
        prompt = messages[-1]['content']
        answer = 'Done.'
        if 'No action ran' in prompt:
            answer = '{"tool":"read","path":"cart.py"}'
        elif private in prompt:
            answer = 'Checking the file.\n{"tool":"read","path":"cart.py"}'
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        self.wfile.write(('data: '+json.dumps({'choices':[{'delta':{'content':answer}}],
            'usage':{'prompt_tokens':21,'completion_tokens':7}})+'\n\ndata: [DONE]\n').encode())


def api(op, **data):
    req = Request(base+'api/'+op, json.dumps(data).encode(), {'X-EARAI':token,'Content-Type':'application/json'})
    with urlopen(req, timeout=30) as resp:
        if op == 'send':
            result = [json.loads(line) for line in resp if line.strip()]
            assert result[-1]['event']=='end', result[-1]
            assert not result[-1]['chat']['turns'][-1]['error']
            return result
        return json.load(resp)


def disk_has(text):
    return any(text.encode() in p.read_bytes() for p in home.rglob('*') if p.is_file())


binary = Path(os.environ.get('EARAI_EXE','EARAI.app/Contents/MacOS/earai')).resolve()
requests = []
private = 'transient-'+secrets.token_hex(16)
normal = 'permanent-'+secrets.token_hex(16)
with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1',0),LocalModel) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    home = Path(tmp)/'fresh profile'
    home.mkdir()
    (home/'preferences.json').write_bytes(b'{broken')
    env = {**os.environ,'HOME':tmp,'EARAI_HOME':str(home),'PATH':'/usr/bin:/bin'}
    cmd = [binary,'--web']
    child = subprocess.Popen(cmd,env=env,stdout=subprocess.PIPE,text=True)
    try:
        url = child.stdout.readline().strip()
        base,token = url.split('#')
        init = api('init')
        assert init['welcome'] and init['recovered']
        assert Path(init['root']) == (home/'Playground').resolve()
        assert next(home.glob('preferences.recovery-*.json')).read_bytes()==b'{broken'
        dup = subprocess.run(cmd,env=env,capture_output=True,timeout=8)
        assert dup.returncode!=0 and b'already using this profile' in dup.stderr
        cfg = init['settings']
        cfg.update(endpoint=f'http://127.0.0.1:{server.server_port}/v1',model='demo',language='ru',memory=True)
        api('settings',settings=cfg)
        stored = api('send',prompt=normal)[-1]['chat']['id']
        assert disk_has(normal)
        with sync_playwright() as pw:
            browser = (pw.firefox if os.getenv('FIREFOX') else pw.chromium if os.getenv('CHROMIUM') else pw.webkit).launch()
            page = browser.new_page(viewport={'width':1360,'height':820})
            page.set_default_timeout(12000)
            errors = []
            page.on('pageerror',lambda e: errors.append(e.message))
            def capture(name):
                page.wait_for_timeout(210)
                page.screenshot(path=f'.preview/{name}.png')
            try:
                page.goto((Path('ui')/'index.html').resolve().as_uri())
                assert page.is_visible('#sourceHelp') and 'EARAI.app' in page.inner_text('#sourceHelp')
                page.click('#sourceHelp header .toEn')
                page.wait_for_selector('html[lang=en] #sourceHelp')
                assert 'How do I start' in page.inner_text('#sourceHelp')
                page.goto(url)
                assert not page.is_visible('#sourceHelp')
                page.wait_for_selector('#firstLang')
                assert page.locator('#welcome .startAction').count()==3
                capture('welcome-ru')
                page.click('#firstLang')
                page.wait_for_selector('html[lang=en] #firstLab')
                capture('welcome-en')
                page.set_viewport_size({'width':390,'height':844})
                assert page.locator('#modal').evaluate('(m)=>m.scrollWidth<=m.clientWidth+1')
                capture('welcome-compact')
                page.set_viewport_size({'width':1360,'height':820})
                page.click('#welcome [data-do=doctor]')
                page.wait_for_selector('.diagBuild',timeout=30000)
                capture('diagnostics')
                info = page.inner_text('#diagnostics')
                assert 'Bundled' in info and 'Node 24.24.0' in info, info
                assert len(page.query_selector_all('.diagRow'))==5,info
                print(info.splitlines()[:5],flush=True)
                page.click('#modal [data-do=close]')
                if not page.is_visible('#temporary'):
                    page.click('#panelButton')
                page.click('#temporary')
                page.click('#modal .solid')
                page.wait_for_selector('#privateNote')
                assert api('list')==[] and api('memory',query=normal)==[]
                requests.clear()
                # Omit the client flag to verify server-side privacy across tabs.
                events = api('send',prompt=private)
                turn = events[-1]['chat']['turns'][-1]
                assert normal not in json.dumps(requests)
                assert [e['event'] for e in events].count('retry')==1
                assert turn['calls']==3 and turn['totals']['prompt']==63 and turn['totals']['output']==21,turn
                assert len(turn['steps'])==1 and 'price + discount' in turn['steps'][0]['result']
                assert not disk_has(private) and api('list')[0]['id']!=stored
                page.reload()
                page.wait_for_selector('#privateNote')
                page.click('#privateNote')
                page.click('#modal .solid')
                page.wait_for_selector('#privateNote',state='hidden')
                assert api('list')[0]['id']==stored
                try:
                    api('send',private=True,prompt=private)
                except HTTPError as e:
                    assert e.code==400 and b'Private session ended' in e.read()
                else:
                    raise AssertionError('stale tab submitted private prompt')
                assert not errors,errors
            except Exception:
                capture('first-run-failure')
                print('Errors',errors,flush=True)
                raise
            finally:
                browser.close()
        assert not api('init')['welcome']
    finally:
        child.terminate()
        child.wait(timeout=8)
        server.shutdown()
    assert not disk_has(private)
    print('PACKAGED FIRST RUN + PRIVACY PASS')
