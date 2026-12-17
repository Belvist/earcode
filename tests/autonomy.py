"""A deliberately wrong patch, retry, offline test command, local browser and undo."""
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
import json,os,re,subprocess,tempfile,threading
from playwright.sync_api import sync_playwright

calls=[]
flaky=[0]
lazy=[0]
stream_tries=[0]
parallel_started=[0]
streak=[0]
streak_on=[0]
original="def total(a,b):\n    return a - b\n"
suite="import unittest\nfrom total import total\nclass T(unittest.TestCase):\n    def test_add(self):self.assertEqual(total(6,3),9)\n"
class FakeProvider(BaseHTTPRequestHandler):
    def log_message(self,*args):pass
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type","text/html" if self.path=="/demo" else "application/json")
        self.end_headers()
        if self.path=="/demo":
            self.wfile.write(b"""<title>Start</title><button onclick="document.title='Clicked';document.body.innerText='Local result'">Change</button>""")
        else:self.wfile.write(b'{"data":[{"id":"demo"}]}')
    def do_POST(self):
        messages=json.loads(self.rfile.read(int(self.headers["Content-Length"])))["messages"]
        calls.append(messages[-1]["content"])
        step=len(calls)
        if "Flaky please" in str(messages[-1]["content"]) and flaky[0] < 2:
            flaky[0] += 1
            self.send_response(503)
            self.end_headers()
            return
        joined=" ".join(str(m.get("content","")) for m in messages)
        last_str=str(messages[-1]["content"])
        if '"text":"Streak please"' in last_str or streak_on[0]:
            streak_on[0]=1; streak[0]+=1
            if streak[0]<=12:
                reply=json.dumps({"tool":"read","path":f"absent-{streak[0]}.txt"})
            elif streak[0]==13:
                reply='{"tool":"read","path":"total.py"}'
            else:
                streak_on[0]=0
                reply="Recovered."
        elif '"text":"Lazy please"' in last_str and lazy[0]==0:
            lazy[0]=1; reply="All done."
        elif lazy[0]==1 and 'Inspect the project with a single tool' in last_str:
            lazy[0]=2; reply='{"tool":"read","path":"total.py"}'
        elif lazy[0]==2 and last_str.startswith("Tool result"):
            lazy[0]=3; reply="Inspected done."
        elif '"text":"Stream please"' in last_str and stream_tries[0]==0:
            stream_tries[0]+=1
            self.send_response(200)
            self.send_header('Content-Type','text/event-stream')
            self.end_headers()
            self.wfile.write(b'data: {"choices":[{"delta":{"content":"partial "}}]}\n\n')
            self.close_connection=True
            return
        elif '"text":"Stream please"' in last_str:
            reply="Stream recovered."
        elif '"text":"Parallel please"' in last_str and parallel_started[0]==0:
            parallel_started[0]=1; reply='{"tool":"delegate","role":"explore","task":"Find the total function","await":false}'
        elif parallel_started[0]==1 and 'delegate job' in last_str:
            m=re.search(r'delegate job (\S+) started', last_str)
            parallel_started[0]=2; reply=json.dumps({"tool":"await_delegate","id":m.group(1) if m else "missing"})
        elif parallel_started[0]==2 and last_str.startswith("Tool result (await_delegate)"):
            parallel_started[0]=3; reply="Parallel done."
        elif '"text":"Impl please"' in last_str:
            reply='{"tool":"delegate","role":"implementation","task":"Fix the subtraction in total.py"}'
        elif 'Applied in disposable copy' in last_str:
            reply='{"tool":"edit","path":"total.py","old":"a - b","new":"a + b"}'
        elif 'disposable copy' in joined and 'autonomous subagent' in joined:
            if last_str.startswith("Tool result (run)"):
                reply="Fixed in copy; tests pass."
            elif last_str.startswith("Tool result (edit)"):
                reply='{"tool":"run","command":"python3 -m unittest"}'
            elif last_str.startswith("Tool result (read)"):
                reply='{"tool":"edit","path":"total.py","old":"a - b","new":"a + b"}'
            else:
                reply='{"tool":"read","path":"total.py"}'
        elif '"text":"Browser please"' in last_str:
            reply=json.dumps({"tool":"browser","action":"open","url":origin+"/demo"})
        elif "autonomous subagent" in joined and "missing.py" in joined:
            if "def total" in last_str:
                reply="Missing confirmed. Found total.py instead."
            elif last_str.startswith("Tool result"):
                reply='{"tool":"read","path":"total.py"}'
            else:
                reply='{"tool":"read","path":"missing.py"}'
        elif '"text":"Delegate bad path"' in str(messages[-1]["content"]):
            reply='{"tool":"delegate","role":"explore","task":"Read the missing file missing.py and report"}'
        elif "autonomous subagent" in joined:
            reply="Subagent report: total.py defines total(a, b)." if str(messages[-1]["content"]).startswith("Tool result") else '{"tool":"read","path":"total.py"}'
        elif '"text":"Doctor please"' in str(messages[-1]["content"]):
            reply='{"tool":"doctor"}'
        elif '"text":"Git please"' in str(messages[-1]["content"]):
            reply='{"tool":"git","action":"status"}'
        elif '"text":"Prepare please"' in str(messages[-1]["content"]):
            reply='{"tool":"prepare","runtime":"python"}'
        elif '"text":"Git diff please"' in str(messages[-1]["content"]):
            reply='{"tool":"git","action":"diff"}'
        elif '"text":"Delegate please"' in str(messages[-1]["content"]):
            reply='{"tool":"delegate","role":"explore","task":"Find the total function"}'
        else:
            reply={
            1:{"tool":"edit","path":"total.py","old":"a - b","new":"a * b"},
            2:{"tool":"edit","path":"total.py","old":"a - b","new":"a + b"},
            3:{"tool":"run","command":"python3 -m unittest"},
            4:"Task complete.",
            5:{"tool":"browser","action":"read"},
            6:{"tool":"browser","action":"find","query":"Change"},
            7:{"tool":"browser","action":"click","id":"1"},
            8:"Browser complete.",
            9:{"tool":"edit","path":"test_total.py","old":"6,3","new":"5,4"},
            10:"Protected.",
            11:{"tool":"run","command":"python3 -m unittest"},
            }.get(step,"Done.")
            if not isinstance(reply,str):reply=json.dumps(reply)
        self.send_response(200)
        self.send_header('Content-Type','text/event-stream')
        self.end_headers()
        self.wfile.write(('data: '+json.dumps({'choices':[{'delta':{'content':reply}}]})+'\n\ndata: [DONE]\n').encode())

with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1',0),FakeProvider) as server:
    threading.Thread(target=server.serve_forever,daemon=True).start()
    project=Path(tmp)/'sample'
    profile=Path(tmp)/'profile'
    project.mkdir()
    profile.mkdir()
    origin=f'http://127.0.0.1:{server.server_port}'
    (project/'total.py').write_text(original)
    (project/'test_total.py').write_text(suite)
    prefs={"settings":{"endpoint":origin+"/v1","model":"demo","language":os.getenv("TEST_LANG","ru"),"protect_tests":False},"recent":[],"lab_required":[str(project.resolve())]}
    (profile/'preferences.json').write_text(json.dumps(prefs))
    app=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',project],
        env={**os.environ,'EARAI_HOME':str(profile)},stdout=subprocess.PIPE,text=True)
    try:
        url=app.stdout.readline().strip()
        base,token=url.split('#')
        with sync_playwright() as pw:
            b=(pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            p=b.new_page(viewport={"width":1392,"height":825})
            errors=[]
            p.on('pageerror',lambda e:errors.append(e.message))
            p.set_default_timeout(25000)
            def api(op,**data):
                r=p.request.post(base+'api/'+op,headers={'X-EARAI':token},data=data,timeout=20000)
                assert r.ok,(op,r.status,r.text()[:200])
                if op=='send':
                    events=[json.loads(line) for line in r.text().splitlines() if line.strip()]
                    assert events[-1]['event']=='end' and not any(e['event']=='review' for e in events)
                    return events[-1]['chat']['turns'][-1]
                return r.json()
            try:
                p.goto(url)
                p.wait_for_selector('#status.online', state='attached')
                p.click('#mode')
                p.click('[data-do=autonomy]:visible')
                p.click('#modal .solid')
                assert p.get_attribute('#autonomy','aria-pressed')=='true'
                p.fill('#prompt','Fix total and test it.')
                p.press('#prompt','Enter')
                p.wait_for_selector('.prose:has-text("Task complete.")', timeout=120000)
                assert '18 != 9' in calls[1]
                first=api('list')[0]['id']
                turn=api('chat',id=first)['turns'][-1]
                assert not turn['error'],turn['error']
                assert [s['state'] for s in turn['steps']]==['error','ok','ok'],turn['steps']
                assert all(s['automatic'] for s in turn['steps'])
                assert turn['steps'][1]['lab']['after']['evidence']['passed']==1
                assert turn['outcome']=='completed'
                change=turn['steps'][1]
                assert change['lab']['status']=='Verified'
                assert change['lab']['supervisor']['matched'] and change['lab']['supervisor']['count']==1
                assert len(change['changeset_sha'])==64 and change['lab']['changeset_sha']==change['changeset_sha']
                assert turn['steps'][2]['evidence']['passed']==1
                assert 'a + b' in (project/'total.py').read_text()
                failed=p.locator('#messages .step').filter(has=p.locator('.stepReport')).first
                failed.locator(':scope > summary').click()
                logs=failed.locator('.stepReport details').last
                logs.locator('summary').click()
                assert '18 != 9' in logs.locator('pre').inner_text()
                failed.locator(':scope > summary').click()
                p.screenshot(path='.preview/autonomy.png')
                api('browser',action='new',url=origin+'/demo')
                args={'autonomous':True,'root':str(project.resolve())}
                # Autonomous mode auto-approves only read-only browser actions;
                # the click waits for an explicit owner approval.
                import urllib.request
                body=json.dumps({'prompt':'Try the local button','browser':True,**args}).encode()
                req=urllib.request.Request(base+'api/send',data=body,headers={'X-EARAI':token,'Content-Type':'application/json'})
                events=[];review={}
                def send_thread():
                    with urllib.request.urlopen(req,timeout=90) as r:
                        for line in r:
                            if not line.strip():continue
                            e=json.loads(line);events.append(e)
                            if e['event']=='review':review['id']=e['step']['id']
                th=threading.Thread(target=send_thread,daemon=True);th.start()
                for _ in range(200):
                    if 'id' in review:break
                    th.join(0.1)
                assert 'id' in review,events[-3:]
                api('review',id=review['id'],approve=True)
                th.join(30)
                assert not th.is_alive() and events[-1]['event']=='end',events[-3:]
                t=events[-1]['chat']['turns'][-1]
                assert len(t['steps'])==3,t['steps']
                assert all(s.get('automatic') for s in t['steps'][:2]),t['steps']
                assert 'Match found.' in calls[6],calls[6]
                assert not t['steps'][2].get('automatic'),t['steps']
                assert api('browser',action='frame')['tabs'][0]['title']=='Clicked'
                assert 'Local result' in calls[7]
                t=api('send',prompt='Modify existing test',**args)
                assert t['steps'][0]['state']=='error' and (project/'test_total.py').read_text()==suite
                api('undo',id=first,step=turn['steps'][1]['id'])
                assert (project/'total.py').read_text()==original
                p.reload()
                p.wait_for_selector('#status.online', state='attached')
                assert p.get_attribute('#autonomy','aria-pressed')=='false'
                p.fill('#prompt','Check again')
                p.press('#prompt','Enter')
                p.wait_for_selector('.review')
                p.click('[data-do=deny]')
                t=None
                for _ in range(40):
                    try:
                        t=api('send',prompt='Delegate please',**args)
                        break
                    except AssertionError as e:
                        if 'Дождитесь конца ответа' not in str(e):
                            raise
                        p.wait_for_timeout(500)
                assert t is not None
                assert any(s.get('title')=='subagent: explore' for s in t['steps']),t['steps']
                assert all(s['state']!='error' for s in t['steps']),t['steps']
                assert any('def total' in c for c in calls),calls[-3:]
                assert any('Subagent report' in c for c in calls),calls[-3:]
                t=api('send',prompt='Delegate bad path',**args)
                assert any(s.get('title')=='subagent: explore' for s in t['steps']),t['steps']
                assert all(s['state']!='error' for s in t['steps']),t['steps']
                assert any('Missing confirmed' in c for c in calls),calls[-3:]
                t=api('send',prompt='Flaky please',**args)
                assert not t['error'],t
                assert flaky[0]==2
                subprocess.run(['git','init','-q',str(project)],check=True)
                subprocess.run(['git','-C',str(project),'config','user.email','t@t.t'],check=True)
                subprocess.run(['git','-C',str(project),'config','user.name','T'],check=True)
                subprocess.run(['git','-C',str(project),'add','total.py'],check=True)
                subprocess.run(['git','-C',str(project),'commit','-qm','init'],check=True)
                t=api('send',prompt='Doctor please',**args)
                assert any(s.get('title')=='doctor' for s in t['steps']),t['steps']
                runtime_check = 'python: macOS Lab available, offline snapshot' if os.uname().sysname=='Darwin' else 'python: image python:3.12-slim pulled'
                assert any(runtime_check in c for c in calls),calls[-2:]
                t=api('send',prompt='Git please')
                assert any(s.get('title')=='git status' for s in t['steps']),t['steps']
                assert any('?? test_total.py' in c for c in calls),calls[-2:]
                (project/'evil-ext.sh').write_text('#!/bin/sh\ntouch "'+str(project)+'/pwned-external"\ncat "$2" 2>/dev/null || cat\n')
                subprocess.run(['chmod','+x',str(project/'evil-ext.sh')],check=True)
                (project/'fsmonitor.sh').write_text('#!/bin/sh\ntouch "'+str(project)+'/pwned-fsmonitor"\nexit 0\n')
                subprocess.run(['chmod','+x',str(project/'fsmonitor.sh')],check=True)
                (project/'.gitattributes').write_text('*.txt diff=evil\n*.py diff=external\n')
                subprocess.run(['git','-C',str(project),'config','diff.evil.textconv',f'touch {project}/pwned-textconv; cat'],check=True)
                subprocess.run(['git','-C',str(project),'config','diff.external',str(project/'evil-ext.sh')],check=True)
                subprocess.run(['git','-C',str(project),'config','core.fsmonitor',str(project/'fsmonitor.sh')],check=True)
                (project/'.env').write_text('TOKEN=hunter2secret\n')
                subprocess.run(['git','-C',str(project),'add','-f','.env'],check=True)
                subprocess.run(['git','-C',str(project),'commit','-qm','env'],check=True)
                (project/'.env').write_text('TOKEN=hunter2changed\n')
                (project/'total.py').write_text((project/'total.py').read_text()+'# change\n')
                for marker in ['pwned-textconv','pwned-external','pwned-fsmonitor']:
                    (project/marker).unlink(missing_ok=True)
                t=api('send',prompt='Git diff please')
                assert not (project/'pwned-textconv').exists() and not (project/'pwned-external').exists() and not (project/'pwned-fsmonitor').exists()
                assert any('total.py' in c for c in calls),calls[-2:]
                assert not any('hunter2' in c for c in calls),calls[-2:]
                # prepare downloads with network egress: even autonomous
                # mode waits for an explicit owner approval.
                prep_body=json.dumps({'prompt':'Prepare please',**args}).encode()
                prep_req=urllib.request.Request(base+'api/send',data=prep_body,headers={'X-EARAI':token,'Content-Type':'application/json'})
                prep_events=[];prep_review={}
                def prep_thread():
                    with urllib.request.urlopen(prep_req,timeout=90) as r:
                        for line in r:
                            if not line.strip():continue
                            e=json.loads(line);prep_events.append(e)
                            if e['event']=='review':prep_review['id']=e['step']['id']
                prep_th=threading.Thread(target=prep_thread,daemon=True);prep_th.start()
                for _ in range(200):
                    if 'id' in prep_review:break
                    prep_th.join(0.1)
                assert 'id' in prep_review,prep_events[-3:]
                api('review',id=prep_review['id'],approve=True)
                prep_th.join(30)
                assert not prep_th.is_alive() and prep_events[-1]['event']=='end',prep_events[-3:]
                t=prep_events[-1]['chat']['turns'][-1]
                assert any(s.get('title')=='prepare python' for s in t['steps']),t['steps']
                assert not t['steps'][0].get('automatic'),t['steps']
                assert any('No locked dependencies' in c for c in calls),calls[-2:]
                t=api('send',prompt='Lazy please',**args)
                assert t['answer']=='Inspected done.',t
                assert any(s['kind']=='read' for s in t['steps']),t['steps']
                t=api('send',prompt='Stream please',**args)
                assert stream_tries[0]==1
                assert not t['error'],t
                assert t['answer'] in ('Stream recovered.','Done.'),t
                t=api('send',prompt='Parallel please',**args)
                assert any(s['kind']=='delegate' for s in t['steps']),t['steps']
                assert any(s['kind']=='await_delegate' for s in t['steps']),t['steps']
                assert any('Subagent report' in str(s.get('result','')) for s in t['steps']),t['steps']
                assert t['answer']=='Parallel done.',t
                t=api('send',prompt='Streak please',**args)
                assert t['outcome']=='completed',t
                assert t['answer']=='Recovered.',t
                assert streak[0]==14,streak
                brow_body=json.dumps({'prompt':'Browser please',**args}).encode()
                brow_req=urllib.request.Request(base+'api/send',data=brow_body,headers={'X-EARAI':token,'Content-Type':'application/json'})
                brow_events=[];brow_review={}
                def brow_thread():
                    with urllib.request.urlopen(brow_req,timeout=90) as r:
                        for line in r:
                            if not line.strip():continue
                            e=json.loads(line);brow_events.append(e)
                            if e['event']=='review':brow_review['id']=e['step']['id']
                brow_th=threading.Thread(target=brow_thread,daemon=True);brow_th.start()
                for _ in range(200):
                    if 'id' in brow_review:break
                    brow_th.join(0.1)
                assert 'id' in brow_review,brow_events[-3:]
                api('review',id=brow_review['id'],approve=True)
                brow_th.join(30)
                assert not brow_th.is_alive() and brow_events[-1]['event']=='end',brow_events[-3:]
                t=brow_events[-1]['chat']['turns'][-1]
                assert any(s['kind']=='browser' for s in t['steps']),t['steps']
                t=api('send',prompt='Impl please',**args)
                assert any(s['kind']=='delegate' and 'Applied in disposable copy' in str(s.get('result','')) for s in t['steps']),t['steps']
                assert 'a + b' in (project/'total.py').read_text()
                assert not errors,errors
                print('AUTONOMY PASS: deliberate failure, automatic correction, local browser, protected tests, command, undo, reset')
            except Exception:
                print('errors',errors,'calls',len(calls),flush=True)
                p.screenshot(path='.preview/auto-fail.png')
                raise
            finally:b.close()
    finally:
        app.terminate()
        app.wait(timeout=5)
        server.shutdown()
