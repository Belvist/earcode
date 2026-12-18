"""Owner settings and cloud handoff without contacting an external provider."""
import json
import os
import select
import subprocess
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from tempfile import TemporaryDirectory
from playwright.sync_api import expect, sync_playwright

ENDPOINT = "https://provider-fixture.example/v1"
DISCOVERY_ERRORS = (401, 403, 429, 503)
PROVIDER_ERROR_BODY = b'{"error":{"message":"local fixture response must not be displayed"}}'

class LocalFixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass
    def do_GET(self):
        for status in DISCOVERY_ERRORS:
            if self.path == f"/error/{status}/v1/models":
                self.send_response(status)
                self.send_header("Content-Type","application/json")
                self.end_headers()
                self.wfile.write(PROVIDER_ERROR_BODY)
                return
        if self.path != "/v1/models":
            self.send_response(404)
            self.end_headers()
            return
        body = b'{"data":[{"id":"local-fixture"}]}'
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        self.server.unexpected_posts.append(self.path)
        self.send_response(500)
        self.end_headers()

def exercise(browser, locale, width, fixture):
    with TemporaryDirectory(prefix="ear-provider-") as raw:
        scratch = Path(raw).resolve()
        profile, root = scratch / "profile", scratch / "project"
        profile.mkdir()
        root.mkdir()
        local = f"http://127.0.0.1:{fixture.server_port}/v1"
        (profile / "preferences.json").write_text(json.dumps({
            "onboarded":True, "settings":{"language":locale,"theme":"light","endpoint":local,"model":"local-fixture"},
        }))
        app = subprocess.Popen(
            [os.environ["EARAI_EXE"], "--web", str(root)],
            env={**os.environ, "EARAI_HOME":str(profile), "EARAI_DISABLE_UPDATE_CHECK":"1"},
            stdout=subprocess.PIPE,
            text=True,
        )
        context = browser.new_context(viewport={"width":width,"height":850})
        context.route("https://**/*", lambda route: route.abort())
        if browser.browser_type.name == "webkit":
            context.add_init_script("""
                window.providerBridgeCalls = [];
                window.webkit ||= {};
                window.webkit.messageHandlers ||= {};
                window.webkit.messageHandlers.earai = {postMessage: value => window.providerBridgeCalls.push(value)};
            """)
        page = context.new_page()
        errors = []
        page.on("pageerror", lambda err: errors.append(str(err)))
        try:
            assert select.select([app.stdout],[],[],10)[0]
            url = app.stdout.readline().strip()
            base, token = url.split("#",1)
            def api(op, data=None, code=200):
                r = page.request.post(base+"api/"+op, data=data or {}, headers={"X-EARAI":token})
                assert r.status == code, (op,r.status,r.text())
                return r.json()
            # Public but unsaved is rejected, including when a status caller supplies a key.
            initial = api("init")
            assert api("settings", {"settings":initial["settings"],
                                    "api_key":"LOCAL_SESSION_FIXTURE"})["profile"]["has_key"]
            api("status", {"endpoint":ENDPOINT,"api_key":"NOT_SENT"}, code=400)
            api("settings", {"settings":{**initial["settings"],"endpoint":ENDPOINT}}, code=400)
            api("settings", {"settings":{**initial["settings"],"endpoint":"http://provider-fixture.example/v1",
                                        "custom_provider":True}}, code=400)
            page.goto(url)
            page.locator("footer [data-do=settings]").press("Enter")
            loc = page.locator

            def expect_send_error(expected):
                draft = "Keep this draft when connection fails."
                loc("#prompt").fill(draft)
                loc("#send").press("Enter")
                expect(loc("#modal")).to_be_visible()
                expect(loc("#testResult")).to_have_text(expected)
                expect(loc("#prompt")).to_have_value(draft)
                assert not fixture.unexpected_posts

            button = loc("[data-provider='7']")
            expect(button).to_have_accessible_name("Свой провайдер" if locale=="ru" else "Custom provider")
            expect(loc(".providers button .providerMark")).to_have_count(9)
            expect(loc(".providers button .providerMark svg")).to_have_count(8)
            expect(loc(".providers button img")).to_have_count(0)
            nvidia=loc("[data-provider='8']")
            expect(nvidia).to_have_accessible_name("NVIDIA NIM")
            nvidia.click()
            nvidia_endpoint = "https://integrate.api.nvidia.com/v1"
            nvidia_model = "nvidia/nemotron-3-nano-30b-a3b"
            expect(loc("#address")).to_have_value(nvidia_endpoint)
            expect(loc("#modelId")).to_be_focused()
            expect(loc("#modelId")).to_have_value("")  # An example is not a silently chosen model.
            expect(loc("#modelId")).to_have_attribute("placeholder", nvidia_model)
            expect(loc("#providerModelHint")).to_contain_text("Скопируйте точный ID" if locale=="ru" else "Copy the exact model ID")
            expect(loc("#connectionNote")).to_contain_text("запросит список моделей" if locale=="ru" else "requests the model list")
            link = loc("#nvidiaModels")
            expect(link).to_have_role("link")
            expect(link).to_be_visible()
            expect(link).to_have_attribute("href", "https://docs.api.nvidia.com/nim/reference/llm-apis")
            assert link.evaluate("a => a.tabIndex") == 0
            if browser.browser_type.name == "webkit":
                link.press("Enter")
                assert page.evaluate("providerBridgeCalls.filter(x => x === 'openNvidiaModels').length") == 1
            loc("[data-do=test]").click()
            expect(loc("#testResult")).to_contain_text("Сначала сохраните" if locale=="ru" else "Save the new provider")
            assert api("init")["settings"]["endpoint"] == local

            # Save the official endpoint and an explicitly entered model ID.
            # No NVIDIA key is supplied: both discovery probes stop before DNS/HTTP.
            loc("#modelId").fill(nvidia_model)
            loc("#settingsDone").click()
            expect(loc("#modal")).to_be_hidden()
            approved = api("init")
            assert approved["settings"]["endpoint"] == nvidia_endpoint and approved["settings"]["model"] == nvidia_model
            assert approved["settings"]["custom_provider"] and not approved["has_key"]
            page.locator("footer [data-do=settings]").press("Enter")
            loc("[data-do=test]").click()
            expect(loc("#testResult")).to_contain_text("ключ" if locale=="ru" else "Enter a key for this provider")

            button.click()
            expect(loc("#address")).to_be_focused()
            loc("#address").fill(ENDPOINT)
            expect(link).to_be_hidden()
            expect(loc("#providerModelHint")).to_contain_text("документации провайдера" if locale=="ru" else "provider’s documentation")
            loc("#modelId").fill("demo-model")
            loc("[data-do=test]").click()
            expect(loc("#testResult")).to_contain_text("Сначала сохраните" if locale=="ru" else "Save the new provider")
            assert api("init")["settings"]["endpoint"] != ENDPOINT    # No auto-save grants a new destination.
            loc("#settingsDone").click()
            expect(loc("#modal")).to_be_hidden()
            saved=api("init")
            assert saved["settings"]["custom_provider"] and saved["settings"]["endpoint"]==ENDPOINT
            assert not saved["has_key"]
            assert "LOCAL_SESSION_FIXTURE" not in (profile/"preferences.json").read_text()
            assert api("status", {"endpoint":ENDPOINT})["online"] is False
            api("status", {"endpoint":"https://other-fixture.example/v1","api_key":"NOT_SENT"}, code=400)
            api("send", {"prompt":"must not send without confirmation"}, code=400)

            page.reload()
            page.locator("footer [data-do=settings]").press("Enter")
            expect(button).to_have_attribute("aria-pressed","true")
            expect(loc("#address")).to_have_value(ENDPOINT)
            expect(loc("#modelId")).to_have_value("demo-model")
            expect(loc("#keyField")).to_have_value("")
            expect(loc("#savedProviders option").last).to_contain_text("demo-model")
            loc("[data-do=test]").click()
            expect(loc("#testResult")).to_contain_text("ключ" if locale=="ru" else "Enter a key for this provider")
            loc("#settingsDone").click()
            expect(loc("#modal")).to_be_hidden()

            # Sending without a saved key must preserve the draft and give the
            # same diagnosis as "Test connection", without any HTTP request to
            # the fixture domain (authorization stops before network I/O).
            expect_send_error("Введите API-ключ для этого провайдера" if locale=="ru" else "Enter a key for this provider")

            # An installed local server can support chat without listing models.
            # Show that diagnosis without pretending discovery succeeded.
            manual_endpoint = local.replace("/v1", "/manual/v1")
            api("settings", {"settings":{**initial["settings"],"endpoint":manual_endpoint}})
            assert api("status")["manual"]
            page.reload()
            expect(loc("#status .statusLabel")).to_have_text("Список моделей недоступен" if locale=="ru" else "Model list unavailable")
            assert "online" not in loc("#status").get_attribute("class").split()
            page.locator("footer [data-do=settings]").press("Enter")
            expect(loc("#providerModelHelp")).to_be_hidden()

            # Discovery failures must not be replaced by "Server unavailable"
            # at the chat entry point. Exact text checks also prohibit leaking
            # the fixture response body and verify RU/EN reuse the same reason.
            for status in DISCOVERY_ERRORS:
                endpoint = f"http://127.0.0.1:{fixture.server_port}/error/{status}/v1"
                api("settings", {"settings":{**initial["settings"],"endpoint":endpoint}})
                page.reload()
                prefix = "Сервер вернул HTTP" if locale=="ru" else "Server returned HTTP"
                expected = f"{prefix} {status} {HTTPStatus(status).phrase}"
                expect_send_error(expected)
                loc("[data-do=test]").click()
                expect(loc("#testResult")).to_have_text(expected)
            assert not errors,errors
            print(f"Custom provider PASS {browser.browser_type.name} {locale} {width}px")
        finally:
            context.close()
            app.terminate()
            app.wait(timeout=10)

if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),LocalFixture) as fixture, sync_playwright() as pw:
        fixture.unexpected_posts = []
        Thread(target=fixture.serve_forever,daemon=True).start()
        try:
            for engine, locale, width in ((pw.webkit,"ru",390),(pw.chromium,"en",1440)):
                browser = engine.launch()
                try:
                    exercise(browser,locale,width,fixture)
                finally:
                    browser.close()
        finally:
            fixture.shutdown()
