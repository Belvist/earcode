"""Consumer-side fixture: Ear is visible before Agent mode, with no preview query.

Uses the shipped UI bundles and real responsive CSS. No model, user profile,
OS permissions, or API server is touched. Backend access tests live in devices.py.
"""
import re
from pathlib import Path
from urllib.parse import urlsplit

from playwright.sync_api import expect, sync_playwright


UI = Path(__file__).resolve().parents[1] / "ui"


def check(browser, paired, width, avatar_off=False, locale="en"):
    origin = ("https" if paired else "http") + "://127.0.0.1:8158"
    context = browser.new_context(viewport={"width": width, "height": 844},
                                  has_touch=width < 500, service_workers="block")
    page = context.new_page()
    page.set_default_timeout(3500)
    errors, calls = [], []
    page.on("pageerror", lambda exc: errors.append(str(exc)))
    mode = "plan" if paired else "chat"
    reply_modes = ["agent", mode]
    chat = {"id": "fixture-chat", "title": "Earlier conversation"}
    settings = {"mode": mode, "model": "fixture", "endpoint": "http://127.0.0.1:8080/v1",
                "theme": "light" if paired else "dark", "language": locale,
                "runtime": "python", "layout": "classic"}
    init = {"root": "/fixture", "settings": settings, "chats": [chat], "files": [], "recent": [],
            "edit": not paired, "desktop": False, "browser": False, "version": "fixture"}
    outputs = {"access": {"edit": False, "session": "test-pair"}, "init": init,
               "files": [], "status": {"online": True, "models": ["fixture"]}, "runs": []}

    def respond(route):
        url = urlsplit(route.request.url)
        assert url.hostname == "127.0.0.1"
        path = url.path
        if path.startswith("/api/"):
            op = path[5:]
            calls.append(op)
            if op == "chat":
                def reply(turn_mode):
                    answer = "Example answer"
                    if reply_modes == ["agent"]:
                        answer += "\n\n" + ("Paragraph showing code results.\n\n" * 60)
                    return {"mode": turn_mode, "prompt": "Read the file", "answer": answer,
                         "model": "fixture", "steps": [], "outcome": "completed", "files": []}
                return route.fulfill(json={**chat, "turns": [reply(m) for m in reply_modes]})
            return route.fulfill(json=outputs.get(op, []))
        if path == "/style.css":
            return route.fulfill(content_type="text/css", body="\n".join(
                (UI / name).read_text() for name in ("style.css", "studio.css")))
        html, js = ("index.en.html", "bundle.en.js") if locale == "en" else ("index.html", "bundle.js")
        routes = {"/": (html, "text/html"), "/app.en.js": (js, "application/javascript"),
                  "/app.js": (js, "application/javascript")}
        if path in routes:
            name, mime = routes[path]
            return route.fulfill(path=str(UI / name), content_type=mime)
        return route.fulfill(status=404)

    page.route("**/*", respond)
    try:
        # The normal owner hash is its local capability; there is no layout or avatar flag.
        page.goto(origin + "/" + ("?avatar=off" if avatar_off else "") + ("" if paired else "#fixture"))
        loc = page.locator
        expect(loc("#status")).to_have_class("online")
        expect(loc("#shell")).to_be_visible()
        if not avatar_off:
            assert not urlsplit(page.url).query
        expect(loc("#messages > article")).to_have_count(0)

        if loc("#showThread").is_visible():
            expand = loc("#showThread")
            expect(expand).to_have_accessible_name(re.compile(".+"))
            if not avatar_off:
                expect(expand.locator(".earChatIdentity")).to_be_visible()
            expand.click()
        elif not loc("#crumb").is_visible():
            loc("#panelButton").click()
        head = loc(".chatHead > .earChatIdentity")
        if avatar_off:
            expect(loc(".earChatIdentity")).to_have_count(0)
            return
        expect(head).to_be_visible()
        expect(head).to_have_attribute("aria-hidden", "true")
        expect(head).to_have_attribute("alt", "")
        assert head.evaluate("img => img.complete && img.naturalWidth > 0 && img.src.startsWith('data:image/svg+xml;')")
        expect(loc("#messages .agentCloud")).to_have_count(0)

        def open_history():
            loc("#crumb").click()
            loc('#popup [data-do="chat"][data-value="fixture-chat"]').click()
            expect(loc("#messages .prose").last).to_contain_text("Example answer")

        open_history()
        expect(head).to_be_visible()
        expect(loc("#messages > article:last-child .byline :is(.mark,.agentCloud)")).to_have_count(0)
        # Start fresh, then open the same fixture ID as an Agent transcript;
        # no real AI calls or actions are initiated in either role.
        reply_modes[:] = ["agent"]
        page.reload()
        expect(loc("#status")).to_have_class("online")
        if not loc("#crumb").is_visible():
            loc("#panelButton").click()
        open_history()
        inline = loc(".byline .agentCloud img")
        messages = loc("#messages")
        messages.evaluate("el => el.scrollTop = el.scrollHeight")
        expect(inline).not_to_be_in_viewport()
        expect(head).to_be_visible()
        crumb_left = loc("#crumb").bounding_box()["x"]
        messages.evaluate("el => el.scrollTop = 0")
        expect(inline).to_be_in_viewport(ratio=0.75)
        expect(head).to_be_hidden()
        assert abs(loc("#crumb").bounding_box()["x"] - crumb_left) < 1  # No header shift during scroll.
        messages.evaluate("el => el.scrollTop = el.scrollHeight")
        expect(inline).not_to_be_in_viewport()
        expect(head).to_be_visible()
        if paired:
            expect(loc("#workspaceTools")).to_be_hidden()
            expect(loc("#project")).to_be_disabled()
            expect(loc("footer [data-do=settings]")).to_be_hidden()
            assert not set(calls).intersection({"settings", "send", "computer", "desktop_access"})
        assert not errors, errors
        print(f"PASS {browser.browser_type.name} {locale} {width}px "
              f"{'paired' if paired else 'owner'} empty, {mode}, and Agent")
    finally:
        context.close()


if __name__ == "__main__":
    with sync_playwright() as pw:
        for engine in (pw.chromium, pw.webkit):
            browser = engine.launch()
            try:
                for paired in (False, True):
                    for width, loc in ((390, "en"), (1440, "ru")):
                        check(browser, paired, width, locale=loc)
                check(browser, False, 390, avatar_off=True)
            finally:
                browser.close()
