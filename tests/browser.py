"""Real isolated Chromium driven by EARAI, with a loopback site and local model fixture."""
from editor_controls import select_surface
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import os, threading, subprocess, tempfile, json
from playwright.sync_api import sync_playwright, expect

site = '''<!doctype html><meta charset="utf-8"><title>Frame / 01</title>
<style>*{box-sizing:border-box}body{font:16px -apple-system,system-ui;margin:0;padding:24px;background:#eee;color:#111}
input,button{height:40px;background:none;border:1px solid #222;padding:0 12px;font:15px system-ui}input{width:155px}
button{background:#111;color:#eee}h1{font:700 12vw/.91 -apple-system,system-ui;letter-spacing:-.07em;margin:55px 0 25px}
header{display:flex;justify-content:space-between;border-bottom:1px solid #aaa;padding-bottom:12px;font:12px monospace}
article{margin:30px 0;height:340px;background:repeating-radial-gradient(ellipse at 81% 100%,#161616 0 8px,#eee 9px 10px)}
</style><header><b>STUDIO 01</b>LOCAL PREVIEW</header>
<h1>Form &amp;<br>Function.</h1><input placeholder="Project"><button onclick="document.title='Done';document.querySelector('h1').innerText=document.querySelector('input').value+' ✓';document.body.style.background='#bbb'">Apply</button>
<article></article><input id="secret" type=password value=TEST_PASSWORD></html>'''
calls=[]
class TestServer(SimpleHTTPRequestHandler):
    def log_message(self,*args):pass
    def do_GET(self):
        if self.path=='/v1/models':
            data=b'{"data":[{"id":"qwen4-35b"}]}'
        elif self.path=='/props':
            data=b'{}'
        else:
            data=site.encode()
        self.send_response(200)
        self.send_header('Content-Type','text/html; charset=utf-8' if data.startswith(b'<') else 'application/json')
        self.end_headers()
        self.wfile.write(data)
    def do_POST(self):
        messages=json.loads(self.rfile.read(int(self.headers['Content-Length'])))['messages']
        calls.append(messages)
        tool={'tool':'browser','action':'read'}
        count=sum(m['content'].startswith('Tool result (browser)') for m in messages)
        if count==1:tool.update(action='fill',id=1,text='EARAI')
        if count==2:tool.update(action='click',id=2)
        answer='Проверка завершена' if count>=3 else json.dumps(tool)
        if 'Вкладка изменилась' in messages[-1]['content']: answer='Действие отменено'
        self.send_response(200)
        self.send_header('Content-Type','text/event-stream')
        self.end_headers()
        self.wfile.write(('data: '+json.dumps({'choices':[{'delta':{'content':answer}}]})+'\n\ndata: [DONE]\n').encode())
with tempfile.TemporaryDirectory() as d,ThreadingHTTPServer(('127.0.0.1',0),TestServer) as http:
    threading.Thread(target=http.serve_forever,daemon=True).start()
    root=Path(d)/'studio'
    root.mkdir()
    (root/'src').mkdir()
    for name in ['main.rs','model.rs','workspace.rs','agent.rs','devices.rs','browser.rs']:
        (root/'src'/name).write_bytes(Path('src',name).read_bytes())
    target=f'http://127.0.0.1:{http.server_port}'
    app=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',root],env={**os.environ,'EARAI_HOME':d+'/profile'},stdout=subprocess.PIPE,text=True)
    url=app.stdout.readline().strip()
    try:
        with sync_playwright() as pw:
            browser=(pw.firefox if os.getenv('FIREFOX') else pw.chromium if os.environ.get('CHROMIUM') else pw.webkit).launch(headless=True)
            p=browser.new_page(viewport={'width':1360,'height':836})
            p.set_default_timeout(10000)
            errors=[]
            p.on('pageerror',lambda err:errors.append(err.message))
            def snap(name):
                p.wait_for_timeout(260)
                p.screenshot(path=f'/tmp/earai-{name}.png')
            def web(action):
                p.click('[data-web="'+action+'"]:visible')
            def wait_size(width):
                for _ in range(45):
                    value=p.locator('#livePage').evaluate('el=>el.naturalWidth')
                    if value==width or (width==0 and 0<value<800):return
                    p.wait_for_timeout(100)
                raise AssertionError((width,value))
            compare_button = p.locator('[data-web="compare"]')
            active_tab = p.locator('.webTab.showing [data-web="switch"]')

            def use_comparison_viewport():
                expect(p.locator('[data-web="size"]')).to_have_attribute('data-size', 'fit')
                web('size')
                wait_size(390)
                web('size')
                wait_size(1440)

            def image_pixels(selector, different_from=None):
                # Object URLs change on every frame. Compare decoded pixels instead.
                return p.wait_for_function("""([selector, previous]) => {
                    const image = document.querySelector(selector);
                    if (!image?.complete || image.naturalWidth !== 1440 || image.naturalHeight !== 900)
                        return false;
                    const canvas = document.createElement('canvas');
                    canvas.width = 64;
                    canvas.height = 48;
                    canvas.getContext('2d').drawImage(image, 0, 0, 64, 48);
                    const pixels = canvas.toDataURL();
                    return pixels !== previous && pixels;
                }""", arg=[selector, different_from]).json_value()

            def nav(value):
                p.fill('#launchUrl',value)
                p.press('#launchUrl','Enter')
                p.wait_for_selector('#screen img#livePage[src]')
                p.wait_for_timeout(800)
            # Direct controls must target the same chat as the browser pane.
            scope={}
            def observe_scope(req):
                if req.url.endswith("/api/browser") and req.method == "POST":
                    scope["browser_chat"]=req.post_data_json["browser_chat"]
            p.on("request", observe_scope)
            def owner(action):
                endpoint,token=url.split('#')
                return p.request.post(endpoint+'api/browser',headers={'X-EARAI':token},data={**scope, **action})
            try:
                p.goto(url)
                p.wait_for_selector('.cm-lineNumbers')
                expect(p.locator('#shell')).to_have_attribute('data-surface', 'code')
                expect(p.locator('#launchUrl')).to_be_hidden()
                select_surface(p, 'canvas')
                expect(p.locator('#launchUrl')).to_be_visible()
                assert p.is_visible('#codeDeck')
                # Opening chat narrows the Canvas without using the
                # window's mobile fallback. Test it at two desktop widths.
                for width in (1312, 1360):
                    p.set_viewport_size({'width':width,'height':836})
                    p.click('#panelButton')
                    expect(p.locator('#shell')).to_have_attribute('data-surface', 'code')
                    expect(p.locator('#launchUrl')).to_be_hidden()
                    p.click('#panelButton')
                    select_surface(p, 'canvas')
                    expect(p.locator('#launchUrl')).to_be_visible()
                p.click('#symbols .symbol:has-text("update")')
                snap('canvas')
                p.click('[data-do=settings]')
                p.fill('#address',target+'/v1')
                p.click('[data-do=test]')
                p.wait_for_selector('#testResult:has-text("Сервер подключён")')
                p.click('#modal .solid')
                p.wait_for_selector('#status.online', state='attached')
                for raw in ('file:///etc/hosts','javascript:void(0)','data:text/html,x',url.split('#')[0]):
                    assert owner({'action':'open','url':raw}).status==400
                nav(target)
                p.wait_for_selector('.webTab.showing:has-text("Frame")')
                snap('live')
                # Send real pointer and keyboard input through the streamed viewport.
                width=p.locator('#livePage').evaluate('el=>el.naturalWidth')
                y=152+round(width*.12*.91*2)
                assert owner({'action':'pick','x':52,'y':y}).json()['selection']['role']=='input'
                p.locator('#livePage').click(position={'x':52,'y':y})
                p.keyboard.insert_text('Привет')
                p.locator('#livePage').click(position={'x':200,'y':y})
                p.wait_for_selector('.webTab.showing:has-text("Done")')
                assert 'Привет' in owner({'action':'pick','x':52,'y':135}).json()['selection']['text']
                web('reload')
                p.wait_for_selector('.webTab.showing:has-text("Frame")')
                bounds=p.locator('#livePage').bounding_box()
                p.mouse.move(bounds['x']+24,bounds['y']+31)
                p.mouse.down()
                p.mouse.move(bounds['x']+108,bounds['y']+31,steps=6)
                p.mouse.up()
                web('quoteSelected')
                assert 'STUDIO' in p.input_value('#prompt')
                p.fill('#prompt','')
                web('find')
                p.fill('#webQuery','UNMATCHED_TEST')
                p.press('#webQuery','Enter')
                p.wait_for_selector('#webNote:has-text("нет такого текста")')
                p.fill('#webQuery','STUDIO')
                p.press('#webQuery','Enter')
                p.wait_for_selector('#webNote',state='hidden')
                p.press('#webQuery','Escape')
                assert not p.is_visible('#webFind')
                assert owner({'action':'pick','x':42,'y':36}).ok
                web('pick')
                p.locator('#livePage').click(position={'x':50,'y':36})
                p.wait_for_selector('#targetBox')
                snap('picker')
                web('attach')
                assert 'STUDIO' in p.input_value('#prompt')
                p.fill('#prompt','')
                # Fit follows the outer Canvas geometry. A saved comparison, unlike
                # our layout checks, requires an exact matching browser viewport.
                use_comparison_viewport()
                image_pixels('#livePage')
                saved_tab = active_tab.get_attribute('data-tab')
                saved_url = active_tab.get_attribute('title')
                assert saved_tab and saved_url
                web('capture')
                expect(compare_button).to_be_enabled()
                web('compare')
                p.wait_for_selector('#beforeAfter')
                saved_pixels = image_pixels('#comparison img')
                saved_src = p.locator('#comparison img').get_attribute('src')
                assert saved_src
                p.press('#beforeAfter','ArrowRight')
                assert p.input_value('#beforeAfter')=='51'
                web('compare')
                web('size')
                wait_size(0)
                web('new')
                nav(target+'/second')
                assert p.locator('.webTab').count()==2
                p.locator('.webTab.showing button[title="Закрыть вкладку"]').click()
                expect(p.locator('.webTab')).to_have_count(1)
                web('size')
                wait_size(390)
                expect(compare_button).to_be_disabled()
                snap('responsive')
                web('size')
                wait_size(1440)
                web('size')
                wait_size(0)
                web('permit')
                p.wait_for_selector('#webAccess')
                p.fill('#prompt','Проверь страницу')
                p.press('#prompt','Enter')
                for label in ['Прочитать страницу','Заполнить поле','Нажать']:
                    p.wait_for_selector('.review:has-text("'+label+'")')
                    assert p.is_visible('#livePage')
                    if label!='Прочитать страницу':
                        p.wait_for_selector('#agentTarget:has-text("'+label+'")')
                    if label=='Заполнить поле':snap('browser-agent')
                    p.click('.review [data-do=approve]')
                p.wait_for_selector('.prose:has-text("Проверка завершена")')
                p.wait_for_selector('.webTab.showing:has-text("Done")')
                assert 'EARAI ✓' in calls[-1][-1]['content']
                assert 'TEST_PASSWORD' not in str(calls)
                assert not p.is_visible('#webAccess')
                # Agent turns carry the shared browser driver: a later
                # request operates it without a fresh UI opt-in.
                p.fill('#prompt','Ещё раз')
                p.press('#prompt','Enter')
                for _ in range(3):
                    try:
                        p.wait_for_selector('.review [data-do=approve]', timeout=3000)
                    except Exception:
                        break
                    p.click('.review [data-do=approve]')
                p.wait_for_selector('.turn:nth-child(2) .prose:has-text("Проверка завершена")')
                p.wait_for_selector('#send[title^="Отправить"]')
                p.click('#panelButton')
                select_surface(p, 'canvas')
                expect(active_tab).to_have_attribute('data-tab', saved_tab)
                expect(active_tab).to_have_attribute('title', saved_url)
                use_comparison_viewport()
                image_pixels('#livePage', different_from=saved_pixels)
                expect(compare_button).to_be_enabled()
                web('compare')
                snap('compare')
                assert p.is_visible('#comparison')
                expect(p.locator('#comparison img')).to_have_attribute('src', saved_src)
                assert image_pixels('#comparison img') == saved_pixels
                web('compare')
                # Declining stops the loop, even when the model would otherwise continue.
                web('permit')
                p.fill('#prompt','Прочитай ещё раз')
                p.press('#prompt','Enter')
                p.wait_for_selector('.review:has-text("Прочитать страницу")')
                count=len(calls)
                p.click('.review [data-do=deny]')
                p.wait_for_selector('.step .declined')
                p.wait_for_selector('#send[title^="Отправить"]')
                assert len(calls)==count
                # A decision about one tab cannot be replayed on a different page.
                web('permit')
                p.fill('#prompt','Проверка смены вкладки')
                p.press('#prompt','Enter')
                p.wait_for_selector('.review:has-text("Прочитать страницу")')
                assert owner({'action':'new','url':target+'/other'}).ok
                p.click('.review [data-do=approve]')
                p.wait_for_selector('.prose:has-text("Действие отменено")')
                assert 'Вкладка изменилась' in calls[-1][-1]['content']
                assert 'STUDIO' not in calls[-1][-1]['content']
                web('reset')
                p.click('#modal .solid')
                p.wait_for_selector('#launchUrl')
                assert not owner({'action':'frame'}).json()['tabs']
                assert not errors,errors
                print('Browser PASS: Chrome, manual input, selection, tabs, viewport presets, snapshots, agent read/fill/click, target, denial, changed tab, reset')
            except Exception:
                snap('browser-failure')
                print(errors,p.inner_text('#webNote'),p.inner_text('body')[-450:],str([a[-1]['content'][:95] for a in calls])[:600])
                raise
            finally:browser.close()
    finally:
        app.terminate()
        app.wait()
        http.shutdown()
