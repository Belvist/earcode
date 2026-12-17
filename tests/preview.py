"""Exercise two real before/after runs, agent revision and applying only the verified patch."""
from editor_controls import command
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import json, os, subprocess, tempfile, threading
from playwright.sync_api import sync_playwright

original = '''"""Totals for a local checkout."""

from decimal import Decimal


def checkout(price: Decimal, discount: Decimal) -> Decimal:
    """Return the amount to charge after applying a discount."""
    if price < 0:
        raise ValueError("Price must be non-negative")
    if not 0 <= discount <= price:
        raise ValueError("Discount outside order total")
    return price + discount
'''
suite = '''import unittest
from cart import checkout

class CartTest(unittest.TestCase):
    def test_discount(self):
        self.assertEqual(checkout(100, 20), 80)

    def test_without_discount(self):
        self.assertEqual(checkout(100, 0), 100)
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
    theme=os.getenv('TEST_THEME','dark')
    (profile/'preferences.json').write_text(json.dumps({'settings':{'endpoint':f'http://127.0.0.1:{model.server_port}/v1','model':'Demo model','language':lang,'theme':theme},'recent':[]}))
    app=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',root],env={**os.environ,'EARAI_HOME':str(profile)},stdout=subprocess.PIPE,text=True)
    try:
        url=app.stdout.readline().strip()
        base,token=url.split('#')
        with sync_playwright() as pw:
            engine=(pw.firefox if os.getenv('FIREFOX') else pw.chromium if os.getenv('CHROMIUM') else pw.webkit).launch()
            width=int(os.getenv('EARAI_PREVIEW_WIDTH','1360'))
            page=engine.new_page(viewport={'width':width,'height':820},device_scale_factor=int(os.getenv('SCALE','1')))
            page.set_default_timeout(12500)
            errors=[]
            page.on('pageerror',lambda e:errors.append(e.message))
            def snap(name):
                page.mouse.move(0,0)
                page.wait_for_timeout(200)
                target=Path(os.environ.get('EARAI_SCREENSHOTS','/tmp'))
                target.mkdir(parents=True,exist_ok=True)
                page.screenshot(path=target/f'ear-lab-{lang}-{name}.png')
            try:
                page.goto(url)
                page.wait_for_selector('#status.online', state='attached')
                assert page.evaluate('''async () => {
                  await document.fonts.ready;
                  const family = getComputedStyle(document.querySelector('#shell > header')).fontFamily;
                  return family.startsWith('Onest') && Array.from(document.fonts).some(f => f.family.includes('Onest') && f.status === 'loaded');
                }'''), 'The locally bundled UI font must actually load'
                if not page.locator('#tree').is_visible():
                    page.click('#expand')
                page.click('#tree .file:has-text("cart.py")')
                page.wait_for_selector('.cm-line')
                snap('main')
                if page.locator('#editorCommands').is_visible():
                    command(page, 'lab', '#labButton')
                else:
                    page.click('#workspaceTools')
                    page.click('#labButton')
                page.wait_for_selector('#labRun:enabled')
                snap('empty')
                page.click('#labSample')
                page.wait_for_selector('#lab .sampleTitle',timeout=60000)
                assert page.locator('.labSplit .labOK').count()==1
                with page.expect_response('**/api/lab_require') as change:
                    page.check('#labRequire')
                assert change.value.ok
                page.click('#labRun')
                page.wait_for_selector('.labSplit .labError',timeout=60000)
                page.click('#lab [data-do=close]')
                if not page.locator('#prompt').is_visible():
                    page.click('#panelButton')
                page.fill('#prompt','Исправь расчёт скидки. Не меняй тесты.' if lang == 'ru' else 'Fix the discount calculation. Keep the tests.')
                page.press('#prompt','Enter')
                for n in range(2):
                    page.wait_for_selector('.labCompare')
                    assert page.locator('[data-do=approve]').is_disabled()
                    assert not page.locator('.ledgerResults').count()
                    assert page.evaluate('''() => {
                      const change = document.querySelector('.changeLedger');
                      const surface = getComputedStyle(change);
                      const chat = getComputedStyle(document.querySelector('#panelButton'));
                      const diff = getComputedStyle(change.querySelector(':scope > pre'));
                      const transparent = 'rgba(0, 0, 0, 0)';
                      const hasNoPaintedBorder = style => ['Top', 'Right', 'Bottom', 'Left'].every(side =>
                        parseFloat(style['border' + side + 'Width']) === 0 ||
                        style['border' + side + 'Color'] === transparent);
                      return surface.backgroundColor === transparent &&
                             hasNoPaintedBorder(surface) &&
                             hasNoPaintedBorder(chat) &&
                             diff.backgroundColor !== transparent &&
                             parseFloat(diff.borderTopLeftRadius) > 0 &&
                             !change.querySelector('.ledgerIndex');
                    }'''), 'The review is on the thread canvas with a rounded diff and no outlines or step numbering'
                    snap('diff' if n else 'initial')
                    page.click('.labCompare')
                    page.wait_for_selector('#labRun:enabled')
                    if n==1: snap('ready')
                    page.click('#labRun')
                    page.wait_for_selector('.labSplit section:nth-child(2)',timeout=60000)
                    assert page.locator('.labSplit .labError').count()==2-n
                    assert (root/'cart.py').read_text()==original
                    snap('pair'+str(n))
                    page.click('#lab [data-do=close]')
                    assert page.locator('.ledgerResults dt').all_inner_texts()==(
                        ['Baseline','With patch'] if lang=='en' else ['Исходник','С правкой'])
                    assert page.locator('.ledgerResults dd').first.inner_text()==('Failed · exit 1' if lang=='en' else 'Ошибка · код 1')
                    verdict=page.locator('.ledgerVerdict')
                    assert verdict.inner_text()==(
                        ('Ready to apply' if n else 'Apply blocked') if lang=='en' else
                        ('Можно применить' if n else 'Применение заблокировано'))
                    # The modal's close event reveals the decision on the next paint.
                    page.wait_for_function('''() => {
                      const list = document.querySelector('#messages').getBoundingClientRect();
                      const region = document.querySelector('.ledgerDecision .line').getBoundingClientRect();
                      return region.bottom <= list.bottom + 1 && region.left >= list.left && region.right <= list.right;
                    }''',timeout=2500)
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
