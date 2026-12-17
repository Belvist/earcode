from pathlib import Path
from subprocess import run, Popen, PIPE, DEVNULL
from tempfile import mkdtemp
from hashlib import sha256, file_digest
from threading import Thread
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, ProxyHandler, build_opener
from plistlib import loads
import json, os, select, shutil, socket, time, signal, re
base=Path(__file__).resolve().parent
case=Path(mkdtemp(prefix='ear-up.',dir='/tmp')).resolve()
for name in ['apps','profile','home','tmp','project']:
    (case/name).mkdir()
profile, project=case/'profile',case/'project'
note=project/'cart.py'; note.write_text('price = 20\n')
settings={'endpoint':'http://127.0.0.1:7/v1','model':'Upgrade fixture','theme':'dark','language':'en','auto_resume':False,'background_work':False,'compact':True,'update_channel':'stable'}
pref=profile/'preferences.json'
pref.write_text(json.dumps({'onboarded':True,'settings':settings,'recent':[str(project)]}))
app=case/'apps'/'EARAI.app'; binary='Contents/MacOS/earai'
old=base/'baseline/unpacked/EARAI.app'; new=base/'candidate/EARAI.app'
archive=base/'final-mac/EARAI-macOS-arm64-local.zip'
def h(p):
    with p.open('rb') as f: return file_digest(f,'sha256').hexdigest()
def codesign(p): run(['/usr/bin/codesign','--verify','--deep','--strict',str(p)],check=True)
codesign(old); codesign(new)
run(['/usr/bin/ditto',str(old),str(app)],check=True)
codesign(app)
assert h(app/binary)=='3cb9792ba96a098109a63725e9e0088186f35d058e2ba39aaca85ff332d91619'
assert h(new/binary)=='83ae1e80526f5266cdca8c8e3777f89b66703469f3a283f3c990925fc8e3c5d7'
exact = h(archive); seen=[]
assert exact == '91013638df7312d4c73280c2a3ab08caded1965382cf079da20ddb5cdd36dfda'
class Handler(BaseHTTPRequestHandler):
    def log_message(self,*x): pass
    def do_GET(self):
        seen.append(self.path.split('?')[0])
        baseurl=f'http://127.0.0.1:{self.server.server_port}'
        if self.path.startswith('/releases'):
            blob=json.dumps([{'tag_name':'v0.3.3','draft':False,'prerelease':False,'assets':[{'name':v,'browser_download_url':baseurl+'/'+v} for v in (archive.name,'SHA256SUMS')]}]).encode()
        elif self.path=='/SHA256SUMS': blob=(exact+'  '+archive.name+'\n').encode()
        elif self.path=='/'+archive.name:
            self.send_response(200); self.send_header('Content-Length',str(archive.stat().st_size)); self.end_headers()
            with archive.open('rb') as f: shutil.copyfileobj(f,self.wfile,1024*1024)
            return
        else: self.send_error(404); return
        self.send_response(200); self.send_header('Content-Length',str(len(blob))); self.end_headers(); self.wfile.write(blob)
browser_guard=['/usr/bin/sandbox-exec','-p','(version 1)(allow default)(deny process-exec (literal "/usr/bin/open"))']
def start(feed):
    # The fixture permits the real updater to exchange the bundles but blocks the
    # GUI relaunch child. We validate the updated executable independently.
    env={'PATH':'/usr/bin:/bin:/usr/sbin:/sbin','HOME':str(case/'home'),'TMPDIR':str(case/'tmp')+'/','LANG':'en_US.UTF-8','NO_PROXY':'127.0.0.1,localhost','EARAI_HOME':str(profile),'EARAI_UPDATE_API':f'http://127.0.0.1:{feed.server_port}'}
    return Popen([str(app/binary),'--web',str(project)],stdout=PIPE,stderr=DEVNULL,text=True,env=env)
def connect(proc):
    assert select.select([proc.stdout],[],[],12)[0], 'No local app startup'
    url,token=proc.stdout.readline().strip().split('/#')
    assert url.startswith('http://127.0.0.1:')
    def api(op,**kw):
        req=Request(url+'/api/'+op,headers={'X-EARAI':token,'Content-Type':'application/json'},data=json.dumps({'root':str(project),**kw}).encode())
        with build_opener(ProxyHandler({})).open(req,timeout=90) as f: return json.load(f)
    return api
def state(api,version):
    data=api('init')
    assert data['version']==version and Path(data['root']).resolve()==project
    assert all(data['settings'][k]==v for k,v in settings.items())
    assert note.read_text()=='price = 20\n'
with ThreadingHTTPServer(('127.0.0.1',0),Handler) as feed:
    Thread(target=feed.serve_forever,daemon=True).start()
    proc=start(feed)
    try:
        api=connect(proc); state(api,'0.3.2')
        u=api('update_check'); assert u['current']=='0.3.2' and u['latest']=='v0.3.3' and u['installable']
        r=api('update_install',latest='v0.3.3'); assert r['installed'] and r['latest']=='v0.3.3',r
        assert proc.wait(timeout=12)==0
        assert '/'+archive.name in seen and '/SHA256SUMS' in seen
        codesign(app)
        assert h(app/binary)==h(new/binary)
        assert loads((app/'Contents/Info.plist').read_bytes())['CFBundleShortVersionString']=='0.3.3'
        backups=list(app.parent.glob('EARAI.app.old-*.app'))
        assert len(backups)==1 and h(backups[0]/binary)==h(old/binary)
        # Only the updater's own native relaunch may create this process.
        def running():
            result=run(['/bin/ps','-axo','pid=,command='],check=True,capture_output=True,text=True).stdout
            aliases={str(app/binary),str(app/binary).removeprefix('/private')}
            return [int(line.strip().split(None,1)[0]) for line in result.splitlines()
                    if len(line.strip().split(None,1))==2 and line.strip().split(None,1)[1] in aliases]
        deadline=time.monotonic()+35
        while time.monotonic()<deadline:
            ps=running()
            if len(ps)==1 and (profile/'.engine.sock').exists(): break
            time.sleep(.25)
        else: raise AssertionError('The updater did not open the native app with the same profile')
        try:
            with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as sock:
                sock.settimeout(4); sock.connect(str(profile/'.engine.sock')); sock.sendall(b'W')
                url,token=sock.makefile('rb').readline(160).decode().strip().split('/#')
            assert url.startswith('http://127.0.0.1:')
            def native_api(op,**kw):
                request=Request(url+'/api/'+op,headers={'X-EARAI':token,'Content-Type':'application/json'},data=json.dumps({'root':str(project),**kw}).encode())
                with build_opener(ProxyHandler({})).open(request,timeout=12) as res: return json.load(res)
            state(native_api,'0.3.3')
            for _ in range(25):
                result=run([str(base/'count-window'),str(ps[0])],capture_output=True,check=True,text=True,timeout=3)
                if int(result.stdout.strip())==1: break
                time.sleep(.25)
            else: raise AssertionError('No single native EarCode window after automatic relaunch')
            print('PASS: exact public 0.3.2 installed final 0.3.3 and reopened one native window with the same profile and project.')
        finally:
            for pid in running(): os.kill(pid,signal.SIGTERM)
    finally:
        if proc.poll() is None: proc.terminate(); proc.wait(timeout=8)
