"""Agent lifecycle in the real app: queue, lost view, same-turn watch, decision and completion."""
from editor_controls import chat_action
from collections import Counter
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
from queue import Queue
import subprocess
import tempfile
import threading
from urllib.request import Request, urlopen

from playwright.sync_api import expect, sync_playwright


primary = "Review the invoice parser"
queued = "Check the readme after the parser"
crash_case = "Inspect the files before the restart"
first_gate = Queue()
last_gate = Queue()
crash_gate = Queue()
calls = Counter()


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')

    def do_POST(self):
        assert self.path == '/v1/chat/completions'
        messages = json.loads(self.rfile.read(int(self.headers['Content-Length'])))['messages']
        turn = str(messages[1:])
        key = next(q for q in (primary, queued, crash_case) if q in turn)
        calls[key] += 1
        if key == primary and calls[key] == 1:
            first_gate.get(timeout=40)
            reply = json.dumps({'tool':'edit', 'path':'parser.py', 'old':'return 1', 'new':'return 2'})
        elif key == primary:
            reply = 'Parser check complete.'
        elif key == queued:
            last_gate.get(timeout=40)
            reply = 'Readme check complete.'
        else:
            crash_gate.get(timeout=40)
            reply = 'This late reply must not be used.'
        data = {'choices': [{'delta': {'content': reply}, 'finish_reason': 'stop'}]}
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.end_headers()
            self.wfile.write(('data: ' + json.dumps(data) + '\n\ndata: [DONE]\n\n').encode())
        except (ConnectionResetError, BrokenPipeError):
            pass


def snapshot(page, name):
    if directory := os.environ.get('EARAI_SCREENSHOTS'):
        page.screenshot(path=Path(directory) / f'{name}.png', animations='disabled')


def use(browser, width, lang, sandbox, endpoint):
    global first_gate, last_gate, crash_gate
    calls.clear()
    first_gate, last_gate, crash_gate = Queue(), Queue(), Queue()
    root, home = sandbox / 'Invoice Parser', sandbox / 'profile'
    root.mkdir()
    home.mkdir()
    source = root / 'parser.py'
    source.write_text('def parse():\n    return 1\n')
    (root / 'README.md').write_text('# Fixture\n')
    (home / 'preferences.json').write_text(json.dumps({'settings': {
        'language': lang, 'theme': 'dark', 'mode': 'agent', 'model': 'fixture',
        'memory': False, 'auto_resume': False, 'background_work': False,
        'endpoint': f'http://127.0.0.1:{endpoint.server_port}/v1',
    }}))
    env = {**os.environ, 'EARAI_HOME': str(home), 'EARAI_DISABLE_UPDATE_CHECK': '1'}

    def start():
        proc = subprocess.Popen([os.environ.get('EARAI_EXE', 'target/release/earai'), '--web', str(root)],
                                env=env, stdout=subprocess.PIPE, text=True)
        url = proc.stdout.readline().strip()
        base, token = url.split('#')
        def api(op, **args):
            req = Request(base + 'api/' + op, data=json.dumps(args).encode(),
                          headers={'X-EARAI': token, 'Content-Type': 'application/json'})
            with urlopen(req, timeout=6) as response:
                return json.load(response)
        return proc, url, api

    proc, url, api = start()
    page = browser.new_page(viewport={'width':width, 'height':860})
    errors = []
    suffix = f'{browser.browser_type.name}-{lang}-{width}'
    page.on('pageerror', lambda e: errors.append(str(e)))
    page.set_default_timeout(10000)
    # Inject a transport fault in the viewer only. The live engine and model remain unchanged.
    page.add_init_script("""(() => {
      const fetch = window.fetch.bind(window);
      window.watches = [];
      window.sends = [];
      window.fetch = async (path, options) => {
        if (path === '/api/send') window.sends.push(JSON.parse(options.body));
        if (path !== '/api/watch') return fetch(path, options);
        window.watches.push(JSON.parse(options.body));
        if (window.watches.length === 2) await new Promise(r => window.releaseWatch = r);
        const response = await fetch(path, options);
        if (window.watches.length !== 1 || !response.ok) return response;
        const reader = response.body.getReader();
        return new Response(new ReadableStream({
          start(controller) {
            window.cutViewer = () => { controller.close(); reader.cancel(); };
          },
          async pull(controller) {
            const {value, done} = await reader.read();
            try {
              if (done) controller.close();
              else controller.enqueue(value);
            } catch {}
          }
        }));
      };
    })()""")
    l = page.locator
    prompt = l('#prompt')
    phase = l('#taskLifecycle')

    def expect_phase(name, visible=True):
        expect(phase).to_have_attribute('data-phase', name)
        if visible:
            expect(phase).to_be_visible()

    def submit(text):
        prompt.fill(text)
        prompt.press('Enter')

    try:
        page.goto(url)
        expect(l('#status')).to_have_class('online')
        submit(primary)
        expect_phase('running')
        expect(l('#taskLifecycleLabel')).to_have_text('Task running' if lang == 'en' else 'Задача выполняется')
        active, = api('runs')
        snapshot(page, f'running-{suffix}')
        # Queue the other chat through the actual composer while the primary provider is blocked.
        chat_action(page, 'new', '#new')
        l('#startAfter').select_option(active['turn_id'])
        submit(queued)
        expect_phase('queued')
        assert not calls[queued]
        snapshot(page, f'queued-{suffix}')
        l(f'#runTabs button[data-value="{active["id"]}"]').click()
        expect_phase('running')
        page.wait_for_function("() => Boolean(window.cutViewer)")
        page.evaluate('window.cutViewer()')
        expect_phase('disconnected')
        expect(l('[data-do=reconnectRun]')).to_be_visible()
        assert l('[data-do=resume]').count() == 0 and len(api('runs')) == 2
        snapshot(page, f'disconnected-{suffix}')
        l('[data-do=taskDetail]').press('Enter')
        expect(l('.taskNotice')).to_be_focused()
        prompt.fill('Keep this unsent draft.')
        expect(l('#send')).to_be_disabled()
        prompt.press('Enter')
        expect(l('#toast')).to_contain_text('Reconnect' if lang == 'en' else 'переподключитесь')
        assert len(page.evaluate('window.sends')) == 2
        l('[data-do=reconnectRun]').press('Enter')
        expect_phase('reconnecting')
        assert l('.progress').get_by_text('Sending request', exact=False).count() == 0
        snapshot(page, f'reconnecting-{suffix}')
        page.evaluate('window.releaseWatch()')
        expect_phase('running')
        watches = page.evaluate('window.watches')
        assert len(watches) == 2 and all(w['id'] == active['id'] and w['turn_id'] == active['turn_id'] for w in watches)
        assert len(page.evaluate('window.sends')) == 2
        assert prompt.input_value() == 'Keep this unsent draft.' and calls[primary] == 1 and calls[queued] == 0
        prompt.fill('')
        first_gate.put(True)
        expect(l('#reviewNotice')).not_to_have_attribute('hidden', '')
        expect_phase('review', visible=False)
        expect(phase).to_be_hidden()
        assert source.read_text().endswith('return 1\n')
        snapshot(page, f'decision-{suffix}')
        l('.review [data-do=approve]').press('Enter')
        expect_phase('completed')
        assert source.read_text().endswith('return 2\n') and calls[primary] == 2
        snapshot(page, f'completed-{suffix}')

        # The dependent request runs once after the explicit approval. Wait for that exact chat.
        next_run = next(r for r in api('runs') if r['id'] != active['id'])
        l(f'#runTabs button[data-value="{next_run["id"]}"]').click()
        expect_phase('running')
        last_gate.put(True)
        expect_phase('completed')
        assert calls[queued] == 1
        chat_action(page, 'new', '#new')
        submit(crash_case)
        expect_phase('running')
        interrupted = next(r['id'] for r in api('runs') if r['title'] == crash_case)
        proc.kill()
        proc.wait(timeout=5)
        crash_gate.put(True)
        proc, url, api = start()
        page.goto(url)
        expect(l('#status')).to_have_class('online')
        if width > 740:
            l('#panelButton').press('Enter')
        l(f'#chats [data-value="{interrupted}"]').first.click()
        expect_phase('interrupted')
        assert not api('runs')
        l('[data-do=resume]').press('Enter')
        assert page.input_value('#prompt').endswith(crash_case) and not api('runs')
        snapshot(page, f'interrupted-{suffix}')
        assert not errors, errors
        print(f'PASS {suffix}: queue, same-turn reconnect/no resubmit, review, completion and restart draft')
    finally:
        page.close()
        proc.terminate()
        proc.wait(timeout=10)
        for gate in (first_gate,last_gate,crash_gate):
            gate.put(True)


if __name__ == '__main__':
    with ThreadingHTTPServer(('127.0.0.1',0), Model) as llm, sync_playwright() as p:
        threading.Thread(target=llm.serve_forever, daemon=True).start()
        for engine, width, lang in [(p.webkit, 1100, 'ru'), (p.chromium, 390, 'en')]:
            with tempfile.TemporaryDirectory() as tmp:
                b = engine.launch(headless=True)
                try:
                    use(b, width, lang, Path(tmp).resolve(), llm)
                finally:
                    b.close()
