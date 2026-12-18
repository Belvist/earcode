"""Exercise the editor, panes and small layouts with a disposable copy of source files."""
from editor_controls import chat_action, command, file_action, select_surface
from pathlib import Path
import os
import shutil
import subprocess
import tempfile

from playwright.sync_api import expect, sync_playwright

with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / 'interfais'
    project.mkdir()
    for folder, patterns in [('src', ['*.rs']), ('ui', ['*.js','*.css','*.html']),
                             ('native', ['*.m']), ('scripts', ['*.sh']), ('tests', ['*.py']),
                             ('.', ['Cargo.*','package*.json','*.rs','README.md','.gitignore','THIRD_PARTY.txt'])]:
        (project / folder).mkdir(exist_ok=True)
        for pattern in patterns:
            for path in Path(folder).glob(pattern):
                shutil.copy(path, project / path)
    server = subprocess.Popen([os.getenv('EARAI_EXE','target/release/earai'),'--web',project],
        env={**os.environ,'EARAI_HOME':tmp+'/profile'}, stdout=subprocess.PIPE,text=True)
    try:
        url = server.stdout.readline().strip()
        with sync_playwright() as pw:
            browser = (pw.firefox if os.getenv('FIREFOX') else pw.chromium if os.getenv('CHROMIUM') else pw.webkit).launch(headless=True)
            page = browser.new_page(viewport={'width':1220,'height':800})
            page.set_default_timeout(4500)
            errors = []
            page.on("pageerror",lambda e: errors.append(e.message))
            # File access may require a system prompt. The rest of the app must still work.
            page.route('**/api/files', lambda route: route.fulfill(
                status=400, json={'error':'Нет доступа к тестовой папке'}))
            page.goto(url)
            def snap(name):
                page.wait_for_timeout(180)
                page.screenshot(path='/tmp/earai-'+name+'.png')
            def action(name):
                if name in ('map', 'findCode', 'wrap', 'symbols'):
                    return file_action(page, name)
                if name == 'zoom':
                    return chat_action(page, 'zoom', '#zoom')
                if name == 'changes':
                    return command(page, 'changes', '#changeButton')
                page.locator('[data-do="'+name+'"]:visible').first.click()
            def expect_symbol(name):
                # The Editor layout shows the active outline entry and caret
                # coordinates, not the legacy breadcrumb. Verify the actual jump.
                active = page.locator('#symbols .symbol.current').filter(
                    has=page.get_by_text(name, exact=True))
                expect(active).to_be_visible(timeout=20000)
                number = int(active.get_attribute('data-value'))
                coords = page.locator('#coordinates')
                expect(coords).to_be_visible()
                expect(coords).to_have_text(f'Стр. {number}, столб. 1')
            def box(selector):
                return page.locator(selector).first.bounding_box()
            try:
                page.wait_for_selector('#tree:has-text("Нет доступа")')
                assert page.locator('#prompt').is_enabled()
                action('settings')
                page.wait_for_selector('#address')
                page.keyboard.press('Escape')
                page.unroute('**/api/files')
                action('refresh')
                page.wait_for_selector('.cm-lineNumbers')
                page.wait_for_selector('#toast',state='hidden')
                select_surface(page, 'code')
                page.mouse.move(0,0)
                page.locator('#tabs').get_by_text('main.rs').wait_for()
                assert page.locator('#showThread').is_visible()
                assert not page.locator('.chatHead').is_visible()
                assert box('#composer')['height'] < 50
                snap('workspace')
                initial = box('#side')['width']
                page.press('#resizeFiles', 'ArrowRight')
                assert box('#side')['width'] > initial
                page.press('#resizeFiles', 'ArrowLeft')
                action('outline')
                assert not page.locator('#symbols').is_visible()
                action('outline')
                page.locator('#symbols .symbol').get_by_text('impl Preferences', exact=True).wait_for()
                page.locator('#symbols .symbol').get_by_text('Preferences', exact=True).click()
                expect_symbol('Preferences')
                page.keyboard.press('Control+Shift+o')
                page.fill('#query','snapshot')
                page.press('#query','Enter')
                expect_symbol('snapshot')
                page.locator('#mini').click(position={'x':15,'y':380})
                page.wait_for_timeout(200)
                assert page.locator('.cm-scroller').evaluate('(el) => el.scrollTop') > 800
                action('map')
                assert not page.locator('#mini').is_visible()
                action('map')
                page.keyboard.press('Control+g')
                page.fill('#lineNo','1')
                page.press('#lineNo','Enter')
                page.wait_for_selector('#coordinates:has-text("Стр. 1,")')
                scroll = box('.cm-scroller')
                print('Editor, footer',scroll,box('.info'))
                assert scroll['y']+scroll['height'] <= box('.info')['y']+1
                page.mouse.move(scroll['x']+130,scroll['y']+170)
                page.mouse.wheel(0,880)
                page.wait_for_timeout(300)
                assert page.locator('.cm-scroller').evaluate('(el) => el.scrollTop') > 250
                page.click('#tree [data-value="src/agent.rs"]')
                page.wait_for_selector('#tabs .current:has-text("agent.rs")')
                assert page.locator('.fileTab').count()==2
                command(page, 'back', '#back')
                page.wait_for_selector('#tabs .current:has-text("main.rs")')
                command(page, 'forward', '#forward')
                page.wait_for_selector('#tabs .current:has-text("agent.rs")')
                page.locator('#tabs [data-value="src/main.rs"]').first.click()
                page.wait_for_timeout(300)
                assert page.locator('.cm-scroller').evaluate('(el) => el.scrollTop') > 250
                page.locator('#symbols .symbol').get_by_text('update', exact=True).click()
                expect_symbol('update')
                page.mouse.move(0,0)
                snap('focused')
                page.click('#panelButton')
                page.wait_for_selector('#shortcuts .row')
                page.wait_for_selector('.cm-lineWrapping')
                snap('actions')
                page.click('#shortcuts [data-value="0"]')
                assert 'Объясни' in page.input_value('#prompt')
                page.wait_for_selector('#attachments .tag:has-text("main.rs")')
                page.click('#panelButton')
                page.wait_for_selector('.cm-lineWrapping',state='hidden')
                assert 'Объясни' in page.input_value('#prompt')
                page.fill('#prompt','')
                page.click('#attachments .tag')
                page.click('#tabs [data-do=closeTab][data-value="src/agent.rs"]')
                assert page.locator('.fileTab').count()==1
                page.mouse.move(scroll['x']+96,scroll['y']+118)
                page.mouse.down()
                page.mouse.move(scroll['x']+180,scroll['y']+150,steps=10)
                page.mouse.up()
                action('quote')
                assert 'main.rs L' in page.input_value('#prompt')
                page.fill('#prompt','')
                action('findCode')
                page.fill('.cm-search input[name=search]','Preferences')
                page.press('.cm-search input[name=search]','Enter')
                page.wait_for_selector('.cm-searchMatch')
                page.press('.cm-search input[name=search]','Escape')
                page.wait_for_selector('.cm-lineWrapping')
                action('wrap')
                page.wait_for_selector('.cm-lineWrapping',state='hidden')
                action('wrap')
                page.wait_for_selector('.cm-lineWrapping')
                action('edit')
                page.locator('.editor').press('Control+Home')
                page.locator('.editor').press('Shift+ArrowRight')
                action('quote')
                assert 'main.rs L' in page.input_value('#prompt')
                page.fill('#prompt','')
                page.locator('.editor').press('End')
                page.keyboard.insert_text(' // edited')
                page.wait_for_selector('#tabs .current.modified')
                action('changes')
                page.wait_for_selector('#tabs .changesTab')
                assert page.locator('#tabs .modified').count() == 1
                page.click('#tabs .changesTab button:last-child')
                page.wait_for_selector('.editor:has-text("edited")')
                page.click('#tree [data-value="src/agent.rs"]')
                page.wait_for_selector('#tabs .current:has-text("agent.rs")')
                assert page.locator('#tabs .modified').count() == 1
                action('edit')
                page.locator('.editor').press('Control+Home')
                page.keyboard.insert_text('// another tab\n')
                assert page.locator('#tabs .modified').count()==2
                page.click('#tabs .current [data-do=closeTab]')
                page.click('#modal button[type=submit]')
                page.wait_for_selector('#tabs .current:has-text("main.rs")')
                assert (project/'src/agent.rs').read_text().startswith('// another tab')
                page.click('#tabs [data-do=tab][data-value="src/main.rs"]')
                page.wait_for_selector('.editor:has-text("edited")')
                page.locator('.editor').press('ControlOrMeta+z')
                page.wait_for_selector('#tabs .current:not(.modified)')
                page.locator('.editor').press('ControlOrMeta+Shift+z')
                page.wait_for_selector('#tabs .current.modified')
                page.click('#tabs .current [data-do=closeTab]')
                page.wait_for_selector('#discardTab')
                page.keyboard.press('Escape')
                page.wait_for_selector('.editor:has-text("edited")')
                action('cancelEdit')
                page.click('#modal .solid')
                page.wait_for_selector('.cm-content[aria-readonly=true]')
                assert (project/'src/main.rs').read_text()==Path('src/main.rs').read_text()
                page.wait_for_selector('#toast',state='hidden')
                page.click('#tabs .current [data-do=tab]')
                page.locator('#symbols .symbol').get_by_text('snapshot', exact=True).click()
                expect_symbol('snapshot')
                page.mouse.move(0,0)
                snap('dual')
                page.locator('#quickAttach .row').click()
                page.wait_for_selector('#attachments .tag')
                page.locator('#attachments .tag').click()
                w = box('#room')['width']
                page.press('#split','ArrowLeft')
                assert box('#room')['width']>w
                action('panel')
                assert not page.locator('.chatHead').is_visible()
                assert page.locator('#prompt').is_visible()
                action('panel')
                action('zoom')
                assert not page.locator('#bench').is_visible()
                action('zoom')
                assert page.locator('#sourceCode').is_visible()
                page.reload()
                page.wait_for_selector('.cm-content')
                page.click('#theme')
                page.mouse.move(0,0)
                page.wait_for_selector('html:not(.dark)')
                snap('paper')
                page.click('#theme')
                page.wait_for_selector('html.dark')
                page.mouse.move(0,0)
                for w,h in [(1024,740),(960,630),(790,530),(390,844),(320,568)]:
                    page.set_viewport_size({'width':w,'height':h})
                    page.wait_for_timeout(170)
                    assert page.locator('#send').is_visible()
                    assert box('#send')['x']+box('#send')['width']<=w
                    assert box('#context')['y']+box('#context')['height']<=h+1
                    assert box('#context')['x']+box('#context')['width']<=w+1
                    assert box('#prompt')['width']>140
                    if w==390:
                        snap('mobile')
                        action('panel')
                        page.wait_for_selector('.cm-content')
                        snap('mobile-code')
                        action('panel')
                        assert page.locator('#prompt').is_visible()
                    if w==320:
                        action('panel')
                        action('edit')
                        assert box('[data-do=cancelEdit]')['x']+box('[data-do=cancelEdit]')['width']<=w
                        action('cancelEdit')
                        action('panel')
                assert not errors,errors
                print('Layout PASS: tabs, scroll, find, wrap, selection, unsaved edits, attachments, split, themes, compact layout.')
            except Exception:
                print(errors)
                snap('layout-failure')
                raise
            finally:
                browser.close()
    finally:
        server.terminate()
        server.wait()

