"""Run after cargo build --release. Uses a disposable project and an in-process model stub."""
from editor_controls import chat_action, command
import http.server
import json
import os
import pathlib
import subprocess
import tempfile
import threading
import time
from playwright.sync_api import sync_playwright

class Model(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass
    def do_GET(self):
        responses={'/v1/models':{'data':[{'id':'qwen4-35b'}]},
                   '/props':{'default_generation_settings':{'n_ctx':16384}}}
        if self.path not in responses:
            self.send_error(404)
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(responses[self.path]).encode())
    def do_POST(self):
        assert self.path=='/v1/chat/completions'
        data=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        messages=data["messages"]
        prompt=messages[-1]["content"]
        calls.append(messages)
        if "Tool result (read)" in prompt:
            assert 'a = 1' in prompt
            reply='{"tool":"edit","path":"demo.py","old":"a = 1","new":"a = 2"}'
        elif 'Tool result (edit)' in prompt:
            reply='{"tool":"run","command":"cat demo.py"}'
        elif 'Tool result (run)' in prompt:
            if os.getenv('EARAI_EXPECT_NO_DOCKER'):
                assert 'Install Docker Desktop to use the lab' in prompt and 'a = 2' not in prompt, prompt
                reply='Среда недоступна.\n\n```text\nDocker unavailable\n```'
            else:
                assert 'a = 2' in prompt, prompt
                reply='Готово. Значение изменено.\n\n```python\na = 2\n```'
        elif 'Проверь' in prompt:
            reply='{"tool":"read","path":"demo.py"}'
        elif 'Команда' in prompt:
            reply='{"tool":"run","command":"touch denied"}'
        elif 'Долго' in prompt:
            time.sleep(5)
            reply='Не успел'
        elif 'План' in prompt and 'Tool result' not in prompt:
            reply='{"tool":"write","path":"denied","content":"no"}'
        else:
            reply='**Хорошо** <button data-do="terminal">Уловка</button>'
        self.send_response(200)
        self.send_header('Content-Type','text/event-stream')
        self.end_headers()
        try:
            for piece in [reply[:5],reply[5:]]:
                obj={'model':'local-test-35b','choices':[{'delta':{'content':piece}}]}
                self.wfile.write(('data: '+json.dumps(obj,ensure_ascii=False)+'\r\n\r\n').encode())
                self.wfile.flush()
                time.sleep(.05)
            self.wfile.write(b'data: {"choices":[],"usage":{"prompt_tokens":12100,"completion_tokens":80}}\n\n')
            self.wfile.write(b'data: [DONE]\n\n')
        except BrokenPipeError:
            pass

calls=[]
with tempfile.TemporaryDirectory() as temporary, http.server.ThreadingHTTPServer(('127.0.0.1',0),Model) as endpoint:
    threading.Thread(target=endpoint.serve_forever,daemon=True).start()
    project=pathlib.Path(temporary)/'sample'
    project.mkdir()
    path=project/'demo.py'
    path.write_text("a = 1\n")
    (project/'.env').write_text('PRIVATE=yes')
    server=subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',project],env={**os.environ,'EARAI_HOME':temporary+'/config'},stdout=subprocess.PIPE,text=True)
    url=server.stdout.readline().strip()
    errors=[]
    try:
        with sync_playwright() as pw:
            browser=(pw.firefox if os.getenv('FIREFOX') else pw.chromium if os.getenv('CHROMIUM') else pw.webkit).launch(headless=True)
            p=browser.new_page(viewport={'width':1220,'height':800})
            p.set_default_timeout(5000)
            p.on("pageerror",lambda e:errors.append(e.message))
            p.on("dialog",lambda d:d.dismiss())
            p.goto(url)
            def action(name):
                if name == 'new':
                    return chat_action(p, name, '#new')
                if name == 'changes':
                    return command(p, name, '#changeButton')
                if name == 'search':
                    return command(p, name, '#find')
                p.locator('[data-do="'+name+'"]:visible').first.click()
            def send(text):
                p.fill('#prompt',text)
                p.press('#prompt','Enter')
            def done():
                p.wait_for_selector('#send[title^="Отправить"]')
            try:
                p.wait_for_selector('#model span')
                assert '.env' not in p.inner_text('#tree')
                action('settings')
                p.fill('#address','http://127.0.0.1:%d/v1'%endpoint.server_port)
                action('test')
                p.get_by_text('Сервер подключён',exact=False).wait_for()
                p.click('#modal .solid')
                p.wait_for_selector('#status.online', state='attached')
                # Autosave: toggling a setting persists without the Done button.
                action('settings')
                p.click('[data-section="3"]')
                with p.expect_response("**/api/settings") as saved:
                    p.locator('.optionRow:has(#compactMode)').click()
                assert saved.value.ok
                p.wait_for_selector('#autosaveState[data-state="saved"]')
                p.keyboard.press('Escape')
                action('settings')
                assert not p.is_checked('#compactMode')
                p.keyboard.press('Escape')
                action('file')
                action('edit')
                previous_disk=path.read_text()
                p.fill('.editor','a = 1\n# updated\n')
                action('save')
                p.wait_for_selector('#drawer .cm-content[aria-readonly=true]')
                assert '# updated' in path.read_text()
                action('restoreFile')
                p.click('#modal .solid')
                p.wait_for_selector('[data-do=restoreFile]',state='hidden')
                assert path.read_text()==previous_disk
                action('closeTab')
                p.fill('#prompt','Проверь @demo')
                p.press('#prompt','Enter')
                p.wait_for_selector('#attachments button')
                p.press('#prompt','Enter')
                p.wait_for_selector('.review')
                p.screenshot(path='/tmp/earai-review.png')
                assert path.read_text().startswith('a = 1')
                assert '+a = 2' in p.inner_text('.review')
                action('approve')
                p.locator('.review').get_by_text('cat demo.py').wait_for()
                action('approve')
                p.wait_for_selector('.prose pre',timeout=30000)
                done()
                assert 'a = 2' in path.read_text()
                if os.getenv('EARAI_EXPECT_NO_DOCKER'):
                    assert 'Docker unavailable' in p.inner_text('.prose pre')
                    print('Docker absent, agent command failed closed')
                else:
                    assert 'a = 2' in p.inner_text('.prose pre')
                assert 'PRIVATE' not in str(calls)
                assert 'qwen4-35b' in calls[0][0]['content']
                p.click('.byline [data-do=responseInfo]')
                p.wait_for_selector('#popup .modelInfo:has-text("local-test-35b")')
                assert 'qwen4-35b' in p.inner_text('#popup')
                p.keyboard.press('Escape')
                assert '<file path=' in str(calls[0])
                p.screenshot(path='/tmp/earai-result.png')
                p.click('#context')
                p.wait_for_selector('#popup .measure.medium')
                assert 'Данные сервера' in p.inner_text('#popup')
                p.screenshot(path='/tmp/earai-context.png')
                p.keyboard.press('Escape')
                action('changes')
                p.click('#drawer summary')
                p.click('#drawer [data-do="undo"]')
                p.click('#modal .solid')
                p.wait_for_selector('#drawer .undone')
                assert path.read_text().startswith('a = 1')
                action('hideDrawer')
                action('new')
                p.fill('#prompt','Черновик без отправки')
                p.click('#chats [data-value]:has-text("Проверь")')
                p.wait_for_selector('.prose pre')
                assert not p.input_value('#prompt')
                action('new')
                p.wait_for_selector('#chats [data-value]:has-text("Проверь")')
                assert p.input_value('#prompt') == 'Черновик без отправки'
                p.fill('#prompt','')
                send('Команда')
                action('deny')
                p.get_by_text('Действие отклонено.',exact=False).wait_for()
                assert not (project/'denied').exists()
                action('new')
                action('mode')
                p.click('[data-value="plan"]')
                p.wait_for_selector('#mode:has-text("План")')
                send('План')
                p.wait_for_selector('.prose strong')
                done()
                assert not (project/'denied').exists()
                assert not p.locator('.prose button').count()
                action('new')
                action('mode')
                p.click('[data-value="chat"]')
                p.wait_for_selector('#mode:has-text("Чат")')
                send('Долго')
                p.wait_for_selector('.waiting')
                p.wait_for_timeout(200)
                p.keyboard.press('Escape')
                p.locator('.notice').get_by_text('Остановлено',exact=False).or_(p.locator('.notice')).first.wait_for()
                done()
                assert 'Project files' not in str(calls[-1])
                if p.locator('#editorCommands').is_visible():
                    command(p, 'terminal', '#termButton')
                else:
                    action('workspaceTools')
                    p.click('#termButton')
                p.fill('#command','printf hello')
                p.press('#command','Enter')
                p.wait_for_selector('#termLog:has-text("код 0")')
                p.locator('#terminal [data-do=terminal]').click()
                action('search')
                p.fill('#query','Проверь')
                p.press('#query','Enter')
                p.wait_for_selector('.prose pre')
                p.reload()
                p.wait_for_selector('#showThread:visible')
                p.click('#panelButton')
                p.wait_for_selector('#chats [data-value]:has-text("Проверь")')
                assert not errors,errors
                print('UI PASS: settings, project, editor, file mention, approval, command, undo, decline, plan, chat, stop, terminal, persistence.')
            except Exception:
                print(p.inner_text('body')[-1200:],errors)
                p.screenshot(path='/tmp/earai-failure.png')
                raise
            finally:
                browser.close()
    finally:
        server.terminate()
        server.wait()
        endpoint.shutdown()
