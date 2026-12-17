"""Local editor-first proof: fewer visible controls and same-file Lab evidence."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import os
import subprocess
import threading

from playwright.sync_api import expect, sync_playwright


ORIGINAL = '''"""Calculate the amount charged at checkout."""

from decimal import Decimal


def checkout(price: Decimal, discount: Decimal) -> Decimal:
    """Return the total after applying a valid discount."""
    if price < 0:
        raise ValueError("Price cannot be negative")
    if not 0 <= discount <= price:
        raise ValueError("Discount is outside the total")
    return price + discount
'''
TESTS = '''import unittest
from cart import checkout

class CartTest(unittest.TestCase):
    def test_discount(self):
        self.assertEqual(checkout(100, 20), 80)

    def test_without_discount(self):
        self.assertEqual(checkout(100, 0), 100)
'''


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass
    def do_GET(self):
        data = {'data': [{'id': 'Local fixture'}]} if self.path == '/v1/models' else {}
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        last = body['messages'][-1]['content']
        text = ('Discount fixed.' if 'Tool result (edit)' in last else
                json.dumps({'tool': 'edit', 'path': 'cart.py',
                            'old': 'price + discount', 'new': 'price - discount'}))
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        self.wfile.write(('data: '+json.dumps({'choices': [{'delta': {'content': text}}]})
                          +'\n\ndata: [DONE]\n').encode())


def counts(page):
    return page.evaluate('''() => {
      const count = s => [...document.querySelectorAll(s)].filter(e => e.getClientRects().length).length;
      return [count('#shell > header button'),count('#drawer .tabBar > button'),count('#room .chatHead > button')];
    }''')


def capture(page, name):
    if target := os.environ.get('EARAI_SCREENSHOTS'):
        path = Path(target)
        path.mkdir(parents=True, exist_ok=True)
        page.mouse.move(0, 0)
        page.evaluate('document.fonts.ready')
        expect(page.locator('#toast')).to_be_hidden()
        page.screenshot(path=path / f'{name}.png', animations='disabled')


def wait_for_resize(page, width, height):
    # Do not open the next menu while the previous resize event is still queued.
    page.evaluate('''() => {
        window.editorFocusResizeDone = false;
        window.addEventListener('resize', () => requestAnimationFrame(() => {
            window.editorFocusResizeDone = true;
        }), {once: true});
    }''')
    page.set_viewport_size({'width': width, 'height': height})
    page.wait_for_function('() => window.editorFocusResizeDone')


def overlay_layout_focus(page):
    loc = page.locator
    chat_menu, popup = loc('#editorChatMore'), loc('#popup')
    toggle = loc('#panelButton')
    cmds, query = loc('#editorCommands'), loc('#editorCommandQuery')
    code = loc('#sourceCode .cm-content')
    expect(chat_menu).to_be_visible()

    chat_menu.press('Enter')
    expect(popup.locator('[data-do=new]')).to_be_focused()
    page.keyboard.press('Control+i')
    expect(chat_menu).to_be_hidden()
    expect(popup).to_be_hidden()
    expect(chat_menu).to_have_attribute('aria-expanded', 'false')
    expect(toggle).to_be_focused()
    toggle.press('Enter')

    cmds.press('Enter')
    expect(query).to_be_focused()
    wait_for_resize(page, 1280, 830)
    expect(popup).to_be_hidden()
    expect(cmds).to_have_attribute('aria-expanded', 'false')
    expect(cmds).to_be_focused()

    cmds.press('Enter')
    expect(query).to_be_focused()
    wait_for_resize(page, 1090, 830)
    expect(cmds).to_be_hidden()
    expect(popup).to_be_hidden()
    expect(loc('#find')).to_be_focused()
    wait_for_resize(page, 1440, 900)

    # A resize or a chat toggle without a popup must not steal editor focus.
    code.focus()
    wait_for_resize(page, 1330, 860)
    expect(code).to_be_focused()
    page.keyboard.press('Control+i')
    expect(chat_menu).to_be_hidden()
    expect(code).to_be_focused()
    page.keyboard.press('Control+i')
    expect(chat_menu).to_be_visible()
    wait_for_resize(page, 1440, 900)


def check_composer_panel(page, black, lang):
    loc = page.locator
    panel = loc('#composer')
    expect(panel).to_have_css('background-color', 'rgb(43, 43, 43)' if black else 'rgb(240, 240, 243)')
    expect(panel).to_have_css('border-top-left-radius', '11px')
    for selector in ('#room .chatHead', '#messages', '#composeWrap', '#prompt', '#bar'):
        expect(loc(selector)).to_have_css('background-color', 'rgba(0, 0, 0, 0)')
    expect(loc('#steer .composeActionLabel')).to_have_css('display', 'none')
    loc('#prompt').focus()
    expect(loc('#prompt')).to_be_focused()
    expect(panel).to_have_css('outline-style', 'solid')
    expect(loc('#prompt')).to_have_css('outline-style', 'none')
    label = 'Отправить (Enter)' if lang == 'ru' else 'Send (Enter)'
    expect(loc('#send')).to_have_accessible_name(label)
    expect(loc('#send')).to_have_attribute('title', label)
    assert loc('#send svg path').count() > 0
    assert loc('#send').bounding_box()['width'] >= 36


def check_agent_identity(page, lang, decision):
    loc = page.locator
    is_ru = lang == 'ru'
    expect(loc('#crumb')).to_have_text('Ход работы' if is_ru else 'Activity')
    expect(loc('#crumb')).to_have_accessible_name(
        'Ход работы · Действия с чатом' if is_ru else 'Activity · Chat actions'
    )
    expect(loc('#room .chatHead > .mark')).to_be_hidden()
    turn = loc('.agentTurn').last
    expect(turn.locator('.user .turnAuthor')).to_have_text('Вы' if is_ru else 'You')
    expect(turn.locator('.byline .turnAuthor')).to_have_text('EarCode')
    expect(turn.locator('.byline .mark')).to_have_count(0)
    expect(turn.locator('.turnState')).to_have_attribute('role', 'status')
    expect(turn.locator('.turnState')).to_have_text(decision)
    transparent = 'rgba(0, 0, 0, 0)'
    user = turn.locator('.user')
    bubble = user.locator(':scope > .userBubble')
    expect(bubble).to_be_visible()
    expect(user).to_have_css('background-color', transparent)
    expect(bubble).not_to_have_css('background-color', transparent)
    expect(bubble).to_have_css('border-top-left-radius', '17px')
    expect(bubble.locator('.userPrompt')).to_have_css('font-size', '13px')
    expect(turn.locator('.byline')).to_have_css('background-color', transparent)
    user_left = [bubble.locator(selector).bounding_box()['x'] for selector in ('.turnAuthor', '.userPrompt')]
    assert abs(user_left[0] - user_left[1]) <= 1, user_left
    user_box, bubble_box = user.bounding_box(), bubble.bounding_box()
    assert bubble_box['width'] < user_box['width'], (user_box, bubble_box)
    user_right = user_box['x'] + user_box['width']
    bubble_right = bubble_box['x'] + bubble_box['width']
    assert abs(user_right - bubble_right) <= 1, (user_box, bubble_box)
    coords = [
        loc(selector).last.bounding_box()['x']
        for selector in ('#crumb', '.agentTurn > .byline', '.changeLedger')
    ]
    assert max(coords) - min(coords) <= 1, coords


def mobile_model_popup(page):
    loc = page.locator
    if not loc('#room .chatHead').is_visible():
        loc('#panelButton').press('Enter')
    expect(loc('#model')).to_be_visible()
    loc('#model').press('Enter')
    expect(loc('#modelSearch')).to_be_focused()
    width = page.viewport_size['width']
    wait_for_resize(page, width, 420)
    expect(loc('#modelSearch')).to_be_focused()
    page.evaluate('''() => {
        Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => 300 });
        visualViewport.dispatchEvent(new Event('resize'));
    }''')
    page.wait_for_function('document.querySelector("#popup").getBoundingClientRect().bottom <= 300')
    expect(loc('#modelSearch')).to_be_focused()
    page.keyboard.press('Escape')
    expect(loc('#model')).to_be_focused()
    page.evaluate('''() => {
        delete visualViewport.height;
        visualViewport.dispatchEvent(new Event('resize'));
    }''')
    wait_for_resize(page, width, 868)


def exercise(browser, model, lang):
    black = os.environ.get('EARAI_EDITOR_BLACK') == '1'
    with TemporaryDirectory() as temp:
        root, home = Path(temp).resolve() / 'Checkout', Path(temp).resolve() / 'profile'
        root.mkdir(); home.mkdir()
        original, tests = root / 'cart.py', root / 'test_cart.py'
        original.write_text(ORIGINAL)
        tests.write_text(TESTS)
        (home/'preferences.json').write_text(json.dumps({'settings': {
            'endpoint': f'http://127.0.0.1:{model.server_port}/v1', 'model': 'Local fixture',
            'language': lang, 'theme': 'dark' if black else 'light', 'background_work': False,
        }}))
        app = subprocess.Popen([os.environ.get('EARAI_EXE','target/release/earai'),'--web',root],
             env={**os.environ,'EARAI_HOME':str(home),'EARAI_DISABLE_UPDATE_CHECK':'1'},stdout=subprocess.PIPE,text=True)
        page = browser.new_page(viewport={'width': 1440, 'height': 900})
        page.set_default_timeout(13000)
        errors=[]
        page.on('pageerror', lambda e: errors.append(e.message))
        loc=page.locator
        try:
            url=app.stdout.readline().strip()
            assert url.startswith('http://127.0.0.1:')
            page.goto(url)
            expect(loc('#status')).to_have_class('online')
            loc('#tree .file[data-value="cart.py"]').press('Enter')
            expect(loc('#sourceCode .cm-content')).to_contain_text('price + discount')
            if not loc('#room .chatHead').is_visible():
                loc('#panelButton').press('Enter')
            old=counts(page)
            capture(page, f'normal-{lang}')
            base, token=url.split('#')
            if black:
                expect(loc('#shell > header')).to_have_css('background-color','rgb(21, 21, 21)')
            preview_query='?layout=editor-preview' + ('&tone=black' if black else '')
            page.goto(base+preview_query+'#'+token)
            expect(loc('#shell.editor-preview.code-only')).to_be_visible()
            if black:
                # Session history removes the token but must preserve the explicit opt-in.
                assert page.url.endswith(preview_query), page.url
                page.reload()
                expect(loc('#shell.editor-preview.code-only')).to_be_visible()
                for selector in ('#shell > header','#side','#shell > footer'):
                    expect(loc(selector)).to_have_css('background-color','rgb(0, 0, 0)')
                assert page.eval_on_selector('#workspace', 'e => getComputedStyle(e,"::before").backgroundColor')=='rgb(16, 16, 16)'
                assert json.loads((home/'preferences.json').read_text())['settings']['theme']=='dark'
            expect(loc('#room .chatHead')).to_be_hidden()
            expect(loc('#sourceCode .cm-content')).to_contain_text('price + discount')
            loc('#editorViewChoice').press('Enter')
            expect(loc('#popup [data-do=editorSurface][data-value=code]')).to_be_focused()
            page.keyboard.press('ArrowDown')
            page.keyboard.press('Enter')
            expect(loc('#shell')).to_have_attribute('data-surface','canvas')
            expect(loc('#launchUrl')).to_be_visible()
            expect(loc('#editorViewChoice')).to_be_focused()
            page.keyboard.press('Control+1')
            expect(loc('#shell')).to_have_attribute('data-surface','code')
            loc('#panelButton').press('Enter')
            current=counts(page)
            assert all(a > b for a,b in zip(old,current)), (old,current)
            print(f'{lang} visible controls global/editor/chat: {old} -> {current}',flush=True)
            loc('#editorChatMore').press('Enter')
            expect(loc('#popup [data-do=new]')).to_be_focused()
            page.keyboard.press('Escape')
            expect(loc('#editorChatMore')).to_be_focused()
            overlay_layout_focus(page)
            loc('#editorFileMore').press('Enter')
            expect(loc('#popup [data-do=findCode]')).to_be_focused()
            page.keyboard.press('Escape')
            expect(loc('#editorFileMore')).to_be_focused()
            loc('#editorFileMore').press('Enter')
            loc('#popup [data-do=map]').press('Enter')
            expect(loc('#popup')).to_be_hidden()
            expect(loc('#editorFileMore')).to_be_focused()
            expect(loc('#mini')).to_be_hidden()
            loc('#editorFileMore').press('Enter')
            loc('#popup [data-do=map]').click()
            expect(loc('#mini')).to_be_visible()
            loc('#editorViewChoice').click()
            expect(loc('#popup')).to_be_visible()
            loc('#editorViewChoice').click()
            expect(loc('#popup')).to_be_hidden()
            page.keyboard.press('Control+k')
            command = loc('#editorCommandQuery')
            expect(command).to_be_focused()
            command.fill('unmatched-editor-command')
            page.keyboard.press('Tab')
            expect(loc('#popup')).to_be_hidden()
            # WKWebView's native Tab order can skip buttons unless full keyboard access is enabled.
            assert page.evaluate('''() => {
                const active = document.activeElement;
                return active !== document.body && !active.closest('#popup') && active.getClientRects().length > 0;
            }''')
            page.keyboard.press('Control+k')
            page.keyboard.press('ArrowDown')
            expect(loc('#popup [data-do=search]')).to_be_focused()
            loc('#editorViewChoice').focus()
            expect(loc('#popup')).to_be_hidden()
            page.keyboard.press('Control+k')
            share = loc('#popup [data-do=linkTasks]')
            expect(share).to_be_enabled()
            expect(share).to_have_attribute('aria-pressed','false')
            share.press('Enter')
            expect(loc('#editorCommands')).to_be_focused()
            page.keyboard.press('Control+k')
            expect(share).to_have_attribute('aria-pressed','true')
            share.press('Enter')
            expect(loc('#linkTasks')).to_have_attribute('aria-pressed','false')
            page.keyboard.press('Control+k')
            expect(loc('#editorCommandQuery')).to_be_focused()
            if os.environ.get('EARAI_EDITOR_FOCUS_ONLY') == '1':
                page.keyboard.press('Escape')
                expect(loc('#editorCommands')).to_be_focused()
                wait_for_resize(page, 390, 868)
                expect(loc('#editorCommands')).to_be_hidden()
                if black:
                    expect(loc('#shell > header')).to_have_css('background-color','rgb(0, 0, 0)')
                page.keyboard.press('Control+k')
                expect(loc('#modal')).to_be_visible()
                page.keyboard.press('Escape')
                expect(loc('#modal')).to_be_hidden()
                mobile_model_popup(page)
                check_composer_panel(page, black, lang)
                assert not errors, errors
                print(f'PASS {lang} editor-first keyboard focus (including compact popup/viewport)')
                return
            loc('#editorCommandQuery').fill('лаборатория' if lang=='ru' else 'lab')
            expect(loc('#popup button:visible')).to_have_count(1)
            loc('#editorCommandQuery').press('Enter')
            expect(loc('#lab')).to_be_visible()
            with page.expect_response('**/api/lab_require') as change:
                loc('#labRequire').check()
            assert change.value.ok
            loc('#lab [data-do=close]').click()
            loc('#prompt').fill('Исправь расчёт скидки' if lang=='ru' else 'Fix the discount')
            loc('#prompt').press('Enter')
            expect(loc('.changeLedger')).to_be_visible()
            expect(loc('.turnState').last).to_have_attribute('data-phase','decision')
            expect(loc('.changeLedger [data-do=approve]')).to_be_disabled()
            check_agent_identity(page, lang, 'Правку нужно проверить' if lang=='ru' else 'Edit needs validation')
            expect(loc('#send')).to_have_attribute('aria-label','Остановить (Esc)' if lang=='ru' else 'Stop (Esc)')
            page.keyboard.press('Control+k')
            expect(loc('#linkTasks')).to_be_disabled()
            expect(share).to_be_disabled()
            expect(share).to_have_attribute('aria-pressed','false')
            page.keyboard.press('Escape')
            expect(loc('#editorCommands')).to_be_focused()
            loc('#panelButton').press('Enter')
            expect(loc('#room .chatHead')).to_be_hidden()
            expect(loc('#editorFileProof [data-do=editorLab]')).to_be_visible()
            evidence = loc('#editorFileProof .editorFileEvidence')
            expect(evidence).to_have_attribute('role','status')
            expect(evidence).to_be_empty()
            expect(loc('#editorFileProof')).to_contain_text('Правка не применена' if lang=='ru' else 'Change not applied')
            loc('#editorFileProof [data-do=editorLab]').press('Enter')
            expect(loc('#labRun')).to_be_enabled()
            loc('#labRun').press('Enter')
            page.wait_for_selector('.labSplit section:nth-child(2)',timeout=60000)
            assert loc('.labSplit .labError').count()==1
            assert loc('.labSplit .labOK').inner_text().endswith('2')
            assert original.read_text()==ORIGINAL
            loc('#lab [data-do=close]').click()
            expect(loc('#editorFileProof .editorFileEvidence')).to_contain_text('2')
            expect(loc('#editorFileProof .editorFileEvidence')).to_contain_text('1')
            expect(loc('#room .chatHead')).to_be_hidden()
            page.evaluate('''() => {
                window.proofRepeats = 0;
                const evidence = document.querySelector('.editorFileEvidence');
                window.proofObserver = new MutationObserver(rows => window.proofRepeats += rows.length);
                window.proofObserver.observe(evidence, {childList: true, characterData: true, subtree: true});
            }''')
            repeats = page.evaluate('''async () => {
                window.dispatchEvent(new Event('resize'));
                await Promise.resolve();
                window.proofObserver.disconnect();
                return window.proofRepeats;
            }''')
            assert repeats == 0
            expect(evidence).to_contain_text('2')
            loc('#sourceCode .cm-line').first.click()
            assert page.evaluate('''async () => {
                await document.fonts.ready;
                const title = document.querySelector('.projectName');
                const range = document.createRange();
                range.selectNodeContents(title);
                return title.clientWidth - range.getBoundingClientRect().width >= 1;
            }''')
            capture(page, f'editor-first-{lang}')
            loc('#tree .file[data-value="test_cart.py"]').press('Enter')
            expect(loc('#editorFileProof')).to_be_hidden()
            loc('#tree .file[data-value="cart.py"]').press('Enter')
            expect(loc('#editorFileProof .editorFileEvidence')).to_contain_text('2')
            expect(loc('#reviewNotice')).to_be_hidden()
            loc('#editorFileProof [data-do=reviewJump]').press('Enter')
            expect(loc('.changeLedger')).to_be_visible()
            expect(loc('.changeLedger [data-do=approve]')).to_be_enabled()
            loc('#panelButton').press('Enter')
            page.set_viewport_size({'width':390,'height':868})
            expect(loc('#editorCommands')).to_be_hidden()
            if black:
                expect(loc('#shell > header')).to_have_css('background-color','rgb(0, 0, 0)')
            expect(loc('#editorFileProof')).to_be_hidden()
            if not loc('.changeLedger').is_visible():
                loc('#panelButton').press('Enter')
            expect(loc('.changeLedger [data-do=approve]')).to_be_enabled()
            check_agent_identity(page, lang, 'Правка ждёт подтверждения' if lang=='ru' else 'Edit awaiting approval')
            expect(loc('#editorChatMore')).to_be_visible()
            loc('#editorChatMore').press('Enter')
            expect(loc('#popup [data-do=history]')).to_be_visible()
            page.keyboard.press('Escape')
            expect(loc('#editorChatMore')).to_be_focused()
            assert original.read_text()==ORIGINAL
            loc('.changeLedger [data-do=approve]').click()
            expect(loc('.prose')).to_contain_text('Discount fixed.')
            expect(loc('.turnState').last).to_have_attribute('data-phase','done')
            loc('#crumb').press('Enter')
            expect(loc('#popup [data-do=rename]')).to_be_visible()
            expect(loc('#popup [data-do=delete]')).to_be_visible()
            page.keyboard.press('Escape')
            expect(loc('#crumb')).to_be_focused()
            assert original.read_text()==ORIGINAL.replace('+','-')
            assert tests.read_text()==TESTS
            assert not errors, errors
            print(f'PASS {lang} editor-first: real evidence stays with the exact file; Apply remains in chat; compact layout unchanged.')
        except Exception:
            if not page.is_closed():
                capture(page, f'error-{lang}')
            raise
        finally:
            page.close()
            app.terminate()
            app.wait(timeout=10)


with ThreadingHTTPServer(('127.0.0.1',0),Model) as server, sync_playwright() as playwright:
    threading.Thread(target=server.serve_forever,daemon=True).start()
    for engine,lang in ((playwright.webkit,'ru'),(playwright.chromium,'en')):
        browser=engine.launch()
        try: exercise(browser,server,lang)
        finally: browser.close()
