"""Capture a real local-model run against one disposable, protected project."""
from pathlib import Path
import tempfile, os, subprocess, json, urllib.request, time
from playwright.sync_api import sync_playwright
assets=Path(__file__).resolve().parent/'assets'
original='''SEATS = ("12A", "12B", "12C")


def assign(requested, taken):
    """Return the requested seat or first free seat. Return None if full."""
    return requested
'''
suite='''import unittest
from seats import assign


class FlightTest(unittest.TestCase):
    def test_window(self):
        self.assertEqual(assign("12A", set()), "12A")

    def test_double_booking(self):
        self.assertEqual(assign("12A", {"12A"}), "12B")

    def test_full_flight(self):
        self.assertIsNone(assign("12A", {"12A","12B","12C"}))

    def test_available_preference(self):
        self.assertEqual(assign("12C", {"12A"}), "12C")

    def test_aisle(self):
        self.assertEqual(assign("12A", {"12A","12B"}), "12C")
'''
with tempfile.TemporaryDirectory() as d:
    project=(Path(d)/'flight').resolve()
    home=Path(d)/'prefs'
    home.mkdir()
    project.mkdir()
    (project/'seats.py').write_text(original)
    (project/'test_seats.py').write_text(suite)
    cfg={'settings':{'language':'en','theme':'dark','reasoning':0,'temperature':0,'max_tokens':480,'permit_commands':False},'recent':[],'lab_required':[str(project)]}
    (home/'preferences.json').write_text(json.dumps(cfg))
    child=subprocess.Popen([os.getenv('EARAI_EXE','EARAI.app/Contents/MacOS/earai'),'--web',project],env={**os.environ,'EARAI_HOME':str(home)},stdout=subprocess.PIPE,text=True)
    owner=False
    try:
        url=child.stdout.readline().strip()
        base,token=url.split('#')
        def api(op,**k):
            req=urllib.request.Request(base+'api/'+op,json.dumps(k).encode(),{'X-EARAI':token,'Content-Type':'application/json'})
            return json.load(urllib.request.urlopen(req,timeout=200))
        if not api('status')['online']:
            print('Loading local model',flush=True)
            api('up')
            owner=True
        assert 'qwen4-35b' in api('status')['models']
        with sync_playwright() as pw:
            b=pw.chromium.launch()
            p=b.new_page(viewport={'width':1260,'height':774},device_scale_factor=2)
            p.goto(url)
            p.wait_for_selector('#status.online')
            def snap(name):
                p.mouse.move(0,0)
                p.wait_for_timeout(300)
                p.screenshot(path=assets/(name+'.png'))
            try:
                p.click('#tree .file:has-text("seats.py")')
                p.wait_for_selector('.cm-line')
                p.click('#mode')
                p.click('#popup [data-do=autonomy]')
                p.click('#modal .solid')
                p.fill('#prompt','Fix double booking. Edit seats.py only. Return None if full.')
                snap('request')
                p.press('#prompt','Enter')
                p.wait_for_selector('#send[title^="Stop"]')
                snap('work')
                p.wait_for_selector('#send[title^="Send"]',timeout=540000)
                t=api('chat',id=api('list')[0]['id'])['turns'][-1]
                print(t['answer'],t['error'],flush=True)
                print([(s['kind'],s['state']) for s in t['steps']],flush=True)
                edit=next(s for s in t['steps'] if s.get('lab') and s['state']=='ok' and s['title']=='seats.py')
                assert edit['automatic'] and edit['lab']['before']['exit']!=0
                assert edit['lab']['after']['evidence']['passed']==5
                print(edit['lab']['after']['output'],(project/'seats.py').read_text(),flush=True)
                assert (project/'test_seats.py').read_text()==suite
                snap('fixed')
                step=p.locator('#messages .step').filter(has=p.locator('.stepReport')).first
                step.locator(':scope > summary').click()
                snap('patch')
                logs=step.locator('.stepReport details')
                logs.last.locator('summary').click()
                logs.last.scroll_into_view_if_needed()
                snap('passing')
                logs.last.locator('summary').click()
                logs.first.locator('summary').click()
                logs.first.scroll_into_view_if_needed()
                logs.first.locator('pre').evaluate('(el)=>el.scrollTop=el.scrollHeight')
                snap('failing')
                p.click('#labButton')
                p.wait_for_selector('#labRun:enabled')
                p.click('#labRun')
                p.wait_for_selector('.labOK')
                snap('lab')
                assert not t['error'],t['error']
                print('LIVE FLIGHT PASS',flush=True)
            except Exception:
                print(p.inner_text('body')[-660:],flush=True)
                p.screenshot(path='target/flight/error.png')
                raise
            finally:b.close()
    finally:
        try:
            if owner: api('down')
        finally:
            child.terminate()
            child.wait(timeout=5)
