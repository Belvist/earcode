"""Run a real disposable Lab, including cancellation and host isolation."""
import json, os, pathlib, subprocess, tempfile, threading, time, urllib.request
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)/'demo'
    root.mkdir()
    (root/'price.py').write_text('x=80\n')
    (root/'test_price.py').write_text('import unittest\nfrom price import x\nclass T(unittest.TestCase):\n def test_price(self): self.assertEqual(x,80)\n')
    (root/'.env').write_text('NEVER_COPY')
    (root/'other').symlink_to(root/'.env')
    (root/'demo.js').write_text("const test = require('node:test'); test('add',()=>require('assert').equal(1+1,2))")
    (root/'test.rs').write_text('#[test] fn sum(){assert_eq!(1+1,2);}')
    child=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',root],stdout=subprocess.PIPE,text=True,
          env={**os.environ,'EARAI_HOME':tmp+'/config','EARAI_API_KEY':'SECRET'})
    url,token=child.stdout.readline().strip().split('#')
    def api(op, body={}, status=200):
        req=urllib.request.Request(url+'api/'+op,data=json.dumps(body).encode(),
            headers={'X-EARAI':token,'Content-Type':'application/json'})
        try:
            r=urllib.request.urlopen(req,timeout=35)
        except urllib.error.HTTPError as exc:
            r=exc
        data=json.load(r)
        assert r.status==status,(status,r.status,data)
        return data
    def lab(runtime,command,code=0):
        r=api('lab_run',{'command':command,'runtime':runtime})
        print(runtime,r['after']['exit'],r['after']['output'][:360],flush=True)
        assert r['after']['exit']==code, r
        assert r['before'] is None
        return r
    try:
        info=api('lab_info')
        print(info,flush=True)
        if os.uname().sysname == 'Darwin':
            import shlex, socket
            assert info["local"] and all("macOS" in i["image"] for i in info["images"])
            # Even a known absolute path and an active loopback listener must be inaccessible.
            outside=Path(tmp)/"outside"
            outside.write_text("owner-only")
            with socket.socket() as listener:
                listener.bind(("127.0.0.1",0))
                listener.listen()
                probe = f"""
import os, pathlib, socket, errno
p=pathlib.Path({str(outside.resolve())!r})
assert not os.environ.get("EARAI_API_KEY")
for operation in (p.read_text, lambda: p.write_text("bad"),
                  lambda: pathlib.Path({str(root.resolve())!r}, "price.py").read_text(),
                  lambda: socket.create_connection({listener.getsockname()!r},timeout=1)):
    try: operation()
    except PermissionError as e: assert e.errno in (errno.EPERM, errno.EACCES)
    else: raise AssertionError("isolation failure")
print("boundaries enforced")
"""
                assert "boundaries enforced" in lab("python","python3 -c "+shlex.quote(probe))["after"]["output"]
                assert outside.read_text()=="owner-only"
        res=lab('python','python3 -m unittest')
        assert res['after']['evidence']['passed']==1
        lab('python','set -e; test "$(id -u)" != "0"; test ! -f .env; test ! -e other; test -z "$EARAI_API_KEY"; test ! -S /var/run/docker.sock; test ! -e /sys/class/net/eth0; echo x=9 > price.py; touch temporary')
        assert not (root/'temporary').exists()
        assert (root/'price.py').read_text()=='x=80\n'
        lab('python','test ! -e temporary && python3 -m unittest')
        (root/'demo.js').rename(root/'demo.test.js')
        node=lab('node','node --test')['after']['evidence']
        assert node['passed']==node['discovered']==1,node
        (root/'Cargo.toml').write_text('[package]\nname="sample"\nversion="0.1.0"\nedition="2021"\n[lib]\npath="test.rs"\n')
        rust=lab('rust','cargo test --offline')['after']['evidence']
        assert rust['passed']==rust['discovered']==1,rust
        lab('rust','rustc --test test.rs -o test && ./test')
        lab('python','exit 8',8)
        api('lab_run',{'runtime':'invalid','command':'true'},400)
        api('lab_run',{'runtime':'python','command':'true','id':'unknown'},400)
        with ThreadPoolExecutor(1) as pool:
            pending=pool.submit(api,'lab_run',{'runtime':'python','command':'sleep 30'},400)
            time.sleep(1)
            api('lab_stop')
            assert 'Остановлено' in pending.result(10)['error']
        print('Lab PASS',flush=True)
    finally:
        child.terminate()
        child.wait()
