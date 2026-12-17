#!/usr/bin/env python3
"""Hosted-mac-only, exact ZIP updater test. No production profile, installer, or Dock changes.
Provide the published 0.3.3 ZIP + SHA256SUMS and the candidate ZIP + its independently
recorded build-job SHA256 (the inner ZIP digest, not the GitHub artifact wrapper digest).
"""
import argparse
import contextlib
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

OLD = "0.3.3"
NEW = "0.3.4"
TAG = "v" + NEW
ARCHIVE = "EARAI-macOS-arm64-local.zip"
OLD_ZIPS = {
    # Two verified packages built from public tag v0.3.3, both shipped.
    "91013638df7312d4c73280c2a3ab08caded1965382cf079da20ddb5cdd36dfda",
    "76c8e6f28c8af071aa3bad12fc8d18f298f8638853ae80896a9081078f6b2ed6",
}
BUNDLE_ID = "local.earflow.earai"
BIN = "Contents/MacOS/earai"
TEXT = 'price = 20\n'
SETTINGS = {"endpoint":"http://127.0.0.1:7/v1","model":"Upgrade fixture","theme":"dark",
            "language":"en","auto_resume":False,"background_work":False,"compact":True,
            "update_channel":"stable"}
SWIFT = '''import Foundation
import CoreGraphics
let p = Int(CommandLine.arguments[1])!
let items = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String:Any]] ?? []
print(items.filter {
    ($0[kCGWindowOwnerPID as String] as? Int) == p &&
    ($0[kCGWindowLayer as String] as? Int) == 0 &&
    (($0[kCGWindowBounds as String] as? [String:Double])?["Width"] ?? 0) > 200
}.count)
'''

def check(value, msg):
    if not value:
        raise RuntimeError(msg)

def run(args, **kw):
    return subprocess.run([str(a) for a in args], check=True, timeout=kw.pop("timeout",90), **kw)

def digest(p):
    d = hashlib.sha256()
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            d.update(chunk)
    return d.hexdigest()

def check_digests(args):
    entries = re.findall(r"^([a-fA-F0-9]{64}) [ *]" + re.escape(ARCHIVE) + r"\s*$",
                         args.baseline_sums.read_text(), re.MULTILINE)
    check(len(entries) == 1 and entries[0].lower() in OLD_ZIPS, "Published 0.3.3 SHA256SUMS mismatch/ambiguity")
    check(digest(args.baseline_zip) == entries[0].lower(), "Wrong 0.3.3 release ZIP")
    check(re.fullmatch("[a-f0-9]{64}", args.candidate_sha256) and
          digest(args.candidate_zip) == args.candidate_sha256, "Candidate ZIP differs from independent build-job hash")

def bundle(app, ver):
    check(not app.is_symlink() and app.is_dir(), "No genuine bundle at " + str(app))
    run(["/usr/bin/codesign", "--verify", "--deep", "--strict", app])
    props = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    for k,v in {"CFBundleName":"EarCode","CFBundleDisplayName":"EarCode",
                "CFBundlePackageType":"APPL","CFBundleIdentifier":BUNDLE_ID,
                "CFBundleExecutable":"earai","CFBundleShortVersionString":ver}.items():
        check(props.get(k) == v, f"{app.name}: {k} != {v}")
    return digest(app / BIN)

def participants(paths):
    # proc_pidpath identifies the executable, not a string somewhere in ps arguments.
    lib = ctypes.CDLL("/usr/lib/libproc.dylib")
    query = lib.proc_pidpath
    query.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    query.restype = ctypes.c_int
    table = run(["/bin/ps","-axo","pid=,command="], text=True, capture_output=True).stdout
    result = []
    for line in table.splitlines():
        fields = line.strip().split(None,1)
        if len(fields) != 2 or "Contents/MacOS/earai" not in fields[1]: continue
        pid, command = int(fields[0]), fields[1]
        buf = ctypes.create_string_buffer(4096)
        if query(pid,buf,len(buf)) <= 0: continue
        exe = Path(os.fsdecode(buf.value)).resolve()
        if exe in paths:
            result.append((pid,exe,"--worker" in command.split() or "--background" in command.split()))
    return result

def client(line, project):
    parts = urllib.parse.urlsplit(line.strip())
    check(parts.scheme == "http" and parts.hostname == "127.0.0.1" and parts.port and
          not parts.username and not parts.password and parts.path == "/" and
          re.fullmatch(r"[a-fA-F0-9-]{36}",parts.fragment), "Unexpected local rendezvous")
    base = f"http://127.0.0.1:{parts.port}"
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    def api(op, **values):
        r = urllib.request.Request(base+"/api/"+op,
             headers={"X-EARAI":parts.fragment,"Content-Type":"application/json"},
             data=json.dumps({"root":str(project),**values}).encode())
        with opener.open(r, timeout=90) as res:
            return json.load(res)
    return api

def api_state(api, version, project):
    data = api("init")
    check(data.get("version") == version, "Wrong version answered API after restart")
    check(Path(data.get("root","")).resolve() == project, "Wrong active project")
    check(all(data["settings"].get(k)==v for k,v in SETTINGS.items()), "Profile settings changed")
    check((project/"cart.py").read_text() == TEXT and api("read",path="cart.py").get("content") == TEXT,
          "Project bytes changed or the live worker cannot read the retained file")

def unique_snapshot(app, paths, proc, win, socket_path, project):
    deadline = time.monotonic()+55
    last = "Not launched"
    stable = 0
    previous = None
    while time.monotonic() < deadline:
        observed = participants(paths)
        windows = [(pid,exe) for pid,exe,worker in observed if not worker]
        workers = [(pid,exe) for pid,exe,worker in observed if worker]
        if (len(windows)==len(workers)==1 and windows[0][1] == workers[0][1] == (app/BIN) and
            proc.pid not in [p for p,_,_ in observed] and socket_path.exists()):
            p = windows[0][0]
            n = int(run([win,p], capture_output=True,text=True,timeout=6).stdout.strip())
            last = f"{len(windows)} foreground, {len(workers)} worker, {n} product windows"
            if n == 1:
                with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as sock:
                    sock.settimeout(4); sock.connect(str(socket_path)); sock.sendall(b"W")
                    with sock.makefile("rb") as f:
                        api = client(f.readline(255).decode(),project)
                    api_state(api,NEW,project)
                key=(p,workers[0][0]); stable = stable+1 if key==previous else 1; previous=key
                if stable >= 3: return
            else: stable = 0; previous=None
        else:
            stable=0; previous=None
            last=f"{len(windows)} foreground, {len(workers)} workers, running={[x[1].parents[2].name for x in observed]}"
        time.sleep(0.5)
    raise RuntimeError("Automatic relaunch/window/profile did not stabilize: "+last)

@contextlib.contextmanager
def serve(candidate, checksum):
    seen=[]
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_): pass
        def do_GET(self):
            path=urllib.parse.urlsplit(self.path).path
            seen.append(path)
            url = "http://127.0.0.1:"+str(self.server.server_port)
            if path in ("/releases", "/releases/latest"):
                release={"tag_name":TAG,"draft":False,"prerelease":False,
                    "assets":[{"name":n,"browser_download_url":url+"/"+n} for n in [ARCHIVE,"SHA256SUMS"]]}
                data=json.dumps([release] if path=="/releases" else release).encode()
            elif path=="/SHA256SUMS": data=(checksum+"  "+ARCHIVE+"\n").encode()
            elif path=="/"+ARCHIVE:
                self.send_response(200); self.send_header("Content-Length",str(candidate.stat().st_size)); self.end_headers()
                with candidate.open("rb") as f: shutil.copyfileobj(f,self.wfile,1<<20)
                return
            else: self.send_error(404); return
            self.send_response(200); self.send_header("Content-Length",str(len(data))); self.end_headers(); self.wfile.write(data)
    with ThreadingHTTPServer(("127.0.0.1",0),Handler) as server:
        thread=threading.Thread(target=server.serve_forever,daemon=True); thread.start()
        try: yield "http://127.0.0.1:"+str(server.server_port), seen
        finally: server.shutdown(); thread.join(timeout=5)

def scenario(root, old, old_hash, candidate_hash, candidate, checksum, win, occupied):
    root.mkdir()
    apps=root/"Applications"; home=root/"home"; profile=root/"profile"; project=root/"project"; tmp=root/"tmp"
    for d in (apps, home, profile, project,tmp): d.mkdir(mode=0o700)
    note=project/"cart.py"; note.write_text(TEXT)
    (profile/"preferences.json").write_text(json.dumps({"onboarded":True,"settings":SETTINGS,"recent":[str(project)]}))
    (profile/"keep.fixture").write_bytes(b"private-profile-sentinel")
    src=apps/"EARAI.app"; dst=apps/"EarCode.app"
    run(["/usr/bin/ditto",old,src])
    check(bundle(src,OLD)==old_hash,"Installed old binary differs")
    if occupied:
        dst.mkdir(); marker=dst/"not-earcode"; marker.write_bytes(os.urandom(64))
        original=(dst.stat().st_ino, marker.stat().st_ino, digest(marker))
    with serve(candidate,checksum) as (feed, seen):
        # Never launch the candidate manually. v0.3.3's own updater must cause both relaunches.
        env={"PATH":"/usr/bin:/bin:/usr/sbin:/sbin","HOME":str(home),"TMPDIR":str(tmp)+"/",
             "LANG":"en_US.UTF-8","NO_PROXY":"127.0.0.1,localhost","EARAI_HOME":str(profile),"EARAI_UPDATE_API":feed}
        proc=subprocess.Popen([str(src/BIN),"--web",str(project)], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,env=env)
        known={src/BIN,dst/BIN}
        try:
            check(select.select([proc.stdout],[],[],20)[0],"Old app did not start")
            api=client(proc.stdout.readline(255).decode(),project); api_state(api,OLD,project)
            c=api("update_check"); check(c.get("current")==OLD and c.get("latest")==TAG and c.get("installable"),"Old app failed to discover update")
            r=api("update_install",latest=TAG); check(r.get("installed") and r.get("latest")==TAG,"Old updater rejected candidate")
            check(proc.wait(timeout=20)==0,"Old process did not quit cleanly")
            check("/"+ARCHIVE in seen and "/SHA256SUMS" in seen,"Old client never fetched artifact and checksums")
            known.update(p/BIN for p in apps.glob("EARAI.app.old-*.app"))
            expected=src if occupied else dst
            unique_snapshot(expected,known,proc,win,profile/".engine.sock",project)
            check(bundle(expected,NEW)==candidate_hash,"Installed binary differs from original CI candidate ZIP")
            backs=list(apps.glob("EARAI.app.old-*.app"))
            check(len(backs)==1 and bundle(backs[0],OLD)==old_hash,"Original rollback bundle missing or altered")
            check((profile/"keep.fixture").read_bytes()==b"private-profile-sentinel","Profile replaced")
            if occupied:
                check(not dst.is_symlink() and (dst.stat().st_ino,marker.stat().st_ino,digest(marker))==original and
                      list(dst.iterdir())==[marker],"Occupied destination overwritten or modified")
            else:
                check(not os.path.lexists(src),"Stale original .app after rename")
            print(f"PASS {('occupied / no overwrite' if occupied else 'unoccupied / renamed')}: {OLD} -> {NEW}; {expected.name}; signed files, rollback, one GUI/window and worker, retained project/profile",flush=True)
        finally:
            if proc.poll() is None:
                proc.terminate(); proc.wait(timeout=10)
            for pid,_,_ in participants(known):
                with contextlib.suppress(ProcessLookupError): os.kill(pid,signal.SIGTERM)
            proc.stdout.close()

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for name in ("baseline-zip","baseline-sums","candidate-zip"):
        ap.add_argument("--"+name,required=True,type=Path)
    ap.add_argument("--candidate-sha256",required=True)
    args=ap.parse_args()
    check(sys.platform=="darwin" and platform.machine()=="arm64" and
          os.environ.get("GITHUB_ACTIONS")=="true" and os.environ.get("RUNNER_OS")=="macOS" and
          os.environ.get("RUNNER_ENVIRONMENT")=="github-hosted" and os.environ.get("GITHUB_REPOSITORY","").lower()=="belvist/earcode" and
          bool(os.environ.get("GITHUB_RUN_ID")), "Refusing: only a GitHub-hosted arm64 macOS runner for Belvist/earcode")
    check_digests(args)
    # Short private paths are essential (macOS UNIX-domain sockets allow 103 bytes).
    with tempfile.TemporaryDirectory(prefix="ec34.",dir="/tmp") as temp:
        root=Path(temp).resolve()
        for folder,archive in [("baseline",args.baseline_zip),("candidate",args.candidate_zip)]:
            dest=root/folder; dest.mkdir(); run(["/usr/bin/ditto","-x","-k",archive,dest])
        old=root/"baseline/EARAI.app"; new=root/"candidate/EARAI.app"
        old_hash=bundle(old,OLD)
        new_hash=bundle(new,NEW); check(new_hash!=old_hash,"Both executables identical")
        swift=root/"windows.swift"; swift.write_text(SWIFT); win=root/"count"
        run(["/usr/bin/xcrun","swiftc",swift,"-o",win],timeout=180)
        for occupied in (False,True):
            scenario(root/("collision" if occupied else "clear"),old,old_hash,new_hash,args.candidate_zip,
                     args.candidate_sha256,win,occupied)
    print("PASS candidate ZIP SHA256 "+args.candidate_sha256,flush=True)

if __name__=="__main__":
    main()
