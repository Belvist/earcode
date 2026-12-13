"""Opt-in network preparation. Executes only our own tests after the network is closed."""
import json,os,shutil,subprocess,tempfile,urllib.request,urllib.error
from pathlib import Path
from playwright.sync_api import sync_playwright

binary=os.environ.get("EARAI_EXE","target/release/earai")
with tempfile.TemporaryDirectory() as tmp:
    root=Path(tmp)/"workspace"
    root.mkdir()
    proc=subprocess.Popen([binary,"--web",root],env={**os.environ,"EARAI_HOME":tmp+"/profile"},stdout=subprocess.PIPE,text=True)
    try:
        base,token=proc.stdout.readline().strip().split('#')
        def api(op,**data):
            req=urllib.request.Request(base+'api/'+op,json.dumps(data).encode(),{'X-EARAI':token,'Content-Type':'application/json'})
            try:return json.load(urllib.request.urlopen(req,timeout=345))
            except urllib.error.HTTPError as e:
                raise RuntimeError(e.read().decode()[:870]) from e
        # Drive the normal first-run path, including a lockfile change after confirmation.
        req=root/'requirements.txt'
        req.write_text('idna==3.10\n# UI check\n')
        ticket=api('lab_info')["images"][0]["deps"]["ticket"]
        req.write_text('idna==3.10\n# revised UI check\n')
        try:
            api('lab_prepare',runtime='python',ticket=ticket)
            raise AssertionError('stale preparation was accepted')
        except RuntimeError as e:
            assert 'changed' in str(e), str(e)
        with sync_playwright() as pw:
            browser=pw.webkit.launch()
            page=browser.new_page(viewport={'width':1170,'height':779})
            page.goto(base+'#'+token)
            page.click('#versionLink')
            page.click('.labLinks [data-do=lab]')
            page.wait_for_selector('#labRun:enabled')
            page.fill('#labCommand',"""python3 -c 'import idna; print("verified",idna.__version__)'""")
            if page.locator('#depPanel button').count():
                page.click('#depPanel button')
                assert page.locator('#depPanel button').get_attribute('data-armed')=='1'
                with page.expect_response('**/api/lab_prepare',timeout=95000) as r:
                    page.click('#depPanel button')
                assert r.value.ok,r.value.text()[:300]
            page.wait_for_selector('#depPanel b')
            page.click('#labRun')
            page.wait_for_selector('.labSplit:has-text("verified 3.10")')
            browser.close()
            print("Manifest recheck and Lab UI PASS",flush=True)
        def prepare(key,command,expected):
            image=next(a for a in api("lab_info")["images"] if a["key"]==key)
            print("prepare",key,image["deps"],flush=True)
            if not image["deps"].get("ready"):
                assert api('lab_prepare',runtime=key,ticket=image["deps"]["ticket"])['ready']
            r=api("lab_run",runtime=key,command=command if key=="rust" else "test ! -e /sys/class/net/eth0 && "+command)
            print(key,r['after']['exit'],r['after']['evidence'],flush=True)
            if key=='rust':
                assert r['after']['evidence']['passed']>0,r['after']['output'][-650:]
            assert r["prepared"] and r["after"]["exit"]==0 and expected in r["after"]["output"]
        (root/'requirements.txt').write_text('idna==3.10\n')
        prepare("python","python3 -c 'import idna; print(idna.__version__)'","3.10")
        for f in ('package.json','package-lock.json','Cargo.toml','Cargo.lock','build.rs'):
            shutil.copy(f,root)
        prepare("node",'''node -p "require('playwright-core/package.json').version"''','1.66.0')
        for d in ("ui","src","native"):shutil.copytree(d,root/d)
        prepare("rust","cargo test --offline","0 failed")
        assert not (root/"node_modules").exists() and not (root/"target").exists()
        print("PREPARED PROJECT PASS",flush=True)
    finally:
        proc.terminate()
        proc.wait(timeout=5)
