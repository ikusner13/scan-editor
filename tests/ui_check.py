"""Drive the editor in headless Chrome: upload, edit, annotate, review, export.

    uv run python tests/ui_check.py http://127.0.0.1:8765 samples/invoice_rough.png <out dir>
"""

import sys
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

base, sample, out = sys.argv[1], sys.argv[2], Path(sys.argv[3])
out.mkdir(parents=True, exist_ok=True)

with sync_playwright() as p:
    browser = p.chromium.launch(channel="chrome", headless=True)
    page = browser.new_page(viewport={"width": 1600, "height": 1000}, accept_downloads=True)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.on("console", lambda m: m.type == "error" and errors.append(m.text))

    page.goto(base)
    page.set_input_files("#file", sample)
    page.select_option("#engine", "paddle")
    page.select_option("#checker", "apple")
    page.click("#go")
    page.wait_for_selector("#doc .unit", timeout=180_000)
    page.screenshot(path=out / "1-opened.png")
    print("to check:", page.inner_text("#n-check"))

    # Edit a table cell: quantity of the cleanout fittings 3 -> 4
    cell = page.locator("td.unit", has_text="Cleanout fittings").locator("xpath=following-sibling::td[1]")
    cell.click()
    page.keyboard.press("Meta+A")
    page.keyboard.type("4")
    page.keyboard.press("Enter")
    print("after cell edit, changes:", page.inner_text("#n-changes"))

    # Edit a paragraph: change the due date
    para = page.locator(".unit", has_text="Due: April 17, 2026")
    para.click()
    page.keyboard.press("End")
    for _ in range(len("April 17, 2026")):
        page.keyboard.press("Backspace")
    page.keyboard.type("May 1, 2026")
    page.keyboard.press("Enter")
    print("after date edit, changes:", page.inner_text("#n-changes"))

    # Note on the total
    total = page.locator(".unit", has_text="Total due")
    total.evaluate("""el => { const r = document.createRange(); r.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(r); }""")
    page.click("#note-btn")
    page.fill("#note-text", "Recheck after quantity change")
    page.click("#note-save")

    # Highlight the invoice number
    inv = page.locator(".unit", has_text="Invoice No.")
    inv.evaluate("""el => { const r = document.createRange(); r.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(r); }""")
    page.click("#hl-btn")

    page.screenshot(path=out / "2-edited.png")
    expect(page.locator("#n-changes")).to_have_text("2")
    expect(page.locator("#n-notes")).to_have_text("2")
    print("changes panel:", page.inner_text("#tab-changes").replace("\n", " | "))

    page.click("#view-changes")
    page.screenshot(path=out / "3-show-changes.png")
    page.click('.tabs button[data-tab="log"]')
    page.screenshot(path=out / "4-history.png")
    page.click("#view-edit")

    # Reload: everything must persist
    page.reload()
    page.wait_for_selector("#doc .unit")
    expect(page.locator("#n-changes")).to_have_text("2")
    expect(page.locator("#n-notes")).to_have_text("2")

    page.check("#with-scan")
    for kind in ("clean", "redline"):
        with page.expect_download(timeout=60_000) as dl:
            page.click(f"#pdf-{kind}")
        dl.value.save_as(out / f"{kind}.pdf")
        print("saved", out / f"{kind}.pdf")

    print("js errors:", errors or "none")
    browser.close()
