"""Real EarCode UI with isolated profiles, a disposable project and a loopback model stub."""
import http.server
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
import threading

from playwright.sync_api import expect, sync_playwright


class Stub(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        body = {'/v1/models': {'data': [{'id': 'fixture'}]},
                '/props': {'default_generation_settings': {'n_ctx': 16384}}}.get(self.path)
        if body is None:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def do_POST(self):
        assert self.path == '/v1/chat/completions'
        data = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        last = data['messages'][-1]['content']
        if 'Tool result (edit)' in last:
            reply = 'Checked the requested edit.'
        elif 'Tool result (read)' in last:
            reply = json.dumps({'tool': 'edit', 'path': 'parser.py', 'old': 'return 1', 'new': 'return 2'})
        else:
            reply = json.dumps({'tool': 'read', 'path': 'parser.py'})
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        self.wfile.write((f"data: {json.dumps({'choices': [{'delta': {'content': reply}}]})}\n\ndata: [DONE]\n\n").encode())


def capture(page, name):
    if target := os.environ.get('EARAI_SCREENSHOTS'):
        page.screenshot(path=Path(target) / f'{name}.png', animations='disabled')


def resize_settled(page, viewport):
    # The app closes an open editor command menu on a resize. Do not start
    # another keyboard interaction before the viewport change has propagated.
    page.evaluate('''() => {
        window.workspaceViewportSettled = false;
        window.addEventListener('resize', () => requestAnimationFrame(() => {
            window.workspaceViewportSettled = true;
        }), {once: true});
    }''')
    page.set_viewport_size(viewport)
    page.wait_for_function('() => window.workspaceViewportSettled')


def exercise(browser, engine, lang, width, model, temp):
    profile = temp / 'profile'
    profile.mkdir()
    (profile / 'preferences.json').write_text(json.dumps({'settings': {
        'language': lang, 'theme': 'dark', 'endpoint': f'http://127.0.0.1:{model.server_port}/v1',
        'model': 'fixture', 'mode': 'agent', 'background_work': False, 'auto_resume': False,
    }}))
    project = temp / 'Invoice Parser'
    project.mkdir()
    dest = project / 'parser.py'
    dest.write_text('def read_invoice():\n    return 1\n')
    (project / 'README.md').write_text('# Invoice Parser\n\nRead invoices from a CSV file.\n')
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    server = subprocess.Popen([os.environ.get('EARAI_EXE','target/release/earai'), '--web', '--port', str(port)],
                              env={**os.environ, 'EARAI_HOME': str(profile), 'EARAI_DISABLE_UPDATE_CHECK':'1'},
                              stdout=subprocess.PIPE, text=True)
    page = browser.new_page(viewport={'width': width, 'height': 860})
    page.set_default_timeout(8000)
    errors = []
    requests = []
    page.on('pageerror', lambda error: errors.append(str(error)))
    page.on('request', lambda req: requests.append(req.url.split('/api/')[-1]) if '/api/' in req.url else None)
    loc = page.locator
    suffix = f'{engine}-{lang}-{width}'
    try:
        url = server.stdout.readline().strip()
        assert url.startswith(f'http://127.0.0.1:{port}/')
        page.goto(url)
        expect(loc('#welcome')).to_be_visible()
        expect(loc('#firstProject')).to_be_focused()
        assert loc('#firstProject').evaluate("(btn) => btn.nextElementSibling.id === 'firstModel'")
        capture(page, 'welcome-' + suffix)
        page.keyboard.press('Escape')
        loc('#project').focus()
        page.keyboard.press('Enter')
        expect(loc('#project')).to_have_attribute('aria-expanded', 'true')
        expect(loc('#popup [data-do=pick]')).to_be_focused()
        page.keyboard.press('Escape')
        expect(loc('#project')).to_be_focused()
        expect(loc('#project')).to_have_attribute('aria-expanded', 'false')
        loc('#project').press('Enter')
        page.keyboard.press('Enter')
        expect(loc('#path')).to_be_focused()
        loc('#path').fill(str(project))
        loc('#modal button[type=submit]').click()
        expect(loc('#project')).to_have_attribute('aria-label', ('Switch project' if lang == 'en' else 'Сменить проект') + ' · Invoice Parser')
        expect(loc('#status')).to_have_class('online')
        wide = width >= 1100
        if wide:
            loc('#editorCommands').press('Enter')
            expect(loc('#editorCommandQuery')).to_be_focused()
            loc('#popup [data-do=search]').press('Enter')
        else:
            expect(loc('#find svg')).to_be_visible()
            loc('#find').press('Enter')
        expect(loc('#query')).to_be_focused()
        page.keyboard.press('Escape')
        brand = loc('#shell > header .brandWord').bounding_box()
        project_box = loc('#project').bounding_box()
        assert brand is not None and project_box is not None
        assert brand['x'] + brand['width'] <= project_box['x'], (brand, project_box)
        toolbar = ('#project', '#editorViewChoice', '#editorCommands', '#panelButton') if wide else (
            '#project', '#find', '#status', '#workspaceTools', '#panelButton', '#changeButton',
            '#surfaceMode [data-surface=code]', '#surfaceMode [data-surface=web]')
        boxes = {}
        for selector in toolbar:
            box = loc(selector).bounding_box()
            assert box is not None and 0 <= box['x'] <= box['x'] + box['width'] <= width + 1, (selector, box)
            for name, prior in boxes.items():
                horizontal = min(box['x'] + box['width'], prior['x'] + prior['width']) - max(box['x'], prior['x'])
                vertical = min(box['y'] + box['height'], prior['y'] + prior['height']) - max(box['y'], prior['y'])
                assert min(horizontal, vertical) <= 1, (selector, name, box, prior)
            boxes[selector] = box
        if wide:
            loc('#editorCommands').press('Enter')
            expect(loc('#editorCommandQuery')).to_be_focused()
            expect(loc('#popup [data-do=lab]')).to_contain_text('Lab' if lang == 'en' else 'Лаборатория')
            capture(page, 'tools-' + suffix)
            page.keyboard.press('Escape')
            expect(loc('#editorCommands')).to_be_focused()
            expect(loc('#editorCommands')).to_have_attribute('aria-expanded', 'false')
            loc('#editorCommands').press('Enter')
            loc('#popup [data-do=lab]').press('Enter')
        else:
            loc('#workspaceTools').press('Enter')
            expect(loc('#labButton')).to_be_focused()
            expect(loc('#labButton span')).to_be_visible()
            expect(loc('#labButton')).to_contain_text('Lab' if lang == 'en' else 'Лаборатория')
            page.keyboard.press('ArrowDown')
            expect(loc('#termButton')).to_be_focused()
            capture(page, 'tools-' + suffix)
            page.keyboard.press('Escape')
            expect(loc('#workspaceTools')).to_be_focused()
            expect(loc('#workspaceTools')).to_have_attribute('aria-expanded', 'false')
            loc('#workspaceTools').press('Enter')
            page.keyboard.press('Enter')
        expect(loc('#lab')).to_be_visible()
        page.keyboard.press('Escape')
        expect(loc('#modal')).to_be_hidden()
        if wide:
            loc('#editorCommands').press('Enter')
            loc('#popup [data-do=terminal]').press('Enter')
        else:
            loc('#workspaceTools').press('Enter')
            page.keyboard.press('ArrowDown')
            page.keyboard.press('Enter')
        expect(loc('#command')).to_be_focused()
        expect(loc('#terminal')).to_be_visible()
        loc('#terminal [data-do=terminal]').press('Enter')
        expect(loc('#terminal')).to_be_hidden()
        if wide:
            loc('#editorViewChoice').press('Enter')
            loc('#popup [data-do=editorSurface][data-value=code]').press('Enter')
            expect(loc('#shell')).to_have_attribute('data-surface', 'code')
        else:
            loc('#surfaceMode [data-surface=code]').press('Enter')
            expect(loc('#surfaceMode [data-surface=code]')).to_have_attribute('aria-pressed', 'true')
        if width < 741:
            expect(loc('#room')).to_be_hidden()
            expect(loc('#panelButton')).to_have_attribute('aria-expanded', 'false')
            loc('#panelButton').press('Enter')
        if width > 740:
            expect(loc('#panelButton span')).to_have_text('Chat' if lang == 'en' else 'Чат')
            expect(loc('#changeButton span')).to_have_text('Changes' if lang == 'en' else 'Изменения')
            loc('#panelButton').press('Enter')
        expect(loc('#room')).to_be_visible()
        capture(page, 'workspace-' + suffix)
        loc('#prompt').fill('Change the return value in parser.py to 2')
        loc('#prompt').press('Enter')
        expect(loc('.review pre')).to_contain_text('+    return 2')
        assert dest.read_text().endswith('return 1\n')
        before = requests.count('review')
        expect(loc('#changeButton span')).to_have_text('Review' if lang == 'en' else 'Проверка')
        notice = loc('#reviewNotice')
        jump = notice.locator('button')
        # Make the jump available first. A visibility snapshot followed by press()
        # can target a link that disappears before it ever receives keyboard focus.
        viewport = page.viewport_size
        resize_settled(page, {'width': width, 'height': 420})
        loc('#messages').evaluate('el => el.scrollTop = 0')
        expect(jump).to_be_visible()
        jump.focus()
        expect(jump).to_be_focused()
        # Once the decision is in view, the observer must not hide the focused jump.
        loc('.review [data-do=approve]').evaluate('button => button.scrollIntoView({block: "center"})')
        expect(notice).to_have_class(re.compile(r'\breview-in-view\b'))
        expect(jump).to_be_focused()
        page.keyboard.press('Enter')
        expect(loc('.review')).to_be_focused()
        assert requests.count('review') == before
        resize_settled(page, viewport)
        def enter_changes():
            if wide:
                loc('#editorCommands').press('Enter')
                loc('#popup [data-do=changes]').press('Enter')
            else:
                loc('#changeButton').press('Enter')
        enter_changes()
        expect(loc('.review')).to_be_focused()
        assert requests.count('review') == before
        capture(page, 'review-' + suffix)
        if width < 740:
            loc('.review [data-do=deny]').press('Enter')
            expect(loc('#reviewNotice')).to_be_hidden()
            assert dest.read_text().endswith('return 1\n')
        else:
            loc('.review [data-do=approve]').press('Enter')
            expect(loc('.prose')).to_contain_text('Checked the requested edit.')
            expect(loc('#reviewNotice')).to_be_hidden()
            assert dest.read_text().endswith('return 2\n')
            enter_changes()
            expect(loc('.changesHeading h2')).to_have_text('Chat changes' if lang == 'en' else 'Изменения в чате')
            expect(loc('.changes .step summary')).to_contain_text('parser.py')
            capture(page, 'changes-' + suffix)
        assert requests.count('review') == before + 1
        assert not errors, errors
        print(f'PASS {suffix}: project keyboard navigation, actual agent review, no write before consent')
    finally:
        page.close()
        server.terminate()
        server.wait(timeout=10)


with http.server.ThreadingHTTPServer(('127.0.0.1', 0), Stub) as model, sync_playwright() as playwright:
    threading.Thread(target=model.serve_forever, daemon=True).start()
    for engine in (playwright.webkit, playwright.chromium):
        browser = engine.launch(headless=True)
        try:
            for language, width in (('en', 1440), ('ru', 1100), ('en', 390), ('ru', 320)):
                with tempfile.TemporaryDirectory() as tmp:
                    exercise(browser, engine.name, language, width, model, Path(tmp).resolve())
        finally:
            browser.close()
