"""Consent cannot migrate to a different visible page, and is sent only once."""
from editor_controls import select_surface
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
        "language": "en", "model": "fixture", "endpoint": "http://127.0.0.1:13763/v1",
        "background_work": False,
    }}))
    proc = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", root],
                            env={**os.environ, "EARAI_HOME": str(home)}, stdout=subprocess.PIPE, text=True)
    try:
        url = proc.stdout.readline().strip()
        with sync_playwright() as pw:
            browser = (pw.chromium if os.getenv("CHROMIUM") else pw.webkit).launch()
            page = browser.new_page(viewport={"width": 1320, "height": 820})
            page.set_default_timeout(12000)
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.add_init_script("""(() => {
              const fetch = window.fetch.bind(window);
              const json = (data, init) => new Response(JSON.stringify(data), init);
              let current = null, documentId = null;
              window.holdNextReceipt = true;
              window.replaceDocument = () => { documentId += '-reloaded'; };
              window.sends = [];
              window.scopeRequests = [];
              window.fetch = async (path, options) => {
                if (path === '/api/status')
                  return json({online: true, models: ['fixture']});
                if (path === '/api/send') {
                  window.sends.push(JSON.parse(options.body));
                  return json({error:'Fixture only'}, {status:400});
                }
                if (path !== '/api/browser') return fetch(path, options);
                const args = JSON.parse(options.body);
                if (['new','open'].includes(args.action)) {
                  current = args.url;
                  documentId = 'opaque-doc-' + new URL(current).pathname;
                }
                if (args.action === 'task_scope') {
                  window.scopeRequests.push(args.document);
                  const scope = 'opaque-consent-' + documentId;
                  if (window.holdNextReceipt) {
                    window.holdNextReceipt = false;
                    return new Promise(resolve => {window.releaseReceipt = () => {
                      window.releaseReceipt = null;
                      resolve(json({scope}));
                    };});
                  }
                  return json({scope});
                }
                return json({tab: current ? 1 : null,
                  tabs: current ? [{id: 1, url: current, title: current.split('/').at(-1)}] : [],
                  document: documentId,
                  viewport:{width:960,height:720}});
              };
            })()""")
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            select_surface(page, 'canvas')
            page.fill("#launchUrl", "https://fixture.example/first")
            page.press("#launchUrl", "Enter")
            page.wait_for_selector('.webTab.showing:has-text("first")')
            page.click('[data-web="permit"]')
            page.wait_for_function("() => Boolean(window.releaseReceipt)")
            page.fill("#addressBar", "https://fixture.example/second")
            page.press("#addressBar", "Enter")
            page.wait_for_selector('.webTab.showing:has-text("second")')
            page.evaluate("""async () => {
              window.releaseReceipt();
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }""")
            permit = page.locator('[data-web="permit"]')
            assert permit.get_attribute("aria-pressed") == "false"
            assert permit.get_attribute("aria-busy") == "false"
            page.evaluate("window.holdNextReceipt = true")
            page.click('[data-web="permit"]')
            page.wait_for_function("() => Boolean(window.releaseReceipt)")
            page.evaluate("window.replaceDocument()")
            page.wait_for_selector('[data-web="permit"][aria-busy="false"]')
            page.evaluate("""async () => {
              window.releaseReceipt();
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }""")
            assert permit.get_attribute("aria-pressed") == "false"
            page.click('[data-web="permit"]')
            page.wait_for_selector('[data-web="permit"][aria-pressed="true"]')
            page.fill("#prompt", "Read this")
            page.press("#prompt", "Enter")
            page.wait_for_function("() => window.sends.length === 1")
            page.wait_for_selector('.turn .notice:has-text("Fixture only")')
            page.fill("#prompt", "Read again")
            page.press("#prompt", "Enter")
            page.wait_for_function("() => window.sends.length === 2")
            first, second = page.evaluate("window.sends")
            assert first["browser"] is True, first
            assert first["browser_scope"] == "opaque-consent-opaque-doc-/second-reloaded"
            assert page.evaluate("window.scopeRequests") == [
                "opaque-doc-/first", "opaque-doc-/second", "opaque-doc-/second-reloaded",
            ]
            assert second["browser"] is False and "browser_scope" not in second, second
            assert not errors, errors
            browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
print("Browser UI exact one-request scope PASS")
