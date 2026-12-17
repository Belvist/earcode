"""Real bundled UI in a headless browser. All network requests are intercepted.
No native process, desktop, account, real model, or system permission is used.
Run npm run build first; CHROMIUM=1 selects Chromium, otherwise WebKit."""
import os
from pathlib import Path
from urllib.parse import urlparse
from playwright.sync_api import expect, sync_playwright

ui = Path(__file__).resolve().parents[1] / "ui"
with sync_playwright() as pw:
    browser = (pw.chromium if os.environ.get("CHROMIUM") else pw.webkit).launch(executable_path=os.environ.get("EAR_TEST_BROWSER"))
    try:
        ctx = browser.new_context(viewport={"width": 1240, "height": 850}, service_workers="block")
        p = ctx.new_page()
        p.set_default_timeout(3500)
        seen, errors = [], []
        p.on("pageerror", lambda e: errors.append(str(e)))
        language = os.environ.get("EAR_TEST_LANG", "en")
        assert language in ("ru", "en")
        def respond(route):
            u = urlparse(route.request.url)
            if u.hostname != "127.0.0.1":
                raise AssertionError("Unexpected host: " + str(u.hostname))
            path = u.path
            if path.startswith("/api/"):
                op = path[5:]
                seen.append(op)
                outputs = {
                    "init": {"root":"/fixture", "settings":{"mode":"agent","endpoint":"http://127.0.0.1:8080/v1","model":"fixture","runtime":"python","theme":"dark","language":language}, "chats":[], "files":[], "recent":[], "desktop":True, "browser":False, "version":"fixture"},
                    "files": [], "runs": [], "status": {"online":True,"models":["fixture"]},
                    "devices":{}, "changes":[], "update_check":{}, "list":[],
                }
                return route.fulfill(json=outputs.get(op, {}))
            files = {"/": ("index.en.html" if language == "en" else "index.html", "text/html"),
                     "/app.en.js": ("bundle.en.js", "application/javascript"), "/app.js": ("bundle.js", "application/javascript")}
            if path == "/style.css":
                return route.fulfill(content_type="text/css",body=(ui/"style.css").read_text()+"\n"+(ui/"studio.css").read_text())
            if path in files:
                name, typ = files[path]
                return route.fulfill(content_type=typ, path=str(ui/name))
            return route.fulfill(status=404)
        ctx.route("**/*", respond)
        p.add_init_script("""(() => {
          const original = window.fetch.bind(window);
          window.accessLog = [];
          window.trust = false;
          window.fetch = async (path, opts) => {
            if (path !== '/api/desktop_access') return original(path, opts);
            window.accessLog.push(JSON.parse(opts.body));
            if (window.suspendAccess) await new Promise(resolve => {window.finishAccess = resolve});
            return new Response(JSON.stringify({trusted:window.trust,app_name:'EARAI.app'}));
          };
        })()""")
        p.goto("http://127.0.0.1:8721/?layout=editor-preview&tone=black#fixture")
        p.wait_for_selector("#status.online",state="attached")
        def open_chooser():
            # Trigger the normal application event handlers without a user window.
            p.locator("#mode").click()
            p.locator('#popup [data-do="desktop"]').click()
        prompt = p.locator("#prompt")
        # A synthetic file is attached through the actual file-tree action.
        p.evaluate("""() => { const button=document.createElement('button');button.dataset.do='add';
            button.dataset.value='fixture.py'; document.body.append(button); button.click(); button.remove() }""")
        expect(p.locator('#attachments')).to_contain_text('fixture.py')
        prompt.fill('My draft: проверь')
        for perm, closure in ((False, "Escape"), (True, "submit"), (True,"Escape")):
            p.evaluate("(allow) => { window.trust=allow }", perm)
            cut = len(seen)
            open_chooser()
            note = p.locator("#desktopUnavailable")
            expect(note).to_contain_text("конкретное окно" if language=="ru" else "specific window")
            expect(note).to_contain_text("не нужно" if language=="ru" else "do not need")
            expect(note.locator('button')).to_be_focused()
            p.evaluate("window.dispatchEvent(new Event('focus'))")
            assert not p.locator("#desktopChoice").count()
            assert not p.locator("#desktopGuide").count()
            if closure == "submit": note.locator('button').click()
            else: p.keyboard.press("Escape")
            expect(prompt).to_be_focused()
            expect(prompt).to_have_value("My draft: проверь")
            expect(p.locator("#attachments")).to_contain_text("fixture.py")
            assert not set(seen[cut:]).intersection(("send","stop","open","up","desktop_access","desktop_do","computer","browser")), seen[cut:]
        assert p.evaluate("window.accessLog.length") == 0
        assert not errors, errors
        print("PASS", browser.browser_type.name, language, "unavailable; no OS, provider or permission dispatch; Escape/Back restore draft, attachment and focus")
    finally:
        browser.close()
