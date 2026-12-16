"""Exercise the real settings modal and temporary local profile at wide/compact widths."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

from playwright.sync_api import sync_playwright


with tempfile.TemporaryDirectory() as tmp:
    root, home = Path(tmp).resolve() / "workspace", Path(tmp) / "profile"
    root.mkdir()
    home.mkdir()
    (root / "example.txt").write_text("fixture\n")
    (home / "preferences.json").write_text(json.dumps({"settings": {
        "language": "en", "theme": "dark", "model": "fixture",
        "endpoint": "http://127.0.0.1:8790/v1", "background_work": False,
    }}))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            for width, height in ((1280, 820), (390, 690)):
                page = browser.new_page(viewport={"width": width, "height": height})
                page.set_default_timeout(12000)
                errors = []
                page.on("pageerror", lambda error: errors.append(str(error)))
                page.add_init_script("""(() => {
                  const fetch = window.fetch.bind(window);
                  window.settingsWrites = [];
                  window.fetch = async (path, options) => {
                    if (path === '/api/status')
                      return new Response(JSON.stringify({online:true, models:['fixture']}));
                    const response = await fetch(path, options);
                    if (path === '/api/settings') {
                      window.settingsWrites.push(JSON.parse(options.body));
                      if (window.holdSettings) {
                        window.holdSettings = false;
                        await new Promise(resolve => { window.finishSettings = resolve; });
                        window.finishSettings = null;
                      }
                    }
                    return response;
                  };
                })()""")
                page.goto(url)
                page.wait_for_selector("#status.online")
                page.click('[data-do="settings"]:visible')
                page.wait_for_selector('#modal[open] [aria-selected="true"]')
                modal = page.locator("#modal")
                assert modal.get_attribute("aria-labelledby") == "settingsHeading"
                assert page.locator("#settingsDone").is_visible()
                assert page.locator("#autosaveState").inner_text() == "Settings saved"
                prefs = page.locator(".prefPages")
                assert prefs.evaluate("(el) => el.scrollWidth <= el.clientWidth + 1")
                for field in ("#address", ".prefControl", "#keyField"):
                    box = page.locator(field).bounding_box()
                    outer = modal.bounding_box()
                    assert outer["x"] <= box["x"] < box["x"] + box["width"] <= outer["x"] + outer["width"] + 1
                footer = page.locator(".prefFooter").bounding_box()
                assert footer["y"] + footer["height"] <= height
                assert page.locator('#preferences [role="tablist"]').get_attribute("aria-orientation") == (
                    "vertical" if width > 670 else "horizontal"
                )
                page.keyboard.press("ArrowDown" if width > 670 else "ArrowRight")
                page.wait_for_selector('#prefTab1[aria-selected="true"]')
                assert page.locator("#prefTab1").evaluate("(el) => el === document.activeElement")
                alternate = "light" if page.input_value("#themeChoice") == "dark" else "dark"
                page.select_option("#themeChoice", alternate)
                page.wait_for_selector('#autosaveState[data-state="saved"]')
                page.wait_for_function("""theme => document.documentElement.classList.contains('dark') === (theme === 'dark')""", arg=alternate)
                assert json.loads((home / "preferences.json").read_text())["settings"]["theme"] == alternate

                if width > 670:
                    # Hold a real language-save response while adding a newer key draft.
                    page.evaluate("window.holdSettings = true")
                    page.select_option("#language", "ru")
                    page.wait_for_function("() => Boolean(window.finishSettings)")
                    page.click("#prefTab0")
                    page.fill("#keyField", "fixture-session-value")
                    assert not page.locator("#rememberKey").is_checked()
                    page.evaluate("window.finishSettings()")
                    page.wait_for_function("() => !window.finishSettings")
                    assert page.locator("html").get_attribute("lang") == "en"
                    assert page.input_value("#keyField") == "fixture-session-value"
                    page.keyboard.press("Escape")
                    assert modal.is_visible() and page.locator('#autosaveState[data-state="error"]').is_visible()
                    assert not any("api_key" in row for row in page.evaluate("window.settingsWrites"))

                    # Keep it in the same provider/session and save explicitly.
                    page.click("#prefTab1")
                    page.select_option("#language", "en")
                    page.click("#settingsDone")
                    page.wait_for_selector("#modal", state="hidden")
                    writes = page.evaluate("window.settingsWrites")
                    saved = [row for row in writes if "api_key" in row]
                    assert len(saved) == 1 and saved[0]["remember_key"] is False
                    assert "fixture-session-value" not in (home / "preferences.json").read_text()
                    page.click('[data-do="settings"]:visible')
                    assert "quit the app" in page.locator("#keyState").inner_text()
                else:
                    page.keyboard.press("End")
                    page.wait_for_selector('#prefTab6[aria-selected="true"]')
                    assert page.locator("#settingsDone").is_visible()
                    page.keyboard.press("Escape")
                    page.wait_for_selector("#modal", state="hidden")
                    page.click('[data-do="settings"]:visible')
                    page.click("#prefTab1")
                    page.select_option("#language", "ru")
                    page.wait_for_selector('html[lang="ru"]')
                    page.click('[data-do="settings"]:visible')
                    assert page.locator("#settingsDone").inner_text() == "Готово"
                    assert page.locator("#autosaveState").inner_text() == "Настройки сохранены"
                    assert page.locator(".prefPages").evaluate("(el) => el.scrollWidth <= el.clientWidth + 1")
                assert not errors, errors
                page.close()
            browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
print("Settings responsive layout, autosave, and credential separation PASS")
