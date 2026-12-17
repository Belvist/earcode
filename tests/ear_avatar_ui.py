from pathlib import Path
from tempfile import TemporaryDirectory
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit
import base64, json, os, re, subprocess, threading
from playwright.sync_api import expect, sync_playwright

root=Path(os.environ.get('EARAI_QA_OUT', '/tmp/earcode-avatar-qa'))
root.mkdir(parents=True,exist_ok=True)
workspaceRoot=Path(__file__).resolve().parents[1]
binary=Path(os.environ['EARAI_EXE']).resolve()
ui=workspaceRoot/'ui'
held=threading.Event()
finish=threading.Event()
held.set(); finish.set()
variant={}
for state in ('idle','thinking','checking','relief'):
    name='earcode-cloud'+('-'+state if state!='idle' else '')
    for still in (False,True):
        path=ui/(name+('-still' if still and state in ('thinking','checking') else '')+'.svg')
        variant[(state,still)]='data:image/svg+xml;base64,'+base64.b64encode(path.read_bytes()).decode()
class Model(BaseHTTPRequestHandler):
    def log_message(self,*_): pass
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type','application/json')
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"Local fixture"}]}')
    def do_POST(self):
        req=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        last=req['messages'][-1]['content']
        self.send_response(200)
        self.send_header('Content-Type','text/event-stream')
        self.end_headers()
        def write(content, reason=None):
            reply={'choices':[{'delta':{'content':content},'finish_reason':reason}]}
            self.wfile.write(f"data: {json.dumps(reply)}\n\n".encode())
            self.wfile.flush()
        try:
            if 'Discuss naming' in last:
                held.wait(10)
                write('Проверяю правку в лаборатории. '+'Обычный текст, а не вызов инструмента. '*18)
                finish.wait(10)
                write('Никакой проверки не запускалось.','stop')
            elif 'Wait and stop' in last:
                held.wait(10)
                write('End.','stop')
            elif last.startswith('Tool result'):
                write('Проверку подтвердить не могу.','stop')
            else:
                write(json.dumps({'tool':'edit','path':'total.py','old':'a - b','new':'a + b'}),'stop')
            self.wfile.write(b'data: [DONE]\n\n')
        except (BrokenPipeError, ConnectionResetError): pass

observer_script="""() => {
window.avatarStates=[];
const copy=(item)=>{
 if(item instanceof Element && item.matches('.agentCloud')) window.avatarStates.push(item.dataset.expression);
};
window.avatarObserver=new MutationObserver(mutations=>{
 for(const m of mutations){
   if(m.type==='attributes'){ if(m.oldValue) window.avatarStates.push(m.oldValue); copy(m.target); }
   for(const n of m.addedNodes) {
     copy(n);
     if(n instanceof Element) n.querySelectorAll('.agentCloud').forEach(copy);
   }
 }
});
window.avatarObserver.observe(document.querySelector('#messages'),
  {childList:true, subtree:true, attributes:true, attributeFilter:['data-expression'],attributeOldValue:true});
}"""
with sync_playwright() as auth:
    for engine in os.getenv('ENGINES','chromium,webkit').split(','):
        browser=getattr(auth,engine).launch(executable_path=os.environ.get('QA_BROWSER'),headless=True)
        for width in map(int,os.getenv('WIDTHS','1440,390').split(',')):
            out=root/'proof'/f'{engine}-{width}'
            out.mkdir(parents=True,exist_ok=True)
            with TemporaryDirectory(dir=out) as tmp, ThreadingHTTPServer(('127.0.0.1',0),Model) as model:
                threading.Thread(target=model.serve_forever,daemon=True).start()
                p=Path(tmp); workspace=p/'Cart'; home=p/'profile'
                workspace.mkdir();home.mkdir()
                original="def total(a,b):\n    return a - b\n"
                (workspace/'total.py').write_text(original)
                (workspace/'test_total.py').write_text('''import unittest
from total import total
class T(unittest.TestCase):
    def test_add(self): self.assertEqual(total(6,3),9)
''')
                (home/'preferences.json').write_text(json.dumps({'settings':{
                    'endpoint':f'http://127.0.0.1:{model.server_port}/v1','model':'Local fixture',
                    'language':('ru' if width>=1000 else 'en'),'theme':('light' if width>=1000 else 'dark'),'layout':'editor','background_work':False,'auto_resume':False,
                    'memory':False,'permit_commands':False,
                }}))
                env={k:v for k,v in os.environ.items() if k in ('PATH','LANG','LC_ALL')}
                env.update(HOME=str(home),EARAI_HOME=str(home),EARAI_DISABLE_UPDATE_CHECK='1',NO_PROXY='127.0.0.1,localhost',TMPDIR=tmp)
                proc=subprocess.Popen([binary,'--web','--port','0',workspace],env=env,
                                     stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
                page=browser.new_page(viewport={'width':width,'height':870},device_scale_factor=2,reduced_motion='no-preference')
                l=page.locator
                bad=[]
                page.on('pageerror',lambda e:bad.append(str(e)))
                sent=[]
                page.on('request',lambda r:sent.append(urlsplit(r.url).path))
                def route(r):
                    url=urlsplit(r.request.url)
                    if url.hostname!='127.0.0.1': return r.abort()
                    if os.getenv('OVERLAY','0')=='1' and url.path in ('/app.js','/app.en.js'):
                        bundle='bundle.en.js' if url.path.endswith('.en.js') else 'bundle.js'
                        return r.fulfill(status=200,content_type='text/javascript',body=(ui/bundle).read_bytes())
                    if os.getenv('OVERLAY','0')=='1' and url.path=='/studio.css':
                        return r.fulfill(status=200,content_type='text/css',body=(ui/'studio.css').read_bytes())
                    r.continue_()
                page.route('**/*',route)
                def expression(name,still=False):
                    a=l('.byline .agentCloud').last
                    expect(a).to_have_attribute('data-expression',name)
                    expect(a).to_be_visible()
                    src=variant[(name,still)]
                    img=a.locator('img')
                    for _ in range(24):
                        if img.evaluate('el=>el.currentSrc')==src: break
                        page.wait_for_timeout(75)
                    assert img.evaluate('async el=>{await el.decode();return [el.getBoundingClientRect().width,el.naturalWidth] }')==[22,128]
                    assert img.evaluate('el=>el.currentSrc')==src
                    assert a.get_attribute('aria-hidden')=='true'
                    expect(l('.byline button[data-do=responseInfo]').last).to_have_accessible_name('Сведения о модели' if width>=1000 else 'Model details')
                    return img
                def snap(n):
                    page.mouse.move(0,0)
                    page.evaluate('document.fonts.ready')
                    page.screenshot(path=out/n,animations='disabled',caret='hide')
                def start(text):
                    l('#prompt').fill(text);l('#send').click()
                def capture_states():
                    return page.evaluate('window.avatarStates.slice()')
                try:
                    base,token=proc.stdout.readline().strip().split('#')
                    page.goto(base+'#'+token)
                    expect(l('#status')).to_have_class('online')
                    assert '#' not in page.url
                    expect(l('#shell')).to_have_class(re.compile(r'\beditor-preview\b'))
                    if not l('#room .chatHead').is_visible():l('#panelButton').click()
                    page.evaluate(observer_script)
                    held.clear(); finish.clear()
                    start('Discuss naming')
                    img=expression('thinking')
                    expect(l('.turnState').last).to_contain_text('ответа модели' if width>=1000 else 'Waiting for the model')
                    snap('cloud-thinking.png')
                    page.emulate_media(reduced_motion='reduce')
                    img=expression('thinking',True)
                    s1=img.screenshot()
                    page.wait_for_timeout(550)
                    assert img.screenshot()==s1
                    page.emulate_media(reduced_motion='no-preference')
                    expression('thinking')
                    held.set()
                    expect(l('.turnState').last).to_have_text('Модель отвечает' if width>=1000 else 'Receiving model response')
                    expression('idle')
                    finish.set()
                    expect(l('.turnState').last).to_have_attribute('data-phase','done')
                    expression('relief')
                    snap('cloud-relief.png')
                    assert 'checking' not in capture_states(),capture_states()
                    held.clear()
                    start('Wait and stop')
                    expression('thinking')
                    l('#send').click()
                    expect(l('#taskLifecycle')).to_have_attribute('data-phase','stopped')
                    assert l('.byline picture').last.get_attribute('data-expression')=='idle'
                    held.set()
                    start('Correct total')
                    expect(l('.changeLedger [data-do=approve]')).to_be_enabled()
                    expect(l('.turnState').last).to_have_attribute('data-phase','decision')
                    assert l('.byline picture').last.get_attribute('data-expression')=='idle'
                    assert 'checking' not in capture_states(),capture_states()
                    # Stop rather than approve: no project code may change in this fixture.
                    l('#send').click()
                    expect(l('#taskLifecycle')).to_have_attribute('data-phase','stopped')
                    r=page.request.post(base.rstrip('/')+'/api/lab_require',headers={'X-EARAI':token},data={'root':str(workspace),'required':True})
                    assert r.ok, (r.status,r.text()[:140])
                    l('#mode').click()
                    l('#popup [data-do=autonomy]').click()
                    l('#modal .solid').click()
                    expect(l('#autonomy')).to_have_attribute('aria-pressed','true')
                    start('Verify total under protected policy')
                    expect(l('.turnState').last).not_to_have_attribute('data-phase','work',timeout=15000)
                    assert 'checking' in capture_states(),capture_states()
                    expect(l('.byline picture').last).to_have_attribute('data-expression','idle')
                    assert (workspace/'total.py').read_text()==original
                    assert not page.locator('.proof[data-check=current]').count()
                    assert not bad,bad
                    observed=capture_states()
                    page.goto(base+'?avatar=off#'+token)
                    expect(l('#status')).to_have_class('online')
                    assert 'avatar=off' in page.url
                    if not l('#room .chatHead').is_visible():l('#panelButton').click()
                    start('Discuss naming')
                    expect(l('.agentTurn .turnState').last).not_to_have_text('')
                    assert not l('.agentCloud').count()
                    print(engine,width,'PASS real thinking / prose idle / stop idle / awaiting approval idle / real protected action checking / unchanged file / reduced motion still / opt-out',observed,flush=True)
                finally:
                    held.set(); finish.set()
                    page.close();proc.terminate();proc.wait(timeout=7)
        browser.close()
