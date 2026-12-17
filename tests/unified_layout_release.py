"""Release gate: legacy Classic profile launches one layout, without preview flags."""
import json, os, re, select, subprocess, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from playwright.sync_api import expect, sync_playwright

class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        blob=b'{"data":[{"id":"layout-check"}]}'
        self.send_response(200); self.send_header('Content-Type','application/json'); self.end_headers(); self.wfile.write(blob)
    def do_POST(self):
        self.rfile.read(int(self.headers['Content-Length']))
        blob=b'data: {"choices":[{"delta":{"content":"Ready."},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n'
        self.send_response(200); self.send_header('Content-Type','text/event-stream'); self.end_headers(); self.wfile.write(blob)

def check(browser, server, locale, width, layout, theme):
    with TemporaryDirectory(prefix='ear-layout.') as tmp:
        base=Path(tmp).resolve()
        root,home=base/'work',base/'profile'
        root.mkdir(); home.mkdir()
        (root/'hello.py').write_text('print("hello")\n')
        settings={'theme':theme,'language':locale,'endpoint':f'http://127.0.0.1:{server.server_port}/v1','model':'layout-check','mode':'agent','background_work':False,'permit_commands':False}
        if layout is not None: settings['layout']=layout
        (home/'preferences.json').write_text(json.dumps({'onboarded':True,'settings':settings}))
        proc=subprocess.Popen([os.environ['EARAI_EXE'],'--web',str(root)],env={**os.environ,'EARAI_HOME':str(home),'EARAI_DISABLE_UPDATE_CHECK':'1'},stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
        page=browser.new_page(viewport={'width':width,'height':865},color_scheme='dark' if theme=='light' else 'light')
        try:
            assert select.select([proc.stdout],[],[],12)[0]
            url=proc.stdout.readline().strip()
            assert url.startswith('http://127.0.0.1:') and '?' not in url.split('#')[0]
            page.goto(url)
            expect(page.locator('#status')).to_have_class('online')
            expect(page.locator('#shell')).to_have_class(re.compile(r'\beditor-preview\b'))
            if theme=='dark':
                expect(page.locator('html')).to_have_class('dark')
                expect(page.locator('#shell > header')).to_have_css('background-color','rgb(0, 0, 0)')
            else: expect(page.locator('html')).not_to_have_class('dark')
            prompt=page.locator('#prompt')
            if not prompt.is_visible(): page.locator('#panelButton').press('Enter')
            prompt.fill('Say ready')
            page.locator('#send').click()
            expect(page.locator('.prose').last).to_contain_text('Ready.')
            expect(page.locator('.byline .agentCloud img').last).to_be_visible()
            page.locator('footer [data-do=settings]').press('Enter')
            expect(page.locator('#preferences')).to_be_visible()
            page.get_by_role('tab',name=re.compile('Интерфейс|Appearance|Interface')).click()
            expect(page.locator('#layoutChoice')).to_have_count(0)
            expect(page.locator('#themeChoice option')).to_have_count(2)
            expect(page.locator('#themeChoice')).to_have_value(theme)
            print(f'PASS: {locale} {width}px stored layout={layout} theme={theme}; Editor + Ear on normal URL, two themes, no split')
        finally:
            page.close()
            proc.terminate(); proc.wait(timeout=8)

if __name__=='__main__':
    with ThreadingHTTPServer(('127.0.0.1',0),Fixture) as server, sync_playwright() as pw:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        for engine, locale, width, layout, theme in [(pw.webkit,'ru',1440,'classic','dark'),(pw.chromium,'en',390,'classic','light'),(pw.webkit,'en',1100,None,'light'),(pw.chromium,'ru',741,'black','dark')]:
            browser=engine.launch()
            try: check(browser,server,locale,width,layout,theme)
            finally: browser.close()
