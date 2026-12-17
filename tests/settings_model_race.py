"""Stale model discovery cannot mutate settings after input changes or newer probes."""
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
        "language": "en", "model": "alpha", "endpoint": "http://127.0.0.1:8790/v1",
        "context_limit": 8192, "background_work": False,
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
              const json = (body, status = 200) => new Response(JSON.stringify(body), {status});
              const set = window.setTimeout.bind(window), clear = window.clearTimeout.bind(window);
              let discovery;
              const discoveryId = -8791;
              window.setTimeout = (fn, delay, ...args) => {
                if (delay !== 800 || document.querySelector('#address')?.value !== 'http://127.0.0.1:8791/v1')
                  return set(fn, delay, ...args);
                discovery = () => fn(...args);
                window.discoveryArmed = true;
                return discoveryId;
              };
              window.clearTimeout = id => {
                if (id === discoveryId) discovery = null;
                else clear(id);
              };
              window.releaseDiscovery = async () => {
                const run = discovery;
                discovery = null;
                run?.();
                await Promise.resolve();
              };
              window.probes = [];
              window.replies = [];
              window.fetch = (path, options) => {
                if (path !== '/api/status') return fetch(path, options);
                const {endpoint, model} = JSON.parse(options.body);
                if (endpoint !== 'http://127.0.0.1:8791/v1')
                  return Promise.resolve(json({online:true, models:['alpha'], context:8192}));
                const i = window.probes.push(model) - 1;
                return new Promise(resolve => {
                  window.replies[i] = (context, label) => resolve(context
                    ? json({online:true, models:[model, label], context})
                    : json({error:label}, 400));
                });
              };
            })()""")
            page.goto(url)
            page.wait_for_selector("#status.online", state='attached')
            page.click('[data-do="settings"]:visible')
            page.evaluate("""() => {
              const endpoint = document.querySelector('#address');
              endpoint.value = 'http://127.0.0.1:8791/v1';
              endpoint.dispatchEvent(new Event('input', {bubbles:true}));
              document.querySelector('#modal [data-do="test"]').click();
            }""")
            page.wait_for_function("() => Boolean(window.replies[0])")
            assert page.evaluate("window.discoveryArmed === true")
            page.fill("#modelId", "beta")
            page.evaluate("window.releaseDiscovery()")
            assert page.evaluate("window.probes") == ["alpha"]  # Explicit Check consumed the pending debounce.
            page.click('#modal [data-do="test"]')
            page.wait_for_function("() => Boolean(window.replies[1])")
            page.evaluate("window.replies[1](32768, 'latest-beta')")
            page.wait_for_function("() => document.querySelector('#ctx').value === '32768'")
            page.evaluate("""async () => {
              window.replies[0](131072, 'stale-alpha');
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }""")
            assert page.input_value("#modelId") == "beta"
            assert page.input_value("#ctx") == "32768"
            page.focus("#modelId")
            assert page.locator('#modelList [data-model="latest-beta"]').count() == 1
            assert page.locator('#modelList [data-model="stale-alpha"]').count() == 0

            page.click('#modal [data-do="test"]')
            page.wait_for_function("() => Boolean(window.replies[2])")
            page.click('#modal [data-do="test"]')
            page.wait_for_function("() => Boolean(window.replies[3])")
            page.evaluate("window.replies[3](65536, 'latest-same-model')")
            page.wait_for_function("() => document.querySelector('#ctx').value === '65536'")
            page.evaluate("""async () => {
              window.replies[2](0, 'obsolete probe error');
              await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }""")
            assert page.input_value("#ctx") == "65536"
            assert page.locator("#modalError:visible").count() == 0
            assert "connected" in page.locator("#testResult").inner_text().lower()
            assert page.evaluate("window.probes") == ["alpha", "beta", "beta", "beta"]
            page.focus("#modelId")
            assert page.locator('#modelList [data-model="latest-same-model"]').count() == 1
            page.evaluate("""() => {
              const field = document.querySelector('#keyField');
              field.value = 'fixture-draft-not-a-secret';
              field.dispatchEvent(new Event('input', {bubbles:true}));
              field.value = '';
            }""")
            assert page.locator("#modelList").is_hidden()
            assert page.locator("#modelList [data-model]").count() == 0
            assert page.input_value("#modelId") == "beta"
            assert page.input_value("#ctx") == "65536"
            assert not errors, errors
            browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
print("Settings model probe generation and context isolation PASS")
