"""Real background service, concurrent chats and Chromium on loopback."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
from threading import Event, Thread
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen
from urllib.error import HTTPError

gates = {k: Event() for k in ("owner", "blocked")}
calls = {}
edit = dict(tool="edit", path="a.txt", old="first", new="second")


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        page = f'<!doctype html><title>{self.path}</title><p style="width:650px">{self.path}</p><button></button>'
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header('Content-Length',str(len(page.encode())))
        self.end_headers()
        self.wfile.write(page.encode())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        messages = json.dumps(body["messages"])
        key = next(k for k in ("audit", "owner", "peer", "later", "blocked", "never", "stale", "disk") if "fixture-" + k in messages)
        n = calls.get(key, 0) + 1
        calls[key] = n
        reply = "Done."
        if key in gates and n == 2:
            gates[key].wait(20)
        if key in ("owner", "peer", "blocked") and n == 1:
            reply = edit
        elif key == "later":
            reply = dict(tool="read", path="a.txt") if n == 1 else "Read latest."
        elif key == "audit" and n == 1:
            reply = dict(tool="browser", action="audit")
        elif key == "stale":
            reply = {1: dict(tool="edit", path="calc.py",old="0",new="1"),
                     2: dict(tool="run",command="python3 -m unittest"),
                     3: dict(tool="edit",path="calc.py",old="1",new="2")}.get(n, reply)
        elif key == "disk" and n <= 2:
            if n == 2:
                (root / "a.txt").write_text("external\n")
            reply = dict(tool="read", path="a.txt")
        event = {"choices":[{"delta":{"content":reply if isinstance(reply,str) else json.dumps(reply)},"finish_reason":"stop"}]}
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.end_headers()
        try:
            self.wfile.write(("data: "+json.dumps(event)+"\n\ndata: [DONE]\n\n").encode())
        except BrokenPipeError:
            pass


def command(flag):
    return subprocess.run([exe, flag, str(root)], env=env, text=True, capture_output=True, timeout=18)


def api(op, **args):
    req = Request(base+"api/"+op, data=json.dumps(args).encode(),
                  headers={"X-EARAI":token,"Content-Type":"application/json"})
    with urlopen(req, timeout=40 if op=="browser" and args.get("action")=="open" else 30) as res:
        if op == "send":
            return next(json.loads(line) for line in res if line.strip())
        return json.load(res)


def wait(fn):
    until = time.monotonic()+32
    while time.monotonic()<until:
        value = fn()
        if value:
            return value
        time.sleep(.08)
    raise AssertionError((calls,api("runs")))


def done(start):
    wait(lambda: not any(r["id"] == start["id"] for r in api("runs")))
    return api("chat",id=start["id"])["turns"][-1]


def launch(key, **kw):
    start=api("send", prompt="fixture-"+key, background=True, root=str(root), **kw)
    assert start["event"] == "begin",start
    return start


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1",0),Model) as server:
    Thread(target=server.serve_forever,daemon=True).start()
    exe=os.environ.get("EARAI_EXE","target/release/earai")
    home,root=Path(tmp)/"profile",(Path(tmp)/"project").resolve()
    home.mkdir()
    root.mkdir()
    env={**os.environ,"EARAI_HOME":str(home)}
    site=f"http://127.0.0.1:{server.server_port}"
    (home/"preferences.json").write_text(json.dumps({"settings":{"endpoint":site+"/v1","model":"fixture","memory":False}}))
    (root/"a.txt").write_text("first\n")
    proc=command("--background")
    assert not proc.returncode,proc.stderr
    base,token=proc.stdout.strip().split("#")
    try:
        opts=dict(autonomous=True,allow_untested=True,sharing=True)
        owner=launch("owner",**opts)
        wait(lambda: calls.get("owner")==2)
        assert command("--background").stdout==proc.stdout
        assert command("--stop-service").returncode!=0
        peer=launch("peer",**opts)
        denied=done(peer)
        assert "reserved" in denied["steps"][0]["result"],denied
        later=launch("later",after_turn=owner["turn_id"],**opts)
        assert any(r["waiting"]==owner["turn_id"] for r in api("runs"))
        assert "later" not in calls
        gates["owner"].set()
        assert done(owner)["outcome"]=="completed"
        result=done(later)
        assert result["outcome"]=="completed" and "second" in result["steps"][1]["result"],result
        (root/"a.txt").write_text("first\n")
        blocked=launch("blocked",**opts)
        wait(lambda: calls.get("blocked")==2)
        never=launch("never",after_turn=blocked["turn_id"])
        api("stop",run_chat=blocked["id"],run_turn=blocked["turn_id"])
        gates["blocked"].set()
        assert done(never)["outcome"]=="failed" and "never" not in calls
        assert (root/"a.txt").read_text()=="first\n"
        fresh=done(launch("disk"))
        assert "external" in fresh["steps"][1]["result"],fresh
        for task in (owner,later):
            try:
                api("browser",browser_chat=task["id"],action="open",url=site+"/"+task["id"])
            except HTTPError as error:
                raise AssertionError(error.read(240).decode(errors="replace").replace(token, "[redacted]")) from error
        def frame(task):
            return api("browser",browser_chat=task["id"],action="frame")
        left,right=frame(owner),frame(later)
        assert owner["id"] in str(left["tabs"]) and later["id"] not in str(left["tabs"])
        assert later["id"] in str(right["tabs"]) and owner["id"] not in str(right["tabs"])
        audit=launch("audit",id=owner["id"],browser=True,autonomous=True)
        wait(lambda:any(r["review"] for r in api("runs")))
        with urlopen(Request(base+"api/watch",data=json.dumps({"id":audit["id"],"turn_id":audit["turn_id"]}).encode(),
                 headers={"X-EARAI":token,"Content-Type":"application/json"}),timeout=8) as stream:
            step=next(e["step"] for line in stream if line.strip() and (e:=json.loads(line))["event"]=="review")
        api("review",id=step["id"],approve=True,run_chat=audit["id"],run_turn=audit["turn_id"])
        report=done(audit)["steps"][0]["audit"]
        assert [r["width"] for r in report]==[390,768,1440]
        assert "Horizontal overflow" in str(report[0]) and "overflow" not in str(report[2]),report
        assert frame(owner)["viewport"]==left["viewport"]
        (root/"calc.py").write_text("value=0\n")
        (root/"test_calc.py").write_text("import unittest, calc\nclass T(unittest.TestCase):\n def test_value(self):self.assertEqual(calc.value,1)\n")
        stale=done(launch("stale",autonomous=True))
        assert stale["outcome"]!="completed" and (root/"calc.py").read_text()=="value=0\n",stale
        observations=[s["suite_passed"] for s in stale["steps"] if "suite_passed" in s]
        assert observations[0] and not observations[-1],stale
        print("RUNTIME PASS: reattach, ownership, dependency, Stop, fresh reads, browser isolation, layout audit, stale test rejection")
    finally:
        for gate in gates.values():
            gate.set()
        for job in api("runs"):
            try:
                api("stop", run_chat=job["id"],run_turn=job["turn_id"])
            except HTTPError:
                pass
        wait(lambda: not api("runs"))
        assert command("--stop-service").returncode==0
        server.shutdown()
