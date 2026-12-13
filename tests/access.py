"""Local integration tests for authorization, private responses and revocation.
All traffic is confined to one temporary workspace and loopback fixtures.
"""
import http.client
import json
import os
import ssl
import subprocess
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

begun = threading.Event()
release = threading.Event()


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        if "wait-for-cancel" in body["messages"][-1]["content"]:
            begun.set()
            release.wait(30)
        try:
            self.wfile.write(b'data: {"choices":[{"delta":{"content":"done"}}]}\n\ndata: [DONE]\n\n')
        except (ConnectionResetError, BrokenPipeError):
            pass


def request(path, data, headers=None, *, paired=False, status=200):
    if paired:
        conn = http.client.HTTPSConnection("127.0.0.1",8443,context=ctx,timeout=8)
        auth = {"X-EARAI":"paired", "Origin":"https://127.0.0.1:8443", "Cookie":cookie}
    else:
        conn = http.client.HTTPConnection("127.0.0.1",port,timeout=8)
        auth = {"X-EARAI": token} if path.startswith("/api/") else {}
    try:
        conn.request("POST",path,json.dumps(data),{**auth,"Content-Type":"application/json",**(headers or {})})
        resp = conn.getresponse()
        assert resp.status==status,(path,resp.status,status)
        assert resp.getheader('cache-control')=='no-store'
        assert resp.getheader('x-content-type-options')=='nosniff'
        assert resp.getheader('x-frame-options')=='DENY'
        return resp.read(),resp.getheader("set-cookie")
    finally:
        conn.close()


def owner(op,**args):
    raw,_=request("/api/"+op,args)
    return json.loads(raw)


def next_task():
    deadline=time.monotonic()+3
    while True:
        try:
            raw,_=request("/api/send",{"prompt":"resume"})
        except AssertionError as err:
            if err.args[0]!=("/api/send",400,200) or time.monotonic()>deadline:
                raise
            time.sleep(.04)
            continue
        events=[json.loads(line) for line in raw.splitlines() if line.strip()]
        assert events[-1]["event"]=="end"
        assert events[-1]["chat"]["turns"][-1]["answer"]=="done"
        return


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1",0),Model) as mock:
    threading.Thread(target=mock.serve_forever,daemon=True).start()
    project=Path(tmp)/"demo"
    project.mkdir()
    (project/"file.py").write_text("print(1)")
    binary=os.getenv('EARAI_EXE','target/release/earai')
    proc=subprocess.Popen([binary,'--web',project], env={**os.environ,"EARAI_HOME":tmp+"/profile",
        "EARAI_PAIR_LOOPBACK":"1"},stdout=subprocess.PIPE,text=True)
    try:
        url=urlsplit(proc.stdout.readline().strip())
        port,token=url.port,url.fragment
        request('/api/init',{},{"Origin":"https://example.invalid"},status=403)
        request('/api/init',{},{"X-EARAI":""},status=403)
        cfg=owner('init')['settings']
        cfg.update(endpoint=f'http://127.0.0.1:{mock.server_port}/v1',model="demo",mode="chat")
        owner('settings',settings=cfg)
        with ThreadPoolExecutor(1) as pool:
            for streaming in (True,False):
                begun.clear()
                # The old secret must not keep a model job alive after a revoke or rotation.
                key=owner('bridge',action='enable')['key']
                authorization={"Authorization":"Bearer "+key}
                body={"messages":[{"role":"user","content":"wait-for-cancel"}],"model":"demo","stream":streaming}
                pending=pool.submit(request,'/v1/chat/completions',body,authorization,status=200 if streaming else 401)
                assert begun.wait(5)
                owner('bridge',action='disable' if streaming else 'enable')
                raw,_=pending.result(4)
                assert b'"content":"done"' not in raw
                request('/v1/chat/completions',body,authorization,status=401)
                next_task()
            owner('bridge',action='disable')
            net=owner('devices',action='enable',ip="127.0.0.1")
            assert net["url"]=="https://127.0.0.1:8443"
            cert=ssl.get_server_certificate(('127.0.0.1',8443))
            ctx=ssl.create_default_context(cadata=cert)
            cookie=""
            request('/api/pair',{'pin':net['pin']},{'Origin':'https://example.invalid'},paired=True,status=403)
            check,header=request('/api/pair',{'pin':net['pin'],'name':'test'},paired=True)
            assert all(flag in header for flag in ('Secure','HttpOnly','SameSite=Strict','Path=/'))
            cookie=header.split(';')[0]
            d=owner('devices',action='status')['devices'][0]
            assert json.loads(check)['check']==d['check']
            request('/api/init',{},paired=True,status=403)
            owner('devices',action='approve',id=d['id'],edit=True)
            assert json.loads(request('/api/access',{},paired=True)[0])['session']==d['id']
            begun.clear()
            live=pool.submit(request,'/api/send',{'mode':'chat','prompt':'wait-for-cancel','session':d['id']},paired=True)
            assert begun.wait(5)
            owner('devices',action='revoke',id=d['id'])
            raw,_=live.result(4)
            events=[json.loads(line) for line in raw.splitlines() if line.strip()]
            last=events[-1]['chat']['turns'][-1]
            assert last['error'] and not last['answer']
            request('/api/read',{'path':'file.py'},paired=True,status=403)
            next_task()
            owner('devices',action='disable')
            print('ACCESS PASS: headers, origin, key rotation, blocking/stream cancellation, device revoke and next turn')
    finally:
        release.set()
        mock.shutdown()
        proc.terminate()
        proc.wait(timeout=8)
