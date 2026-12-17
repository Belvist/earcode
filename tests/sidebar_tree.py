"""Project sidebar acceptance with disposable files, no provider/credentials.

EARAI_EXE=/path/to/earai python3 tests/sidebar_tree.py
For UI-only preflight against the previous verified engine, pass --assets ui.
Do not report that preflight as verification of a newly embedded binary.
"""
import argparse
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
from urllib.parse import urlsplit

from playwright.sync_api import expect, sync_playwright

NESTED = "src/api/gateway/routes.mjs"
PROJECT = {
    "src/api/gateway/routes.mjs": "export const captured_route = 'sidebar fixture';\n",
    "src/api/gateway/widget.tsx": "export const Widget = () => <div />;\n",
    "src/api/gateway/synthetic-very-long-name-that-should-truncate-without-a-scrollbar.py": "pass\n",
    "src/api/service.ts": "export const service = 1;\n",
    "src/auth/login.py": "print('hello')\n",
    "src/main.js": "export const boot = 1;\n",
    "config/app.yaml": "sample: true\n",
    "docs/readme.md": "# Fixture\n",
    "src/lib.rs": "fn main() {}\n",
    "src/scene.swift": "let scene = 1\n",
    "src/main.go": "package main\n",
    "src/core.cpp": "int foo() { return 0; }\n",
    "dataset.csv": "a,b\n1,2\n",
    "features.json": '{"enabled":true}\n',
    "mystery.qxz": "unknown\n",
    "py": "a basename without a suffix is not Python\n",
    "quoted-&-name.TS": "export const punctuation = true;\n",
}


def asset_override(page, assets, origin):
    if assets is None:
        return
    bundle = {"/app.js": "bundle.js", "/app.en.js": "bundle.en.js"}
    replacements = {key: ((assets / val).read_bytes(), "application/javascript") for key, val in bundle.items()}
    replacements["/style.css"] = (
        (assets / "style.css").read_bytes() + b"\n" + (assets / "studio.css").read_bytes(), "text/css",
    )
    for path, (body, kind) in replacements.items():
        def send_asset(route, _request, data=body, mime=kind):
            route.fulfill(body=data, content_type=mime)
        page.route(f"{origin}{path}*", send_asset)


def field(page, action, path):
    return page.locator(f'#tree button.tree-item[data-do="{action}"][data-value={json.dumps(path)}]')


def chrome(page, url, assets, theme):
    origin = f"http://127.0.0.1:{url.port}"
    asset_override(page, assets, origin)
    page.set_default_timeout(11000)
    errors = []
    page.on("pageerror", lambda exc: errors.append(str(exc)))
    tone = "&tone=black" if theme == "dark" else ""
    page.goto(f"{origin}/?layout=editor-preview{tone}#{url.fragment}")
    expect(page.locator("#shell")).to_be_visible()
    if not page.locator("#tree").is_visible():
        page.locator("#expand").click()
    expect(page.locator("#tree .tree-item").first).to_be_visible()
    return errors


def label_x(field):
    return field.locator(".tree-name").bounding_box()["x"]


def check_logo(page, item, logo):
    glyph = item.locator(f'.tree-glyph > svg[data-language="{logo}"]')
    expect(glyph).to_be_visible()
    expect(glyph).to_have_attribute("aria-hidden", "true")
    expect(glyph.locator("use")).to_have_attribute("href", "#ec-" + logo)
    expect(page.locator("#ec-" + logo)).to_have_count(1)
    # A broken or missing sprite can still have a 17px layout box.
    assert glyph.evaluate("e => e.getBBox().width > 40 && e.getBBox().height > 20")


def desktop(browser, url, assets, evidence, theme):
    page = browser.new_page(viewport={"width": 1360, "height": 950})
    read_paths = []
    page.on("request", lambda req: read_paths.append(req.post_data_json["path"])
            if urlsplit(req.url).path == "/api/read" and req.method == "POST" else None)
    try:
        errors = chrome(page, url, assets, theme)
        if theme == "dark":
            expect(page.locator("#side")).to_have_css("background-color", "rgb(0, 0, 0)")
        else:
            assert page.locator("#side").evaluate("e => getComputedStyle(e).backgroundColor") != "rgb(0, 0, 0)"
        page.locator('[data-do=foldAll]').click()
        src = field(page, "folder", "src")
        api = field(page, "folder", "src/api")
        gateway = field(page, "folder", "src/api/gateway")
        main = field(page, "file", "src/main.js")
        src.press("ArrowRight")
        expect(src).to_be_focused()
        expect(src).to_have_attribute("aria-expanded", "true")
        src.press("ArrowRight")
        expect(api).to_be_focused()
        api.press("ArrowRight")
        expect(api).to_have_attribute("aria-expanded", "true")
        expect(api).to_be_focused()
        page.keyboard.press("ArrowRight")
        expect(gateway).to_be_focused()
        page.keyboard.press("ArrowRight")
        expect(gateway).to_have_attribute("aria-expanded", "true")
        expect(gateway).to_be_focused()
        page.keyboard.press("ArrowRight")
        entry = field(page, "file", NESTED)
        expect(entry).to_be_focused()
        assert abs(label_x(api) - label_x(main)) <= 1
        assert 11 <= label_x(api) - label_x(src) <= 13
        assert 11 <= label_x(gateway) - label_x(api) <= 13
        assert 11 <= label_x(entry) - label_x(gateway) <= 13
        assert gateway.evaluate("e => e.parentElement.parentElement.parentElement.firstElementChild.dataset.value") == "src/api"
        assert entry.evaluate("e => e.parentElement.parentElement.parentElement.firstElementChild.dataset.value") == "src/api/gateway"
        expect(page.locator("#tree")).to_have_css("overflow-x", "hidden")
        assert page.locator("#tree").evaluate("e => e.scrollWidth <= e.clientWidth + 1")
        expect(entry).to_have_css("outline-style", "solid")
        expect(entry).to_have_css("outline-width", "2px")
        expect(page.locator("#tree .tree-mark")).to_have_count(0)
        for path, logo, detail in [
            (NESTED, "javascript", "JavaScript"),
            ("src/api/gateway/widget.tsx", "react", "TypeScript JSX"),
            ("src/api/service.ts", "typescript", "TypeScript"),
            ("quoted-&-name.TS", "typescript", "TypeScript"),
            ("src/lib.rs", "rust", "Rust"),
            ("src/scene.swift", "swift", "Swift"),
            ("src/main.go", "go-wordmark", "Go"),
            ("src/core.cpp", "cplusplus", "C++"),
        ]:
            item = field(page, "file", path)
            check_logo(page, item, logo)
            expect(item).to_have_attribute("title", path + " · " + detail)
            expect(item).to_have_accessible_name(Path(path).name + " · " + detail)
        for path, kind in [("dataset.csv", "csv"), ("features.json", "json")]:
            item = field(page, "file", path)
            expect(item.locator(".tree-glyph > svg.format-" + kind)).to_be_visible()
            expect(item).to_have_accessible_name(path + " · " + kind.upper())
        for path in ("mystery.qxz", "py"):
            item = field(page, "file", path)
            expect(item.locator(".tree-glyph [data-language]")).to_have_count(0)
            expect(item.locator(".tree-glyph > svg")).to_have_count(1)
            expect(item).to_have_accessible_name(path)
        page.keyboard.press("Enter")
        expect(page.locator("#sourceCode .cm-content")).to_contain_text("captured_route")
        expect(entry).to_have_attribute("aria-current", "true")
        expect(page.locator('.fileTab.current svg[data-language="javascript"]')).to_be_visible()
        expect(page.locator('#fileInfo svg[data-language="javascript"]')).to_be_visible()
        expect(page.locator("#tree [aria-current=true]")).to_have_count(1)
        expect(entry).to_be_focused()
        assert read_paths.count(NESTED) == 1, read_paths
        # Attach has a separate native button and never opens the file again.
        button = page.locator(f'#tree .tree-attach[data-value={json.dumps(NESTED)}]')
        assert button.evaluate("e => e.previousElementSibling.dataset.do") == "file"
        page.keyboard.press("Tab")
        expect(button).to_be_focused()
        page.keyboard.press("Enter")
        expect(page.locator('#attachments .tag').filter(has_text="routes.mjs")).to_have_count(1)
        assert read_paths.count(NESTED) == 1
        # Attach may send focus to the composer. Return by keyboard, then check
        # an asynchronous refresh does not lose the attachment control.
        entry.focus()
        page.keyboard.press("Tab")
        expect(button).to_be_focused()
        with page.expect_response(lambda r: urlsplit(r.url).path == "/api/files"):
            page.locator('[data-do=refresh]').evaluate("e => e.click()")
        expect(page.locator('[data-do=refresh]')).to_be_enabled()
        expect(button).to_be_focused()
        entry.focus()
        page.keyboard.press("ArrowLeft")
        expect(gateway).to_be_focused()
        page.keyboard.press("ArrowLeft")
        expect(gateway).to_have_attribute("aria-expanded", "false")
        expect(entry).to_have_count(0)
        expect(gateway).to_have_class("row tree-item tree-folder has-current")
        page.keyboard.press("ArrowRight")
        expect(entry).to_have_attribute("aria-current", "true")
        page.keyboard.press("Home")
        expect(page.locator('#tree .tree-item').first).to_be_focused()
        page.keyboard.press("End")
        expect(page.locator('#tree .tree-item').last).to_be_focused()
        config = field(page, "folder", "config")
        config.press("Enter")
        expect(field(page, "file", "config/app.yaml").locator(".tree-glyph > svg.format-yaml")).to_be_visible()
        field(page, "folder", "src/auth").press("Enter")
        check_logo(page, field(page, "file", "src/auth/login.py"), "python")
        expect(field(page, "file", "src/auth/login.py")).to_have_accessible_name("login.py · Python")
        assert not errors, errors
        if evidence:
            page.locator("#side").screenshot(path=evidence / "sidebar-keyboard.png")
            page.evaluate("document.activeElement.blur()")
            page.locator("#side").screenshot(path=evidence / "sidebar-desktop.png")
            page.screenshot(path=evidence / "workspace-desktop.png")
        print("Desktop: real files and read, four levels, single selection, attach, semantic type, arrows+Tab pass")
    finally:
        page.close()


def compact(browser, url, assets, evidence, width, theme):
    page = browser.new_page(viewport={"width": width, "height": 780}, has_touch=True, is_mobile=True)
    try:
        errors = chrome(page, url, assets, theme)
        tree = page.locator("#tree")
        folder = field(page, "folder", "src")
        if folder.get_attribute("aria-expanded") != "true":
            folder.tap()
        entry = field(page, "file", "src/main.js")
        expect(entry).to_be_visible()
        check_logo(page, entry, "javascript")
        short = field(page, "file", "src/core.cpp").locator(".tree-name")
        assert short.evaluate("""e => {
            const text = document.createRange()
            text.selectNodeContents(e)
            return e.clientWidth > text.getBoundingClientRect().width + 2
        }"""), "short file name should have space to avoid rounded-width ellipsis"
        assert page.locator("#side").bounding_box()["width"] <= width
        assert page.locator("body").evaluate("e => e.scrollWidth <= innerWidth + 1")
        assert tree.evaluate("e => e.scrollWidth <= e.clientWidth + 1")
        expect(page.locator('#tree .tree-attach[data-value="src/main.js"]')).to_be_visible()
        if evidence:
            page.locator("#side").screenshot(path=evidence / f"sidebar-{width}.png")
        page.locator("#tree button.file[data-value='src/main.js']").tap()
        expect(page.locator("#sourceCode .cm-content")).to_contain_text("boot")
        expect(tree).to_be_hidden()
        page.locator("#expand").tap()
        expect(entry).to_have_attribute("aria-current", "true")
        assert not errors, errors
        print(f"{width}px: actual touch disclosure, attach visible, file opens/collapses, no overflow")
    finally:
        page.close()


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--assets", type=Path)
    args.add_argument("--engine", default="webkit", choices=("webkit", "chromium"))
    args.add_argument("--evidence", type=Path)
    args.add_argument("--browser-executable", type=Path)
    args.add_argument("--desktop-only", action="store_true")
    args.add_argument("--theme", default="dark", choices=("dark", "light"))
    args.add_argument("--language", default="en", choices=("en", "ru"))
    plan = args.parse_args()
    with tempfile.TemporaryDirectory(prefix="earcode-tree-") as tmp:
        base = Path(tmp).resolve()
        root, profile = base / "workspace", base / "profile"
        root.mkdir()
        profile.mkdir()
        for rel, data in PROJECT.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(data, encoding="utf-8")
        (profile / "preferences.json").write_text(json.dumps({"settings": {
            "theme":"dark", "language": plan.language, "background_work":False, "auto_resume":False,
            "endpoint":"http://127.0.0.1:9/v1", "model":"fixture", "memory":False, "permit_commands":False,
        }}))
        env = {k:v for k,v in os.environ.items() if not k.startswith("EARAI_")}
        env.update(HOME=str(profile), EARAI_HOME=str(profile), EARAI_DISABLE_UPDATE_CHECK="1",
                   NO_PROXY="127.0.0.1,localhost")
        app = subprocess.Popen([os.environ["EARAI_EXE"], "--web", "--port", "0", root], env=env,
                               stdout=subprocess.PIPE, text=True)
        try:
            assert select.select([app.stdout], [], [], 10)[0], "engine did not start"
            url = urlsplit(app.stdout.readline().strip())
            assert url.hostname == "127.0.0.1" and url.fragment
            with sync_playwright() as pw:
                browser = getattr(pw, plan.engine).launch(
                    executable_path=plan.browser_executable,
                    args=["--disable-dev-shm-usage"] if plan.engine == "chromium" else None,
                )
                try:
                    desktop(browser, url, plan.assets, plan.evidence, plan.theme)
                    if not plan.desktop_only:
                        for width in (320, 390):
                            compact(browser, url, plan.assets, plan.evidence, width, plan.theme)
                finally:
                    browser.close()
        finally:
            app.terminate()
            app.wait(timeout=8)
