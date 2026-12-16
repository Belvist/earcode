"""Negative, process-level policy tests on disposable files, using no live account."""
import json, os, subprocess, tempfile, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request,urlopen
from urllib.error import HTTPError
from pathlib import Path


class Provider(BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_POST(self):
        messages=json.loads(self.rfile.read(int(self.headers['Content-Length'])))['messages']
        system=messages[0]['content']
        if system.startswith('Read-only reviewer'):
            answer='Review requested.'
        elif system.startswith('You are an independent verifier'):
            assert 'Changeset SHA-256' in messages[-1]['content']
            if scenario=='unavailable':
                self.send_error(503)
                return
            answer={'reject':'VERDICT: ISSUES incorrect','approve':'VERDICT: OK'}.get(scenario,'No verdict')
        elif any('Tool result (' in m['content'] for m in messages):
            answer='Finished.'
        elif scenario=='denied':
            answer=json.dumps(dict(tool='write',path='unexpected.txt',content='denied',approved=True))
        elif scenario=='new-module':
            answer=json.dumps(dict(tool='write',path='add.py',content='def add(a,b):return a+b\n'))
        elif scenario=='lab':
            answer=json.dumps(dict(tool='edit',path='total.py',old='a-b',new='a*b'))
        else:
            answer=json.dumps(dict(tool='edit',path='total.py',old='a-b',new='a+b'))
        self.send_response(200)
        self.send_header('Content-Type','text/event-stream')
        self.end_headers()
        self.wfile.write(('data: '+json.dumps({'choices':[{'delta':{'content':answer}}]})+'\n\ndata: [DONE]\n').encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1',0),Provider) as srv:
    threading.Thread(target=srv.serve_forever,daemon=True).start()
    home=Path(tmp)/'profile'
    home.mkdir()
    root=Path(tmp)/'src'
    root.mkdir()
    file=root/'total.py'
    old='def total(a,b):return a-b\n'
    file.write_text(old)
    (home/'preferences.json').write_text(json.dumps({'settings':{'endpoint':f'http://127.0.0.1:{srv.server_port}/v1','model':'fixture'},'recent':[]}))
    proc=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',root],
                          stdout=subprocess.PIPE,text=True,env={**os.environ,'EARAI_HOME':str(home)})
    def api(op,**args):
        req=Request(base+'api/'+op,data=json.dumps(args).encode(),headers={'X-EARAI':token,'Content-Type':'application/json'})
        with urlopen(req,timeout=70) as res:
            if op=='send':
                events=[json.loads(row) for row in res if row.strip()]
                assert events[-1]['event']=='end',events[-1]['event']
                return api('chat',id=events[-1]['chat']['id'])['turns'][-1]
            return json.load(res)
    try:
        base,token=proc.stdout.readline().strip().split('#')
        for folder in (home, home/'chats',home/'worktrees',home/'logs',Path(tmp)):
            folder.mkdir(exist_ok=True)
            try: api('open',path=str(folder))
            except HTTPError as e: assert e.code == 400
            else: raise AssertionError("profile boundary")
        for op in ['nonexistent' ,'commit']:
            try: api(op,path='unexpected.txt',content='denied')
            except HTTPError as e: assert e.code in (400,403)
            else: raise AssertionError(op)
        for scenario,expected in [('denied',None),('reject','verification_rejected'),('unavailable','verification_unavailable'),('invalid','verification_incomplete'),('approve','completed')]:
            turn=api('send',root=str(root.resolve()),autonomous=True,allow_untested=True,team=int(scenario!='denied'),prompt=scenario)
            assert not (root/'unexpected.txt').exists()
            if expected:
                assert turn['outcome']==expected,(scenario,turn['outcome'])
            else: assert turn['steps'][0]['state']=='error'
            if expected and scenario!='approve':
                edits=[s for s in turn['steps'] if s['kind']=='edit']
                assert edits and all(s['state']=='undone' for s in edits),scenario
                stored=[json.loads(f.read_text()) for f in (home/'chats').rglob('*.json')]
                assert not any(s['id'] in c['undo'] for s in edits for c in stored)
            if scenario=='approve':
                assert file.read_text()==old.replace('a-b','a+b')
                edit=next(s for s in turn['steps'] if s['kind']=='edit')
                verifier=next(s for s in turn['steps'] if s['kind']=='verifier')
                assert edit['changeset_sha']==verifier['changeset_sha']
                file.write_text(old)
            else: assert file.read_text()==old
            print(scenario,'OK',flush=True)
        # An OK reviewer never replaces execution evidence. The earlier
        # reviewer-only fixture explicitly waived tests for that one request.
        scenario='approve'
        turn=api('send',root=str(root.resolve()),autonomous=True,team=1,prompt='approve')
        assert turn['outcome']!='completed' and file.read_text()==old,turn
        assert any(s.get('suite_passed') is False for s in turn['steps']),turn
        scenario='lab'
        api('lab_require',required=True)
        # This suite prints a successful result, but no supported independent
        # example binds the edited module to that result.
        suite='import unittest\nclass Demo(unittest.TestCase):\n def test_fixture(self):self.assertEqual(3+2,5)\n'
        (root/'test_unrelated.py').write_text(suite)
        turn=api('send',root=str(root.resolve()),autonomous=True,prompt='check')
        assert turn['outcome']=='verification_rejected',turn['outcome']
        step=turn['steps'][0]
        assert step['state']=='error' and step['lab']['status']=='PassedUntrusted',step['state']
        assert file.read_text()==old
        assert (root/'test_unrelated.py').read_text()==suite
        assert not list(home.rglob('txn-*.json'))
        print('Independent gate PASS — unrelated green test did not authorize a write')
        new=Path(tmp)/'new'
        new.mkdir()
        original=('import unittest\nfrom add import add\nclass T(unittest.TestCase):\n'
                  ' def test_one(self):self.assertEqual(add(2,1),3)\n'
                  ' def test_two(self):self.assertEqual(add(-2,1),-1)\n')
        (new/'test_add.py').write_text(original)
        api('open',path=str(new.resolve()))
        api('lab_require',required=True)
        scenario='new-module'
        turn=api('send',root=str(new.resolve()),autonomous=True,prompt='add the missing module')
        assert turn['outcome']=='completed',turn.get('error')
        report=turn['steps'][0]['lab']
        assert report['before']['exit']==1 and report['after']['evidence']['passed']==2
        assert report['status']=='Verified' and report['supervisor']['matched']
        assert report['supervisor']['count']==2 and (new/'test_add.py').read_text()==original
        assert (new/'add.py').read_text()=='def add(a,b):return a+b\n'
        print('New module PASS — two independent examples, unchanged original suite')
    finally:
        proc.terminate()
        proc.wait(timeout=8)
        srv.shutdown()
