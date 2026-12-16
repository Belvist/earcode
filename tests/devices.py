"""End-to-end pairing on loopback only. Never exposes the user's network or actual projects."""
import os
import pathlib
import subprocess
import tempfile
import json
import ssl
import hashlib
from playwright.sync_api import sync_playwright

with tempfile.TemporaryDirectory() as tmp:
    project=pathlib.Path(tmp)/'lake'
    project.mkdir()
    demo=project/'demo.py'
    demo.write_text('print(1)')
    if os.getenv("TEST_LANG")=="en":
        profile=pathlib.Path(tmp)/"data"
        profile.mkdir()
        (profile/"preferences.json").write_text(json.dumps({"settings":{"language":"en"},"recent":[]}))
    server=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',project],
        env={**os.environ,'EARAI_HOME':tmp+'/data','EARAI_PAIR_LOOPBACK':'1'},stdout=subprocess.PIPE,text=True)
    url=server.stdout.readline().strip()
    errors=[]
    try:
        with sync_playwright() as pw:
            browser=(pw.firefox if os.getenv('FIREFOX') else pw.webkit if os.getenv('WK') else pw.chromium).launch(headless=True)
            owner=browser.new_page(viewport={'width':1200,'height':810})
            owner.set_default_timeout(10500)
            owner.on("pageerror",lambda e:errors.append(e.message))
            owner.goto(url)
            owner.click('#devices')
            owner.click('[data-net=enable]')
            owner.wait_for_selector('.qr')
            target=owner.inner_text('.address')
            assert target=='https://127.0.0.1:8443'
            cert=ssl.get_server_certificate(('127.0.0.1',8443))
            digest=hashlib.sha256(ssl.PEM_cert_to_DER_cert(cert)).hexdigest()
            assert digest==owner.inner_text('.fingerprint').replace(' ','').lower()
            for write,web in [(False,False),(True,False),(True,True)]:
                phone=browser.new_page(viewport={'width':390,'height':844},is_mobile=not bool(os.getenv("FIREFOX")),has_touch=True,ignore_https_errors=True)
                phone.set_default_timeout(12500)
                phone.on("pageerror",lambda e:errors.append(e.message))
                def request(action,body=None):
                    return phone.request.post(target+'/api/'+action,data=body or {},headers={'Origin':target,'X-EARAI':'paired'})
                try:
                    if write:owner.click('[data-net=invite]')
                    pin=owner.inner_text('.pairCode .pin').replace(' ','')
                    phone.goto(target)
                    phone.wait_for_selector('#pin')
                    assert request('init').status==403
                    phone.fill('#pin',pin)
                    phone.click('#claim button')
                    phone.wait_for_selector('.pairbox .pin')
                    owner.wait_for_selector('.request .pin')
                    assert owner.inner_text('.request .pin')==phone.inner_text('.pairbox .pin')
                    assert request('init').status==403
                    assert request('pair',{'pin':pin}).status==400
                    if write:
                        owner.click('[data-net=browser]' if web else '[data-net=edit]')
                        owner.click('[data-net=browser]' if web else '[data-net=edit]')
                    else: owner.click('[data-net=approve]')
                    phone.wait_for_selector('#shell:visible')
                    phone.wait_for_timeout(450)
                    details=request("access")
                    assert details.ok and details.headers.get("cache-control")=="no-store"
                    assert request('read',{'path':'demo.py','session':'stale-view'}).status==403
                    for op in ('lab_run','lab_prepare','lab_pull','lab_stop','bridge','doctor','private','memory','up','down','lab_require','lab_info'):
                        assert request(op).status==403,op
                    assert not phone.locator('#autonomy').is_visible()
                    assert request('send',{'prompt':'refuse','mode':'agent','autonomous':True,'root':str(project.resolve())}).status in (400,403)
                    phone.screenshot(path='/tmp/earai-phone.png')
                    if not write:
                        for w,h in [(320,568),(360,800),(430,932),(768,1024),(1024,768),(844,390),(1366,768),(1920,1080)]:
                            phone.set_viewport_size({'width':w,'height':h})
                            phone.wait_for_timeout(250)
                            phone.screenshot(path='/tmp/earai-'+str(w)+'.png')
                            assert phone.locator('#send').is_visible()
                            assert phone.locator('body').evaluate('(el)=>el.scrollWidth<=window.innerWidth')
                        phone.set_viewport_size({'width':390,'height':844})
                    assert not phone.locator('#termButton').is_visible()
                    assert not phone.locator('#workspaceTools').is_visible()
                    assert phone.locator('#project').is_disabled()
                    assert phone.locator('#panelButton').is_visible()
                    assert request('terminal',{'command':'echo blocked'}).status==403
                    assert request('browser',{'action':'frame'}).status==(200 if web else 403)
                    assert phone.locator('#surfaceMode').is_visible()==web
                    if web:
                        phone.click('button[data-surface=web]')
                        phone.wait_for_selector('#launchUrl')
                        phone.screenshot(path='/tmp/earai-mobile-web.png')
                        assert request('browser',{'action':'open','url':'http://127.0.0.1:8080'}).status==400
                        phone.click('button[data-surface=code]')
                        phone.wait_for_selector('#codeDeck')
                        phone.click('button[data-surface=web]')
                        phone.click('#panelButton')
                        phone.wait_for_selector('#prompt')
                    assert request('devices').status==403
                    assert request('open',{'path':tmp}).status==403
                    assert request('settings').status==403
                    assert request('appearance', {'theme':'light'}).status==403
                    assert request('init').json()['recent']==[]
                    assert request('read',{'path':'demo.py'}).json()['content']==('print(2)' if web else 'print(1)')
                    if not write:
                        assert request('save',{'path':'demo.py','before':'print(1)','after':'print(2)'}).status==403
                    else:
                        phone.click('#expand')
                        phone.click('#tree .file')
                        phone.click('[data-do=edit]')
                        phone.fill('.editor','print(3)' if web else 'print(2)')
                        if not web:
                            phone.context.set_offline(True)
                            phone.wait_for_selector('#sessionShield[open]')
                            assert not phone.is_visible('#shell')
                            phone.screenshot(path='/tmp/earai-shield.png')
                            phone.context.set_offline(False)
                            phone.wait_for_selector('#shell:visible')
                            assert phone.inner_text('.editor')=='print(2)'
                        phone.click('[data-do=save]')
                        phone.wait_for_selector('#drawer .cm-content[aria-readonly=true]')
                        assert demo.read_text()==('print(3)' if web else 'print(2)')
                    owner.click('[data-net=revoke]')
                    owner.wait_for_selector('#devicePanel .paired',state='hidden')
                    assert request('init').status==403
                    assert request('browser',{'action':'frame'}).status==403
                    phone.wait_for_selector('#reconnect')
                    assert not phone.is_visible('#shell')
                    assert phone.locator('#tree').inner_text()=='' and phone.locator('#drawer').inner_text()==''
                    # Cross a full server maintenance interval before requesting another PIN.
                    if write and not web:
                        assert request('init').status==403
                        assert owner.is_visible('[data-net=invite]')
                    print('Paired OK, edit =',write)
                except Exception:
                    print(owner.inner_text('body')[-540:],phone.inner_text('body')[-620:],errors)
                    phone.screenshot(path='/tmp/earai-phone-fail.png')
                    raise
                finally:
                    phone.close()
            owner.click('[data-net=disable]')
            owner.wait_for_selector('[data-net=enable]')
            assert not errors,errors
            browser.close()
    finally:
        server.terminate()
        server.wait()
