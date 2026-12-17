"""Live theme/legacy-layout regression with local-only model and diagnostics fixtures."""
from pathlib import Path
from tempfile import TemporaryDirectory
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import re
import subprocess
import threading

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]
SCREEN = os.getenv("SCREENS")
BASE = os.getenv("BASELINE") == "1"
BROWSER = os.getenv("BROWSER", "chromium")
BINARY = Path(os.environ.get("EARAI_EXE", "target/debug/earai")).resolve()
CASE = ("classic", "editor", "black")


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[{"id":"fixture"}]}')


def inspect(page):
    return page.evaluate("""() => {
      const style = getComputedStyle(document.documentElement)
      const measure = (sel) => {
        const node = document.querySelector(sel), css = getComputedStyle(node)
        return [css.backgroundColor, css.color,css.borderRadius,css.fontSize,
          css.fontFamily,css.paddingInline,css.outlineStyle]
      }
      return {meta: document.querySelector('[name=theme-color]').content,
        tokens: Object.fromEntries(['bg','side','bar','panel','work-chrome',
          'work-pane','work-surface','work-active','faint'].map(key =>
          [key,style.getPropertyValue('--'+key).trim()])),
        body: measure('body'),side:measure('#side'),header:measure('#shell > header'),
        editor:measure('#workspace'),composer:measure('#composeWrap #composer')}
    }""")


def screen(page, name):
    if SCREEN:
        page.screenshot(path=Path(SCREEN) / f"{BROWSER}-{name}.png", animations="disabled")


def legacy_surfaces(page):
    locate = page.locator
    if locate("#editorViewChoice").is_visible():
        locate("#editorViewChoice").click()
        locate('#popup button[data-value="web"]').click()
    else:
        locate('#surfaceMode button[data-surface="web"]').click()
    expect(locate("#webDeck")).to_be_visible()
    addr = locate("#launchPage input")
    expect(addr).to_be_visible()
    addr.focus()
    field = locate("#launchPage .webField")
    assert field.evaluate("""el => {
      const s = getComputedStyle(el)
      return s.borderStyle === 'none' && parseFloat(s.borderRadius) >= 9 &&
        s.outlineStyle === 'solid' && s.outlineWidth === '2px'
    }""")
    screen(page, "browser-dark")
    if locate("#workspaceTools").is_visible():
        locate("#workspaceTools").click()
    else:
        locate("#editorCommands").click()
    locate('#popup [data-do="doctor"]').click()
    diag = locate("#diagnostics")
    expect(diag.locator(".diagRow")).to_have_count(4)
    assert diag.locator(".diagRow").first.evaluate("""el => {
      const s = getComputedStyle(el)
      return s.borderStyle === 'none' && parseFloat(s.borderRadius) >= 9 &&
        s.backgroundColor === 'rgb(27, 27, 27)' && s.fontFamily.includes('Onest')
    }""")
    diag.locator("#diagDownload").focus()
    page.keyboard.press("Tab")
    retry = diag.locator('button[data-do="doctor"]')
    expect(retry).to_be_focused()
    expect(retry).to_have_css("outline-style", "solid")
    screen(page, "diagnostics-dark")
    page.keyboard.press("Escape")
    expect(diag).to_be_hidden()


def case(browser, server, layout, settings_theme, widths):
    with TemporaryDirectory() as temp:
        tmp = Path(temp)
        project, home = tmp / "Project", tmp / "Profile"
        project.mkdir()
        home.mkdir()
        (project / "example.py").write_text("def total():\n    return 80\n")
        prefs = home / "preferences.json"
        prefs.write_text(json.dumps({"settings": {
            "endpoint":f"http://127.0.0.1:{server.server_port}/v1",
            "model":"fixture", "theme":settings_theme, "layout":layout, "language":"en",
            "mode":"agent", "background_work":False, "permit_commands":False,
            "memory":False}}))
        proc = subprocess.Popen([BINARY, "--web", "--port", "0", project], env={
            "HOME": str(home), "EARAI_HOME": str(home), "PATH": os.environ["PATH"],
            "LANG":"C.UTF-8", "EARAI_DISABLE_UPDATE_CHECK":"1", "NO_PROXY":"127.0.0.1,localhost",
        }, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        try:
            url=proc.stdout.readline().strip()
            assert url.startswith("http://127.0.0.1:")
            origin=url.split("#",1)[0]
            ctx = browser.new_context(viewport={"width":1440,"height":900},color_scheme="light")
            page = ctx.new_page()
            page.set_default_timeout(6500)
            errors=[]; external=[]
            page.on("pageerror", lambda err:errors.append(str(err)))
            def route(r):
                if r.request.url==origin+"api/doctor":
                    # Render actual Diagnostics UI, never launch a browser or Docker as a side effect.
                    r.fulfill(json={"version":"0.3.3","os":"Linux","arch":"x86_64","browser":{
                        "ok":False,"error":"Fixture: browser unavailable"},"lab":{"images":[
                        {"image":"Python","available":True},{"image":"Node","available":False,"reason":"Not installed"}]}})
                elif r.request.url.startswith(origin) or r.request.url.startswith("data:"):
                    r.continue_()
                else:
                    external.append(r.request.url.split("/")[2])
                    r.abort()
            page.route("**/*", route)
            page.goto(url)
            loc=page.locator
            loc("#tree .file[data-value='example.py']").wait_for(state="attached")
            page.evaluate("document.fonts.ready")
            if layout=="classic":
                expect(loc("#shell")).not_to_have_class(re.compile("editor-preview"))
            else:
                assert loc("#shell").evaluate("el=>el.classList.contains('editor-preview')")
            snapshots = {}
            if settings_theme == "system":
                expect(loc("html")).not_to_have_class(re.compile("\\bdark\\b"))
                snapshots["light"] = inspect(page)
                page.emulate_media(color_scheme="dark")
                expect(loc("html")).to_have_class(re.compile("\\bdark\\b"))
                snapshots["dark"] = inspect(page)
                if not BASE:
                    assert snapshots["dark"]["meta"]=="#000000"
                    assert snapshots["dark"]["body"][0]=="rgb(0, 0, 0)"
                    if layout=="editor":legacy_surfaces(page)
                page.emulate_media(color_scheme="light")
                expect(loc("html")).not_to_have_class(re.compile("\\bdark\\b"))
                assert inspect(page)["tokens"]==snapshots["light"]["tokens"]
            else:
                expect(loc("html")).to_have_class(re.compile("\\bdark\\b"))
                snapshots["dark"]=inspect(page)
            if not BASE:
                assert snapshots["dark"]["body"][0]=="rgb(0, 0, 0)"
                assert snapshots["dark"]["side"][0]=="rgb(0, 0, 0)"
                assert snapshots["dark"]["meta"]=="#000000"
                assert snapshots["dark"]["tokens"]["work-chrome"]=='#000'
                if settings_theme=="dark":
                    prompt=loc("#prompt")
                    if not prompt.is_visible():loc("#panelButton").click()
                    prompt.click()
                    prompt.press_sequentially("Quick note")
                    expect(prompt).to_have_value("Quick note")
                    prompt.fill("")
                    screen(page, layout+"-desktop")
                for w in widths:
                    page.set_viewport_size({"width":w, "height":850})
                    assert inspect(page)["body"][0]=="rgb(0, 0, 0)"
                    settings=loc('[data-do="settings"]:visible').first
                    settings.click()
                    loc("#prefTab1").click()
                    choice=loc("#layoutChoice")
                    expect(choice).to_have_value(layout)
                    assert choice.locator("option").all_text_contents()==["Classic","Editor"]
                    expect(loc("#themeChoice")).to_have_value(settings_theme)
                    assert loc("#preferences").evaluate("el=>el.scrollWidth <= el.clientWidth + 2")
                    if layout=="black":
                        # A normal save does not silently rewrite a legacy black layout.
                        size=loc("#fontSize")
                        size.select_option("14")
                        expect(loc("#autosaveState")).to_have_attribute("data-state","saved")
                        assert json.loads(prefs.read_text())["settings"]["layout"]=="black"
                    screen(page, "settings-"+layout+"-"+str(w))
                    page.keyboard.press("Escape")
            assert json.loads(prefs.read_text())["settings"]["theme"]==settings_theme
            assert not errors,errors
            assert not external,external
            ctx.close()
            return snapshots
        finally:
            proc.terminate()
            proc.wait(timeout=8)


def main():
    with ThreadingHTTPServer(("127.0.0.1",0),Provider) as provider, sync_playwright() as pw:
        threading.Thread(target=provider.serve_forever,daemon=True).start()
        browser_type=getattr(pw,BROWSER)
        launch_path=os.getenv("QA_BROWSER")
        browser=browser_type.launch(executable_path=launch_path,headless=True)
        records={}
        for layout in CASE:
            for theme in ("system","dark"):
                stamp=layout+"-"+theme
                records[stamp]=case(browser,provider,layout,theme, (1440,390) if theme=="dark" else ())
                print(f"{BROWSER} {stamp} OK", flush=True)
        if not BASE:
            dark=[row["dark"]["tokens"] for row in records.values()]
            assert all(palette==dark[0] for palette in dark),dark
        browser.close()
        if SCREEN:
            (Path(SCREEN)/f"{'baseline' if BASE else 'candidate'}-{BROWSER}.json").write_text(
                json.dumps(records, indent=2))
            if not BASE:
                baseline=json.loads((Path(SCREEN)/f"baseline-{BROWSER}.json").read_text())
                for name,row in records.items():
                    if "light" in row: assert row["light"]==baseline[name]["light"],(name,row["light"],baseline[name]["light"])


if __name__ == "__main__":
    main()
