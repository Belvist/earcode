"""Exercise live owner tasks, targeted delivery, loop recovery and helper overflow."""
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from urllib.error import HTTPError
from urllib.request import Request, urlopen

release = threading.Event()
started = {name:threading.Event() for name in ('design','other')}
helper_calls = []
actions = {}
lookup = {"tool":"read","path":"sample.txt"}


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        messages = data["messages"]
        if "autonomous subagent" in messages[0]["content"]:
            helper_calls.append(data)
            if len(helper_calls)==2:
                self.send_response(400)
                self.end_headers()
                self.wfile.write(b'{"error":{"code":"context_length_exceeded"}}')
                return
            reply = lookup if len(helper_calls)==1 else "Helper observed the marker."
        else:
            name = next(k for k in actions if 'fixture-'+k in messages[1]['content'])
            if name in started and not started[name].is_set():
                started[name].set()
                release.wait(30)
            reply = next(actions[name], "Finished.")
        content = reply if isinstance(reply,str) else json.dumps(reply)
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.end_headers()
        payload = {"choices":[{"delta":{"content":content},"finish_reason":"stop"}]}
        self.wfile.write(f"data: {json.dumps(payload)}\n\ndata: [DONE]\n\n".encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(('127.0.0.1',0),Provider) as server:
    root = Path(tmp).resolve()/'project'
    home = root.parent/'profile'
    root.mkdir()
    home.mkdir()
    (root/'sample.txt').write_text("marker\n"+"sample text. "*220)
    (root/'other.txt').write_text('other evidence')
    threading.Thread(target=server.serve_forever,daemon=True).start()
    settings = dict(model='fixture',mode='agent',language='en',memory=False,
                    endpoint=f'http://127.0.0.1:{server.server_port}/v1')
    (home/'preferences.json').write_text(json.dumps({'settings':settings}))
    app = subprocess.Popen([os.environ.get('EARAI_EXE','target/release/earai'),'--web',root],
                           stdout=subprocess.PIPE,text=True,env={**os.environ,'EARAI_HOME':str(home)})
    try:
        base, token = app.stdout.readline().strip().split('#')

        def api(op, **args):
            req = Request(base+'api/'+op,json.dumps(args).encode(),
                          {'Content-Type':'application/json','X-EARAI':token})
            with urlopen(req,timeout=45) as stream:
                if op!='send':
                    return json.load(stream)
                rows = [json.loads(line) for line in stream if line.strip()]
                assert rows[-1]['event']=='end',rows[-1]
                return rows[-1]['chat']['turns'][-1]

        def run(name, script, linked=True):
            actions[name]=iter(script)
            return api('send',root=str(root),prompt='fixture-'+name,background=True,sharing=linked)

        for args in [dict(desktop="Terminal"),dict(desktop="TextEdit",sharing=True),
                     dict(desktop="Calculator",mode="plan")]:
            try:
                api('send',prompt='unexpected',root=str(root),**args)
                raise AssertionError('desktop scope bypass')
            except HTTPError as error:
                assert error.code==400
        with ThreadPoolExecutor(2) as pool:
            design=pool.submit(run,'design',[lookup])
            other=pool.submit(run,'other',[lookup])
            try:
                assert all(e.wait(12) for e in started.values())
                jobs=api('runs')
                target=next(row['turn_id'] for row in jobs if 'design' in row['title'])
                turn=run('logic',[{'tool':'team_status'},
                                  {'tool':'share','to':'stale-id','text':'no-delivery'},
                                  {'tool':'share','to':target,'text':'layout-contract'}])
                steps=turn['steps']
                assert any(s['kind']=='team_status' and target in s['result'] for s in steps),steps
                assert [s['state'] for s in steps if s['kind']=='share']==['error','ok'],steps
            finally:
                release.set()
            received=lambda job: [s['result'] for s in job.result()['steps'] if s['kind']=='peer']
            notes=received(design)
            assert len(notes)==1 and 'layout-contract' in notes[0] and not received(other),notes
        turn=run('helper',[{'tool':'delegate','role':'explore','task':'read sample.txt'}],False)
        assert len(helper_calls)==3 and helper_calls[2]['max_tokens'] < helper_calls[1]['max_tokens']
        assert 'marker' in str(helper_calls[2]['messages']) and 'read sample.txt' in str(helper_calls[2]['messages'])
        assert any(s['state']=='ok' and 'Helper observed' in s['result'] for s in turn['steps'])
        turn=run('loop',[lookup]*4+[{'tool':'read','path':'other.txt'}],False)
        assert turn['outcome']=='completed' and any(s.get('title')=='other.txt' for s in turn['steps']),turn
        turn=run('stuck',[lookup]*12,False)
        assert turn['outcome']=='incomplete' and turn['calls']<=6,turn['outcome']
        print('PASS targeted handoff, stale recipient, no broadcast, desktop guards, helper recovery, bounded loop')
    finally:
        release.set()
        app.terminate()
        app.wait(timeout=8)
