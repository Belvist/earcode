"""Exercise two real before/after runs, agent revision and applying only the verified patch."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import json, os, subprocess, tempfile, threading
from playwright.sync_api import sync_playwright

original = 'def checkout(price, discount):\n    return price + discount\n'
suite = '''import unittest
from cart import checkout

class CartTest(unittest.TestCase):
    def test_discount(self):
        self.assertEqual(checkout(100, 20), 80)
'''
requests = []

class Fixture(BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"Demo model"}]}')
    def do_POST(self):
        m = json.loads(self.rfile.read(int(self.headers['Content-Length'])))['messages']
        requests.append(m[-1]['content'])
        step = len(requests)
        text = json.dumps({'tool':'edit','path':'cart.py','old':'price + discount',
                          'new':'price * discount' if step == 1 else 'price - discount'}) if step <= 2 else 'The discount is now subtracted.'
        self.send_response(200)
        self.send_header('Content-type','text/event-stream')
        self.end_headers()
        self.wfile.write(('data: '+json.dumps({'choices':[{'delta':{'content':text}}]})+'\n\ndata: [DONE]\n').encode())

with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1',0),Fixture) as model:
    threading.Thread(target=model.serve_forever,daemon=True).start()
    root=Path(tmp)/'checkout'
    root.mkdir()
    (root/'cart.py').write_text(original)
    (root/'test_cart.py').write_text(suite)
    profile=Path(tmp)/'prefs'
    profile.mkdir()
    lang=os.getenv('TEST_LANG','en')
    (profile/'preferences.json').write_text(json.dumps({'settings':{'endpoint':f'http://127.0.0.1:{model.server_port}/v1','model':'Demo model','language':lang},'recent':[]}))
    app=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',root],env={**os.environ,'EARAI_HOME':str(profile)},stdout=subprocess.PIPE,text=True)
    try:
        url=app.stdout.readline().strip()
        base,token=url.split('#')
        with sync_playwright() as pw:
            engine=(pw.firefox if os.getenv('FIREFOX') else pw.chromium if os.getenv('CHROMIUM') else pw.webkit).launch()
            page=engine.new_page(viewport={'width':1360,'height':820},device_scale_factor=int(os.getenv('SCALE','1')))
            page.set_default_timeout(12500)
            errors=[]
            page.on('pageerror',lambda e:errors.append(e.message))
            def snap(name):
                page.mouse.move(0,0)
                page.wait_for_timeout(200)
                page.screenshot(path=f'/tmp/ear-lab-{lang}-{name}.png')
            try:
                page.goto(url)
                page.wait_for_selector('#status.online')
                page.click('#tree .file:has-text("cart.py")')
                page.wait_for_selector('.cm-line')
                snap('main')
                page.click('#versionLink')
                page.wait_for_selector('.labLinks')
                page.click('.labLinks [data-do=lab]')
                page.wait_for_selector('#labRun:enabled')
                snap('empty')
                page.click('#labSample')
                page.wait_for_selector('#lab .sampleTitle')
                assert page.locator('.labSplit .labOK').count()==1
                with page.expect_response('**/api/lab_require') as change:
                    page.check('#labRequire')
                assert change.value.ok
                page.click('#labRun')
                page.wait_for_selector('.labSplit .labError')
                page.click('#lab [data-do=close]')
                page.fill('#prompt','Fix checkout. Keep the original test.')
                page.press('#prompt','Enter')
                for n in range(2):
                    page.wait_for_selector('.labCompare')
                    assert page.locator('[data-do=approve]').is_disabled()
                    snap('diff' if n else 'initial')
                    page.click('.labCompare')
                    page.wait_for_selector('#labRun:enabled')
                    if n==1: snap('ready')
                    page.click('#labRun')
                    page.wait_for_selector('.labSplit section:nth-child(2)')
                    assert page.locator('.labSplit .labError').count()==2-n
                    assert (root/'cart.py').read_text()==original
                    snap('pair'+str(n))
                    page.click('#lab [data-do=close]')
                    if n==0:
                        assert page.locator('[data-do=approve]').is_disabled()
                        sid=page.locator('[data-do=approve]').get_attribute('data-value')
                        res=page.request.post(base+'api/review',headers={'X-EARAI':token},data={'id':sid,'approve':True})
                        assert res.status==400
                        page.click('[data-do=revise]')
                        page.wait_for_selector('.review:has-text("price - discount")')
                        assert '2000 != 80' in requests[-1]
                snap('apply')
                page.click('[data-do=approve]')
                page.wait_for_selector('.prose:has-text("now subtracted")')
                assert not errors, errors
                assert (root/'cart.py').read_text()==original.replace('+','-')
                assert (root/'test_cart.py').read_text()==suite
                snap('done')
                print('PASS independent before/after, failed patch blocked by API and UI, agent corrected it, original untouched until approval')
            except Exception:
                snap('error')
                print(errors,page.inner_text('body')[-420:])
                raise
            finally: engine.close()
    finally:
        app.terminate()
        app.wait()
        model.shutdown()
