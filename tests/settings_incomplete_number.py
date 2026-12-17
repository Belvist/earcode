"""Settings must not save a temporarily empty numeric field as zero."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
from playwright.sync_api import sync_playwright, expect


def check(browser, width, language):
    with tempfile.TemporaryDirectory() as temp:
        root, home = Path(temp) / 'cart', Path(temp) / 'profile'
        root.mkdir(); home.mkdir()
        prefs = home / 'preferences.json'
        prefs.write_text(json.dumps({'settings': {
            'language': language, 'endpoint': 'http://127.0.0.1:1/v1',
            'model': 'fixture', 'temperature': 0.65, 'background_work': False,
        }}))
        proc = subprocess.Popen([os.environ['EARAI_EXE'], '--web', str(root)],
            env={**os.environ, 'EARAI_HOME': str(home), 'EARAI_DISABLE_UPDATE_CHECK': '1'},
            stdout=subprocess.PIPE, text=True)
        page = browser.new_page(viewport={'width':width, 'height':820})
        try:
            url = proc.stdout.readline().strip()
            assert url.startswith('http://127.0.0.1:')
            if bundle_root := os.getenv('EARAI_UI_OVERLAY'):
                bundle = 'bundle.en.js' if language == 'en' else 'bundle.js'
                page.route('**/app*.js', lambda route: route.fulfill(
                    path=str(Path(bundle_root) / bundle), content_type='text/javascript'))
            writes = []
            page.on('request', lambda request: writes.append(request.post_data_json)
                    if request.url.endswith('/api/settings') and request.method == 'POST' else None)
            page.goto(url)
            page.locator('[data-do="settings"]:visible').first.click()
            page.locator('#prefTab2').click()
            temp_field = page.locator('#temp')
            expect(temp_field).to_have_value('0.65')
            temp_field.fill('')
            assert not temp_field.evaluate('el => el.validity.valid')
            # Resolve the actual autosave outcome, not a fixed debounce sleep.
            page.wait_for_function("""() => ['error','saved'].includes(
                document.querySelector('#autosaveState').dataset.state)""",timeout=5000)
            state=page.locator('#autosaveState').get_attribute('data-state')
            value=json.loads(prefs.read_text())['settings']['temperature']
            assert (state, value, len(writes)) == ('error', 0.65, 0), (state, value, len(writes))
            expect(temp_field).to_be_focused()
            assert temp_field.evaluate('el => el.labels[0].textContent.trim()') in page.locator('#autosaveState').inner_text()
            # Moving to another tab while a draft violates a numeric constraint
            # must not redirect focus, write a partial profile, or discard it.
            temp_field.fill('2.25')
            page.locator('#prefTab1').click()
            expect(page.locator('#autosaveState')).to_have_attribute('data-state', 'error')
            expect(page.locator('#prefTab1')).to_be_focused()
            assert not writes and json.loads(prefs.read_text())['settings']['temperature'] == 0.65
            page.locator('#prefTab2').click()
            temp_field.fill('0')
            expect(page.locator('#autosaveState')).to_have_attribute('data-state', 'saved')
            assert len(writes) == 1
            assert json.loads(prefs.read_text())['settings']['temperature'] == 0
            page.locator('#settingsDone').click()
            expect(page.locator('#modal')).to_be_hidden()
            print(f'PASS {width}px {language}: empty never saved; explicit zero persisted once')
        finally:
            page.close(); proc.terminate(); proc.wait(timeout=6)


with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.environ.get('QA_CHROMIUM') or None)
    try:
        for w, lang in ((1440, 'en'), (390, 'ru')): check(browser, w, lang)
    finally: browser.close()
