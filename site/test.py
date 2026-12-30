"""Compare the offline playground with the native kernel, including edits."""
import json
from pathlib import Path
import subprocess
import sys

from playwright.sync_api import sync_playwright

site = Path(__file__).resolve().parent
kernel = site.parent / "kernel/target/release/texinsitu"


def native(tex, display, output):
    request = {"math": [{"tex": tex, "display": display}],
               "output": output, "cells": {"script_letters": True}}
    data = subprocess.check_output([kernel], input=json.dumps(request).encode())
    return json.loads(data)["layouts"][0]


def check(page):
    tex = page.locator("#tex").input_value()
    display = page.locator("#display").get_attribute("aria-pressed") == "true"
    expected = native(tex, display, "cells")
    rows = expected and (expected.get("rows") or [expected["segments"]])
    source = f"\\[\n {tex}\n\\]" if display else f"${tex}$"
    text = "\n".join("".join(s for s, _ in row) for row in rows) if rows else source
    assert page.locator("#cells").text_content() == text, tex
    assert page.locator("#copyCells").is_enabled() == bool(rows)
    if rows:  # Into the formula and out again.
        page.locator("#cells").click()
        assert page.locator("#cells").text_content() == source, tex
        page.locator("#cells").click()
        assert page.locator("#cells").text_content() == text, tex
    math = native(tex, display, "mathml")
    assert page.locator("#copyMath").is_enabled() == bool(math)
    if math:
        assert page.locator("#typeset math").evaluate(
            """(node, xml) => node.isEqualNode(
                new DOMParser().parseFromString(xml, 'application/xml').documentElement)""",
            math["mathml"]), tex
    else:
        assert page.locator("#typeset").text_content() == tex


with sync_playwright() as pw:
    for name in sys.argv[1:] or ["chromium"]:
        browser = getattr(pw, name).launch()
        page = browser.new_page()
        page.add_init_script("""Object.defineProperty(navigator, "clipboard",
            {value: {writeText: async text => { window.copied = text; }}})""")
        page.route("http{,s}://**", lambda route: route.abort())
        errors = []
        page.on("pageerror", lambda err: errors.append(err))
        page.on("request", lambda req: errors.append(req.url) if req.url.startswith("http") else None)
        page.goto((site / "target/index.html").as_uri())
        def copied_link():
            page.locator("#copyLink").click()
            return page.evaluate("window.copied")

        assert page.locator("ol a").count() > 0
        for specimen in page.locator("ol a").all():
            specimen.click()
            check(page)
            assert specimen.get_attribute("aria-current") == "true"
            assert copied_link() == page.url
            page.locator('.modes [aria-pressed="false"]').click()
            check(page)
        page.locator("#tex").fill(r"\sum_{i=1}^n x_i + 100\% & #")
        for style in ("inline", "display"):
            page.locator("#" + style).click()
            page.goto(copied_link())
            page.reload()
            assert page.locator("#tex").input_value() == r"\sum_{i=1}^n x_i + 100\% & #"
            assert page.locator("#" + style).get_attribute("aria-pressed") == "true"
        page.set_viewport_size({"width": 360, "height": 740})
        page.locator("#mono").click()
        assert "mono" in page.locator("#cells").get_attribute("class")
        for tex in [r"\frac{a}{b}", r"\frac{a}{", r"\frac{a}{b}", r"\text{<img>}", "x" * 100]:
            page.locator("#tex").fill(tex)
            check(page)
            assert not page.locator("img").count()
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        assert not errors, errors
        browser.close()
        print(name, "PASS")
