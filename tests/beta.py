"""Exercise language, credentials, memory, parallel reviewers and actual process outcomes in isolation."""
import os, subprocess, tempfile, json, time, threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
from playwright.sync_api import sync_playwright
from editor_controls import chat_action

seen,keys=[],[]
class Model(BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def do_GET(self):
        keys.append(self.headers.get('Authorization'))
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"Local demo"}]}')
    def do_POST(self):
        messages=json.loads(self.rfile.read(int(self.headers['Content-Length'])))['messages']
        seen.append(messages)
        prompt=messages[-1]['content']
        if messages[0]['content'].startswith('Read-only reviewer'):
            time.sleep(.16)
            answer="Check edge cases and preserve the API."
        elif 'Tool result (plan)' in prompt:
            answer=json.dumps({'tool':'run','command':'exit 9'})
        elif 'Tool result (run)' in prompt:answer='The command failed.'
        elif 'Tool result (consult)' in prompt:answer='Used the consultation.'
        elif 'consult-task' in prompt:
            answer=json.dumps({'tool':'consult','role':'security','question':'Is token handling safe?'})
        elif 'Tool result (write)' in prompt:answer='Change refused.'
        elif 'unsafe-test' in prompt:
            answer=json.dumps({'tool':'write','path':'test_example.py','content':'assert True'})
        elif 'weaken-existing' in prompt:
            answer=json.dumps({'tool':'write','path':'test_existing.py','content':'assert total == 120'})
        elif 'team-task' in prompt:
            answer=json.dumps({'tool':'plan','items':['Read request','Run checks'],'done':1})
        elif 'repeat-history' in prompt:
            answer='The cache uses a short time limit. '*155
        else:answer='Cache status recorded.'
        self.send_response(200)
        self.send_header('Content-Type','text/event-stream')
        self.end_headers()
        self.wfile.write(('data: '+json.dumps({'choices':[{'delta':{'content':answer}}]})+'\n\ndata: [DONE]\n').encode())

with tempfile.TemporaryDirectory() as tmp,ThreadingHTTPServer(('127.0.0.1',0),Model) as model:
    threading.Thread(target=model.serve_forever,daemon=True).start()
    root=Path(tmp)/'workspace'
    root.mkdir()
    (root/'app.py').write_text("print('Проверка')\n")
    endpoint=f'http://127.0.0.1:{model.server_port}/v1'
    child=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',root],
        env={**os.environ,'EARAI_HOME':tmp+'/prefs','EARAI_API_KEY':'TEST_DEFAULT','EXAMPLE_SECRET':'SENSITIVE_TEST_VALUE'},stdout=subprocess.PIPE,text=True)
    url=child.stdout.readline().strip()
    base,token=url.split('#')
    try:
        with sync_playwright() as pw:
            engine=(pw.firefox if os.getenv('FIREFOX') else pw.chromium if os.getenv('CHROMIUM') else pw.webkit).launch()
            p=engine.new_page(viewport={'width':1216,'height':808})
            p.set_default_timeout(5300)
            errors=[]
            p.on('pageerror',lambda e:errors.append(e.message))
            def snap(name):
                p.wait_for_timeout(230)
                p.screenshot(path=f'/tmp/ear-{name}.png')
            def api(op,payload=None,code=200):
                res=p.request.post(base+'api/'+op,headers={'X-EARAI':token},data=payload or {})
                assert res.status==code,(op,res.status)
                return res
            def tab(i):
                p.click(f'[data-section="{i}"]')
            def send(text):
                p.fill('#prompt',text)
                p.press('#prompt','Enter')
            def save():
                p.click('#modal .solid')
                p.wait_for_selector('#modal',state='hidden')
            try:
                p.goto(url)
                p.wait_for_selector('#tree .file')
                p.click('[data-do=settings]')
                snap('settings-ru')
                p.fill('#address',endpoint)
                p.click('[data-do=test]')
                p.wait_for_selector('#testResult:has-text("Сервер подключён")')
                assert keys[-1]==None
                p.fill('#keyField','SESSION_TEST_KEY')
                p.click('[data-do=test]')
                try:
                    p.wait_for_selector('#testResult:has-text("Сервер подключён")')
                except Exception:
                    print('DEBUG testResult:', p.inner_text('#testResult'))
                    print('DEBUG autosaveState:', p.inner_text('#autosaveState'))
                    print('DEBUG modalError:', p.inner_text('#modalError'))
                    print('DEBUG toast:', p.inner_text('#toast'))
                    print('DEBUG errors:', errors)
                    _dbg = api('status', {'endpoint': p.input_value('#address'), 'model': p.input_value('#modelId')})
                    print('DEBUG statusNow:', _dbg.status, _dbg.text()[:300])
                    raise
                assert keys[-1]=='Bearer SESSION_TEST_KEY'
                tab(2)
                p.select_option('#teamSize','3')
                tab(1)
                p.select_option('#language','en')
                save()
                p.wait_for_selector('html[lang=en] #status.online', state='attached')
                p.wait_for_selector('#tree .file')
                snap('english')
                if p.locator('#editorViewChoice').is_visible():
                    p.click('#editorViewChoice')
                    assert 'Canvas' in p.inner_text('#popup [data-do=editorSurface][data-value="canvas"]')
                    p.keyboard.press('Escape')
                else:
                    assert 'Canvas' in p.inner_text('#surfaceMode [data-surface="canvas"]')
                assert 'Проверка' in p.inner_text('#sourceCode')
                assert 'SESSION_TEST_KEY' not in (Path(tmp)/'prefs/preferences.json').read_text()
                profile = api('init')
                assert 'SESSION_TEST_KEY' not in profile.text()
                assert profile.json()['has_key']
                # Associate the assertion with a fresh authenticated probe
                # after the language reload, not a stale preview request.
                before_probe = len(keys)
                assert api('status').json()['online']
                assert len(keys) > before_probe and keys[-1]=='Bearer SESSION_TEST_KEY'
                p.click('[data-do=settings]')
                snap('settings-en')
                tab(2)
                p.select_option('#teamSize','3')
                save()
                send('team-task')
                p.wait_for_selector('.review')
                p.wait_for_function("() => document.querySelectorAll('.step').length >= 4")
                assert p.locator('.step').count()==4
                snap('team')
                p.click('[data-do=approve]')
                p.wait_for_selector('.prose:has-text("The command failed.")')
                assert 'Command failed' in p.inner_text('.proof')
                assert len([s for s in seen if s[0]['content'].startswith('Read-only reviewer')])==3
                p.click('[data-do=settings]')
                tab(2)
                p.select_option('#teamSize','0')
                save()
                chat_action(p, 'new', '#new')
                send('unsafe-test')
                p.wait_for_selector('.prose:has-text("Change refused.")')
                assert not (root/'test_example.py').exists()
                assert 'Blocked change' in seen[-1][-1]['content']
                (root/'test_existing.py').write_text('assert total == 80')
                chat_action(p, 'new', '#new')
                send('weaken-existing')
                p.wait_for_selector('.prose:has-text("Change refused.")')
                assert 'Existing tests are protected' in seen[-1][-1]['content']
                assert (root/'test_existing.py').read_text()=='assert total == 80'
                assert 'SENSITIVE_TEST_VALUE' not in api('terminal',{'command':'printenv EXAMPLE_SECRET'}).text()
                assert api('bridge',{'action':'enable'}).ok
                info=api('bridge').json()
                headers={'Authorization':'Bearer '+info['key']}
                assert p.request.get(info['url']+'/models').status==401
                assert p.request.get(info['url']+'/models',headers=headers).ok
                assert p.request.get(info['url']+'/models',headers={**headers,'Origin':'https://example.org'}).status==401
                data={'model':'Local demo','messages':[{'role':'user','content':'ok'}]}
                for stream in (False,True):
                    r=p.request.post(info['url']+'/chat/completions',headers=headers,data={**data,'stream':stream})
                    assert r.ok and 'Cache status' in r.text()
                api('bridge',{'action':'disable'})
                assert p.request.get(info['url']+'/models',headers=headers).status==401
                def ask(text,id=''):
                    lines=[json.loads(line) for line in api('send',{'id':id,'prompt':text}).text().splitlines() if line.strip()]
                    return lines[-1]['chat']
                c=ask('quartz cache previous note')
                r=ask('quartz lookup')
                assert r['turns'][0]['memory'] and any('quartz cache' in m['content'] for m in seen[-1])
                api('delete',{'id':c['id']})
                assert not any(x['id']==c['id'] for x in api('memory',{'query':'quartz'}).json())
                thread=ask('repeat-history')
                for i in range(3):thread=ask('repeat-history',thread['id'])
                cfg=api('init').json()['settings']
                snapshot=next((Path(tmp)/'prefs/chats').rglob(thread['id']+'.json'))
                original=snapshot.read_bytes()
                ask('new question',thread['id'])
                short=len(json.dumps(seen[-1]))
                snapshot.write_bytes(original)
                api('settings',{'settings':{**cfg,'compact':False}})
                ask('new question',thread['id'])
                long=len(json.dumps(seen[-1]))
                assert short<long
                print('History request bytes with compact mode / full',short,long,flush=True)
                send('consult-task')
                p.wait_for_selector('.prose:has-text("Used the consultation.")')
                assert any(m[0]['content'].startswith('You are the security consultant') and 'Is token handling safe?' in m[-1]['content'] for m in seen)
                assert any('Tool result (consult)' in m[-1]['content'] and 'Cache status recorded.' in m[-1]['content'] for m in seen)
                api('settings',{'settings':{**cfg,'endpoint':'https://example.org/v1'}},400)
                api('settings',{'settings':{**cfg,'endpoint':'https://api.openai.com/v1'}})
                assert not api('init').json()['has_key']
                api('send',{'prompt':'blocked without confirmation'},400)
                assert not api('bridge',{'action':'enable'}).json()['key']
                assert not errors,errors
                print('Beta PASS: English, key boundaries, reviewers, plan, process failure, unsafe test rejection, bridge, memory, compression, cloud guard')
            except Exception:
                snap('beta-failure')
                print(errors,p.inner_text('body')[-440:])
                raise
            finally:engine.close()
    finally:
        child.terminate()
        child.wait()
        model.shutdown()
