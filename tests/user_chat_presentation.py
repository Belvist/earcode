"""Checks sent user cards against an actual EarCode 0.3.3 binary and fixture provider."""
from pathlib import Path
from tempfile import TemporaryDirectory
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from urllib.parse import urlsplit
from playwright.sync_api import sync_playwright,expect
import os,json,sys,subprocess,threading

src=Path(os.environ.get('EARAI_QA_OUT','/tmp/earcode-chat-qa'))
src.mkdir(parents=True,exist_ok=True)
jrun=os.getenv('BROWSER','chromium')
base=False
exe=Path(os.environ['EARAI_EXE']).resolve()
class Provider(BaseHTTPRequestHandler):
    def log_message(self,*a):pass
    def do_GET(self):
        self.send_response(200); self.end_headers(); self.wfile.write(b'{"data":[{"id":"fixture"}]}')
    def do_POST(self):
        self.rfile.read(int(self.headers['Content-Length']))
        reply={"choices":[{"delta":{"content":"The checked-in file contains a total of 80."},"finish_reason":"stop"}]}
        self.send_response(200); self.send_header('content-type','text/event-stream');self.end_headers()
        self.wfile.write(f'data: {json.dumps(reply)}\n\ndata: [DONE]\n\n'.encode())
with ThreadingHTTPServer(('127.0.0.1',0),Provider) as stub,sync_playwright() as pw:
    threading.Thread(target=stub.serve_forever,daemon=True).start()
    engine=getattr(pw,jrun)
    browser=engine.launch(executable_path=os.environ.get('QA_BROWSER'),headless=True,args=['--disable-background-networking'] if jrun=='chromium' else [])
    cases=[('classic','en','light',1440),('black','ru','dark',1440),('editor','ru','dark',390),('editor','en','light',320)]
    if base:cases=cases[:2]
    for layout,lang,theme,width in cases:
      with TemporaryDirectory() as td:
        tmp=Path(td); profile=tmp/'profile';project=tmp/'fixture';profile.mkdir();project.mkdir()
        (project/'monthly').mkdir()
        (project/'Results.md').write_text('Checkout total: 80.')
        (project/'monthly'/'Results.md').write_text('Fixture duplicate filename.')
        (project/'notes_ОченьДлинноеИмяБезПробеловДляТестаПузыря1234567890.txt').write_text('Fixture long name.')
        (project/'diagram.svg').write_text('<svg xmlns="http://www.w3.org/2000/svg"></svg>')
        (profile/'preferences.json').write_text(json.dumps({'settings':{
            'endpoint':f'http://127.0.0.1:{stub.server_port}/v1','model':'fixture','theme':theme,
            'layout':layout,'language':lang,'mode':'agent','memory':False,'background_work':False}})
        )
        child=subprocess.Popen([str(exe),'--web','--port','0',project],env={
          'HOME':str(profile),'EARAI_HOME':str(profile),'PATH':os.environ['PATH'],'LANG':'C.UTF-8',
          'EARAI_DISABLE_UPDATE_CHECK':'1','NO_PROXY':'127.0.0.1,localhost',
        },stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
        try:
          url=child.stdout.readline().strip()
          assert url.startswith('http://127.0.0.1:')
          origin=url.split('#',1)[0]
          p=browser.new_page(viewport={'width':width,'height':900},locale='en-US',
            has_touch=width<500,device_scale_factor=1)
          p.set_default_timeout(7000)
          errs=[]; p.on('pageerror',lambda exc:errs.append(str(exc)))
          external=[]
          def route(r):
              if r.request.url.startswith(origin) or r.request.url.startswith('data:'):r.continue_()
              else:external.append(urlsplit(r.request.url).hostname);r.abort()
          p.route('**/*',route)
          p.goto(url)
          loc=p.locator
          loc('#tree .file[data-value="Results.md"]').wait_for(state='attached')
          if width>=500:
              # Exercise the genuine file tree controls.
              loc('#tree [data-do="folder"][data-value="monthly"]').click()
              for path in ('Results.md','monthly/Results.md','notes_ОченьДлинноеИмяБезПробеловДляТестаПузыря1234567890.txt','diagram.svg'):
                  row=loc('#tree .file[data-value="'+path+'"]')
                  row.hover()
                  loc('#tree .tree-attach[data-value='+json.dumps(path, ensure_ascii=False)+']').click()
          if not loc('#prompt').is_visible():loc('#panelButton').click()
          loc('#prompt').click()
          if width<500:
              loc('#prompt').press_sequentially('@Results')
              loc('#popup [data-do="add"][data-value="Results.md"]').first.click()
              loc('#prompt').fill('')
          loc('#prompt').press_sequentially('Check the order total.')
          expect(loc('#prompt')).to_have_value('Check the order total.')
          loc('#send').click()
          expect(loc('#messages .prose').last).to_contain_text('80.',timeout=8000)
          if base:
              assert not loc('#messages .userBubble').count()
              print('Baseline',jrun,layout,lang,width, 'no bubble', 'body px',loc('#messages .user > div').first.evaluate('el=>getComputedStyle(el).fontSize'),flush=True)
              p.close()
              continue
          b=loc('#messages .userBubble').last
          expect(b).to_be_visible()
          expect(b.locator('.turnAuthor')).to_have_text('Вы' if lang=='ru' else 'You')
          expect(b.locator('.userPrompt')).to_have_text('Check the order total.')
          assert b.evaluate("el => getComputedStyle(el).fontSize")=='13px'
          assert loc('#messages .prose').last.evaluate("el => getComputedStyle(el).fontSize")=='14px'
          assert 'Onest' in b.evaluate("el => getComputedStyle(el).fontFamily")
          assert b.evaluate("""el => {
              const r=el.getBoundingClientRect(), u=el.parentNode.getBoundingClientRect();
              return Math.abs(r.right-u.right) < 2 && r.width <= .92*u.width + 1 &&
                     [...el.querySelectorAll('.sentFile')].every(c => {
                         const b=c.getBoundingClientRect();
                         return b.left >= r.left-.5 && b.right <= r.right+.5 && b.height >= 43.5;
                     });
          }""")
          if width>=500:
              expect(b.locator('.sentFile')).to_have_count(4)
              assert b.locator('.sentFile').all_text_contents()[0].startswith('Results.md')
              assert b.locator('.sentFile').all_text_contents()[1].startswith('monthly/Results.md')
              assert b.locator('img,iframe,a[href]').count()==0
              assert b.locator('.sentFile').last.locator('[data-do]').count()==0
          p.screenshot(path=src/f'{jrun}-{layout}-{width}.png')
          if width>=500:
              b.locator('button.sentFile').nth(1).press('Enter')
              expect(loc('#tabs .fileTab.current [data-do="tab"][data-value="monthly/Results.md"]')).to_be_visible()
              # Tab and modal are real entry points; confirm neutral dark theme and settings hierarchy.
          settings=loc('[data-do="settings"]:visible').first
          if settings.count():
              settings.click()
              p.click('#prefTab1')
              expect(loc('#layoutChoice')).to_have_value(layout)
              assert 'Onest' in loc('#layoutChoice').evaluate("el=>getComputedStyle(el).fontFamily")
              assert loc('#preferences').evaluate('el=>el.scrollWidth <= el.clientWidth + 2')
              p.screenshot(path=src/f'{jrun}-settings-{layout}-{width}.png')
          assert not errs,errs
          assert not external,external
          print('Candidate',jrun,layout,lang,width,'PASS',flush=True)
          p.close()
        finally:
          child.terminate();child.wait(timeout=8)
    browser.close()
