"""Keyboard project/file navigation and draft controls in the real EarCode shell."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import os
import re
import subprocess
import threading

from playwright.sync_api import expect, sync_playwright


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        response = ({'data': [{'id': 'Local fixture'}]} if self.path == '/v1/models'
                    else {'default_generation_settings': {'n_ctx': 16384}})
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.end_headers()
        self.wfile.write(json.dumps(response).encode())

    def do_POST(self):
        assert self.path == '/v1/chat/completions'
        payload = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.server.calls.append(payload)
        self.server.running.set()
        self.server.release.wait(25)
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        try:
            self.wfile.write(b'data: {"choices":[{"delta":{"content":"Local fixture."}}]}\n\ndata: [DONE]\n')
        except (BrokenPipeError, ConnectionResetError):
            pass


def capture(page, name):
    if target := os.environ.get('EARAI_SCREENSHOTS'):
        path = Path(target)
        path.mkdir(parents=True, exist_ok=True)
        page.mouse.move(0, 0)
        page.screenshot(path=path / f'{name}.png', animations='disabled')


def exercise(browser, model, temp, lang, width):
    project = temp / 'Invoices'
    other = temp / 'Notes'
    profile = temp / 'profile'
    for folder in (project / 'src', project / 'examples', other, profile):
        folder.mkdir(parents=True)
    src = project / 'src' / 'invoice.py'
    contents = '''"""Read invoices from an exported CSV file."""

from csv import DictReader
from decimal import Decimal


def read_invoices(source):
    """Yield invoice IDs and totals in the order they were exported."""
    for row in DictReader(source):
        yield row["id"], Decimal(row["total"])


def total_invoices(invoices):
    return sum((amount for _, amount in invoices), Decimal("0"))
'''
    src.write_text(contents)
    attached = project / 'examples' / 'sample-invoices-december.csv'
    attached.write_text('id,total\nINV-031,10.00\nINV-032,4.25\n')
    (other / 'notes.txt').write_text('A second disposable project.\n')
    (project / 'README.md').write_text('# Invoices\n\nRead invoices from CSV exports.\n')
    (profile / 'preferences.json').write_text(json.dumps({
        'settings': {'language': lang, 'theme': 'light', 'mode': 'agent',
                     'endpoint': f'http://127.0.0.1:{model.server_port}/v1',
                     'model': 'Local fixture', 'background_work': False},
        'recent': [str(project), str(other)],
    }))
    proc = subprocess.Popen(
        [os.environ.get('EARAI_EXE', 'target/release/earai'), '--web', project],
        env={**os.environ, 'EARAI_HOME': str(profile), 'EARAI_DISABLE_UPDATE_CHECK': '1'},
        stdout=subprocess.PIPE, text=True,
    )
    model.release.clear()
    model.running.clear()
    model.calls.clear()
    page = browser.new_page(viewport={'width': width, 'height': 868 if width < 500 else 900})
    page.set_default_timeout(12000)
    errors, requests = [], []
    page.on('pageerror', lambda e: errors.append(e.message))
    page.on('request', lambda r: requests.append(r.url.split('/api/')[-1]) if '/api/' in r.url else None)
    loc = page.locator
    suffix = f'{lang}-{width}'
    try:
        url = proc.stdout.readline().strip()
        assert url.startswith('http://127.0.0.1:')
        page.goto(url)
        expect(loc('#status')).to_have_class('online')
        loc('#project').press('Enter')
        expect(loc('#popup [data-do=pick]')).to_be_focused()
        expect(loc('#popup [data-do=open][aria-current=true]')).to_contain_text('Invoices')
        assert loc('#popup').evaluate('el => getComputedStyle(el).borderTopWidth === "0px"')
        capture(page, f'project-{suffix}')
        page.keyboard.press('Escape')
        expect(loc('#project')).to_be_focused()
        loc('#project').press('Enter')
        loc('#popup [data-do=open]').filter(has_text='Notes').click()
        expect(loc('#project .projectName')).to_have_text('Notes')
        loc('#project').press('Enter')
        loc('#popup [data-do=open]').filter(has_text='Invoices').click()
        expect(loc('#project .projectName')).to_have_text('Invoices')
        if not loc('#tree').is_visible():
            loc('#expand').click()
        folder = loc('#tree [data-do=folder][data-value=src]')
        expect(folder).to_be_visible()
        if folder.get_attribute('aria-expanded') == 'true':
            folder.press('Enter')
        folder.press('Enter')
        expect(folder).to_have_attribute('aria-expanded', 'true')
        expect(folder).to_be_focused()
        file = loc('#tree .file[data-value="src/invoice.py"]')
        file.press('Enter')
        expect(loc('#sourceCode .cm-content')).to_contain_text('total_invoices')
        expect(file).to_have_attribute('aria-current', 'true')
        if not loc('#room .chatHead').is_visible():
            loc('#panelButton').press('Enter')
        expect(loc('#room .chatHead')).to_be_visible()

        loc('#mode').press('Enter')
        expect(loc('#popup [data-do=chooseMode]').first).to_be_focused()
        loc('#popup [data-do=chooseMode]').first.press('ArrowDown')
        expect(loc('#popup [data-do=chooseMode]').nth(1)).to_be_focused()
        page.keyboard.press('Escape')
        expect(loc('#mode')).to_be_focused()
        loc('#model').press('Enter')
        expect(loc('#modelSearch')).to_be_focused()
        page.keyboard.press('Escape')
        expect(loc('#model')).to_be_focused()

        loc('#plus').press('Enter')
        loc('#modal #query').fill(attached.name)
        loc('#modal #query').press('Enter')
        first_file = loc('#attachments [data-do=remove]')
        expect(first_file).to_contain_text(attached.name)
        expect(first_file).to_have_attribute('aria-label',
            ('Remove from prompt' if lang == 'en' else 'Убрать из запроса') + ' ' + attached.name)
        first_file.press('Enter')
        expect(first_file).to_have_count(0)
        expect(loc('#prompt')).to_be_focused()
        loc('#plus').press('Enter')
        loc('#modal #query').fill(attached.name)
        loc('#modal #query').press('Enter')
        expect(first_file).to_contain_text(attached.name)
        prompt = 'Проверь чтение CSV' if lang == 'ru' else 'Check the CSV reader'
        loc('#prompt').fill(prompt)
        expect(loc('#prompt')).to_be_focused()
        box = loc('#composerFiles').bounding_box()
        prompt_box = loc('#prompt').bounding_box()
        assert box['y'] + box['height'] <= prompt_box['y'] + 1, (box, prompt_box)
        if width >= 1000:
            expect(loc('#quickAttach button')).to_be_visible()
            # Attached file and optional quick attachment are siblings, not overlaid widgets.
            assert loc('#quickAttach').evaluate('e => e.parentElement.id === "composerFiles"')
        capture(page, f'attached-{suffix}')

        loc('#prompt').press('Enter')
        assert model.running.wait(10)
        for selector in ('#mode', '#model', '#plus', '#project'):
            expect(loc(selector)).to_be_disabled()
        expect(loc('#send')).to_have_attribute('aria-label',
            'Stop (Esc)' if lang == 'en' else 'Остановить (Esc)')
        draft = 'Не меняй файлы.' if lang == 'ru' else 'Keep the files unchanged.'
        loc('#prompt').fill(draft)
        expect(loc('#steer')).to_be_enabled()
        expect(loc('#prompt')).to_be_focused()
        expect(loc('#composer')).to_have_class(re.compile(r'\bis-running\b'))
        # Editor uses icon-only actions. Assert the visible buttons and their
        # accessible names, not optional captions inside those buttons.
        for selector, name in (
            ('#send', 'Stop (Esc)' if lang == 'en' else 'Остановить (Esc)'),
            ('#steer', 'Update task' if lang == 'en' else 'Уточнить задачу'),
        ):
            button = loc(selector).and_(page.get_by_role('button', name=name, exact=True))
            expect(button).to_be_visible()
        assert loc('#bar').evaluate('''bar => {
            const b = bar.getBoundingClientRect();
            const boxes = Array.from(bar.querySelectorAll('button:not([hidden])'))
              .filter(el => el.getClientRects().length)
              .map(el => el.getBoundingClientRect());
            return boxes.every((r,i) => r.left >= b.left && r.right <= b.right + 1
              && boxes.slice(i+1).every(s => Math.min(r.right,s.right) -
                Math.max(r.left,s.left) <= 1));
        }''')
        capture(page, f'running-{suffix}')
        loc('#prompt').press('Enter')
        expect(loc('#pendingInstruction')).to_be_visible()
        assert requests.count('send') == requests.count('steer') == 1, requests
        with page.expect_response('**/api/stop') as stopped:
            loc('#send').click()
        assert stopped.value.ok
        model.release.set()
        expect(loc('#project')).to_be_enabled(timeout=10000)
        assert src.read_text() == contents
        assert not errors, errors
        print(f'PASS {suffix}: project switch, keyboard file focus, attachment, follow-up and explicit stop')
    finally:
        model.release.set()
        page.close()
        proc.terminate()
        proc.wait(timeout=10)


with ThreadingHTTPServer(('127.0.0.1', 0), Model) as server, sync_playwright() as playwright:
    server.running, server.release, server.calls = threading.Event(), threading.Event(), []
    threading.Thread(target=server.serve_forever, daemon=True).start()
    for engine, lang, width in ((playwright.webkit, 'ru', 1360), (playwright.chromium, 'en', 390)):
        browser = engine.launch(headless=True)
        try:
            with TemporaryDirectory() as tmp:
                exercise(browser, server, Path(tmp).resolve(), lang, width)
        finally:
            browser.close()
