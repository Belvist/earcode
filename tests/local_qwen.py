"""Opt-in live smoke test. Uses only a fresh temporary workspace and the local Qwen profile."""
import ast, json, os, pathlib, subprocess, tempfile, time, urllib.request, urllib.error

def call(op, data=None, stream=False):
    req = urllib.request.Request(base + 'api/'+op, json.dumps(data or {}).encode(),
                                 {'X-EARAI': token, 'Content-Type': 'application/json'})
    try:
        response = urllib.request.urlopen(req, timeout=360)
    except urllib.error.HTTPError as e:
        raise RuntimeError(e.read().decode()) from e
    return response if stream else json.load(response)

with tempfile.TemporaryDirectory() as tmp:
    project = pathlib.Path(tmp)/'demo'
    project.mkdir()
    automatic=os.getenv('EARAI_QWEN_AUTO')=='1'
    suite=('import unittest\nfrom add import add\nclass TestSum(unittest.TestCase):\n'
           '    def test_add(self): self.assertEqual(add(20,-5),15)\n')
    if automatic:
        (project/'test_add.py').write_text(suite)
    child = subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',project],
        env={**os.environ,'EARAI_HOME':str(pathlib.Path(tmp)/'data')},stdout=subprocess.PIPE,text=True)
    base, token=child.stdout.readline().strip().split('#')
    started = False
    try:
        status=call('status')
        if not status['online']:
            print('Starting local driver',flush=True)
            call('up')
            started=True
        print(call('status'),flush=True)
        cfg=call('init')['settings']
        cfg.update(reasoning=0,max_tokens=256)
        call('settings',{'settings':cfg})
        if automatic:
            call('lab_require',{'required':True})
        start=time.monotonic()
        events=call('send',{'autonomous':automatic,'root':str(project.resolve()),'prompt':'Инструментом write создай add.py с функцией def add(a,b): return a+b. Потом ответь одним словом. Без команд.'},True)
        step=None
        finished=False
        for raw in events:
            if not raw.strip(): continue
            e=json.loads(raw)
            if e['event']=='text':
                print(e['delta'],end='',flush=True)
            else:
                print(round(time.monotonic()-start,2),str(e)[:550],flush=True)
            if automatic and e['event']=='step' and e['step']['kind']=='write':
                p=e['step']
                assert p['title']=='add.py' and p['automatic'] and p['state']=='ok',p
                assert p['lab']['status']=='Verified' and p['lab']['supervisor']['matched']
                assert p['lab']['before']['exit']!=0
                assert p['lab']['after']['evidence']['passed']==1
                assert (project/'test_add.py').read_text()==suite
                step=p['id']
            if e['event']=='review':
                assert not automatic, 'unexpected review'
                p=e['step']
                approve=p['kind']=='write' and p['title']=='add.py' and '+def add(' in p['diff']
                call('review',{'id':p['id'],'approve':approve})
                if approve:step=p['id']
            if e['event']=='end':
                assert not e['chat']['turns'][-1]['error']
                assert step
                tree = ast.parse((project/'add.py').read_text())
                expected = ast.parse('def add(a,b): return a+b')
                assert ast.dump(tree)==ast.dump(expected),ast.dump(tree)
                call('undo',{'id':e['chat']['id'],'step':step})
                assert not (project/'add.py').exists()
                finished=True
        assert finished, 'missing end event'
        print('LIVE AUTONOMOUS COMPARISON + UNDO PASS' if automatic else 'LIVE SMOKE PASS',flush=True)
    finally:
        try:
            if started:
                call('stop')
                for attempt in range(20):
                    try:
                        call('down')
                        break
                    except RuntimeError as exc:
                        if attempt == 19 or 'Дождитесь' not in str(exc):
                            raise
                        time.sleep(.25)
        finally:
            child.terminate()
            child.wait()
