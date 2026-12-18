"""Render test documents with Chrome, then degrade them to look like scans.

Writes samples/<name>.png (the "scan") and samples/<name>.txt (the true text).
"""

import html
import random
import re
import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

HERE = Path(__file__).parent
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"

PAGE_CSS = """
body { margin: 0; background: white; color: #111; font: 15px/1.45 'Times New Roman', serif; }
.page { width: 816px; min-height: 1056px; padding: 72px 80px; box-sizing: border-box; }
h1 { font-size: 22px; margin: 0 0 6px; }
table { border-collapse: collapse; width: 100%; margin: 18px 0; }
td, th { border: 1px solid #333; padding: 5px 8px; text-align: left; }
th { background: #e8e8e8; }
.r { text-align: right; }
.hand { font-family: 'Bradley Hand', cursive; font-size: 19px; color: #1a2a6c; }
.field { border-bottom: 1px solid #333; display: inline-block; min-width: 260px; }
.row { margin: 14px 0; }
"""

LETTER = """
<div class="page">
<p>Harbor Point Construction LLC<br>418 Mill Street<br>Dayton, OH 45402</p>
<p>March 3, 2026</p>
<p>Mr. Daniel Ortega<br>Ortega Properties<br>92 Linden Avenue<br>Kettering, OH 45429</p>
<p>Re: Change Order 7, Linden Avenue Renovation</p>
<p>Dear Mr. Ortega,</p>
<p>Following our site visit on February 26, we propose replacing the existing cast iron drain
line in the basement with 4-inch PVC. The original line shows corrosion along roughly 38 feet
of its length, and two joints are already weeping. Leaving it in place would put the new
finished floor at risk.</p>
<p>The added cost is $4,860.00, which covers removal, new pipe and fittings, inspection, and
patching the slab. This work adds three working days to the schedule. Substantial completion
moves from April 17 to April 22.</p>
<p>Please sign and return this letter by March 10 so we can order materials. If you have
questions, call me at (937) 555-0142.</p>
<p>Sincerely,</p>
<p>Margaret Hale<br>Project Manager</p>
</div>
"""

INVOICE = """
<div class="page">
<h1>INVOICE</h1>
<p>Invoice No. 2026-0318<br>Date: March 18, 2026<br>Due: April 17, 2026</p>
<p>Bill to: Ortega Properties, 92 Linden Avenue, Kettering, OH 45429</p>
<table>
<tr><th>Item</th><th>Description</th><th class="r">Qty</th><th class="r">Unit</th><th class="r">Amount</th></tr>
<tr><td>101</td><td>Demolition and haul-off</td><td class="r">1</td><td class="r">1,250.00</td><td class="r">1,250.00</td></tr>
<tr><td>204</td><td>4-inch PVC drain line, per foot</td><td class="r">38</td><td class="r">42.50</td><td class="r">1,615.00</td></tr>
<tr><td>205</td><td>Cleanout fittings</td><td class="r">3</td><td class="r">88.00</td><td class="r">264.00</td></tr>
<tr><td>310</td><td>Concrete slab patch</td><td class="r">12</td><td class="r">65.00</td><td class="r">780.00</td></tr>
<tr><td>412</td><td>Plumbing inspection fee</td><td class="r">1</td><td class="r">175.00</td><td class="r">175.00</td></tr>
</table>
<p class="r">Subtotal: 4,084.00<br>Sales tax (7.25%): 296.09<br><b>Total due: 4,380.09</b></p>
<p>Make checks payable to Harbor Point Construction LLC. Late payments accrue 1.5% interest per month.</p>
</div>
"""

FORM = """
<div class="page">
<h1>Site Inspection Report</h1>
<div class="row">Inspector: <span class="field hand">Walt Brennan</span></div>
<div class="row">Date: <span class="field hand">3/21/26</span></div>
<div class="row">Address: <span class="field hand">92 Linden Ave, Kettering</span></div>
<div class="row">Permit number: <span class="field hand">BLD-26-04471</span></div>
<p>Check one: [x] Passed &nbsp; [ ] Failed &nbsp; [ ] Re-inspect</p>
<div class="row">Notes:</div>
<p class="hand">Drain line slope OK at 1/4 in per ft. Cleanout access needs a cover plate before final.
Slab patch cured, no cracks.</p>
<div class="row">Signature: <span class="field hand">W. Brennan</span></div>
</div>
"""

DOCS = {"letter": LETTER, "invoice": INVOICE, "form": FORM}


def ground_truth(body: str) -> str:
    text = re.sub(r"<br\s*/?>", "\n", body)
    text = re.sub(r"</(p|div|tr|h1)>", "\n", text)
    text = re.sub(r"</t[dh]>", " ", text)
    text = re.sub(r"<[^>]+>", "", text)
    text = html.unescape(text).replace("\xa0", " ")
    lines = [re.sub(r"[ \t]+", " ", ln).strip() for ln in text.splitlines()]
    return "\n".join(ln for ln in lines if ln) + "\n"


def render(name: str, body: str) -> Path:
    src = HERE / f".{name}.html"
    src.write_text(f"<!doctype html><meta charset=utf-8><style>{PAGE_CSS}</style>{body}")
    clean = HERE / f".{name}.clean.png"
    subprocess.run(
        [CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars",
         "--force-device-scale-factor=2.5", "--window-size=816,1056",
         f"--screenshot={clean}", src.as_uri()],
        check=True, capture_output=True,
    )
    return clean


LEVELS = {
    # suffix: skew degrees, blur radius, noise sigma, speckle share, output scale, JPEG quality, stain
    "": dict(skew=1.5, blur=1.1, noise=9, speckle=0.0006, scale=2 / 3, quality=55, stain=False),        # office scanner, ~200 dpi
    "_rough": dict(skew=3.0, blur=2.0, noise=22, speckle=0.004, scale=0.5, quality=30, stain=False),   # bad fax, ~150 dpi
    "_awful": dict(skew=4.0, blur=2.6, noise=30, speckle=0.008, scale=0.36, quality=18, stain=True),   # phone photo of a third-generation copy, ~110 dpi
}


def degrade(clean: Path, out: Path, seed: int, level: dict) -> None:
    """Make a clean render look scanned: skew, blur, uneven lighting, speckle, low resolution, JPEG."""
    rng = random.Random(seed)
    img = Image.open(clean).convert("L")
    img = img.rotate(rng.uniform(-level["skew"], level["skew"]), resample=Image.BICUBIC, expand=False, fillcolor=255)
    img = img.filter(ImageFilter.GaussianBlur(level["blur"]))
    a = np.asarray(img, dtype=np.float32)
    h, w = a.shape
    shade = np.linspace(0.93, 1.0, w)[None, :] * np.linspace(1.0, 0.95, h)[:, None]
    a = a * 0.86 * shade + 18
    np_rng = np.random.default_rng(seed)
    if level["stain"]:
        yy, xx = np.mgrid[0:h, 0:w]
        cx, cy, r = w * 0.62, h * 0.30, w * 0.13
        d = np.sqrt((xx - cx) ** 2 + (yy - cy) ** 2)
        ring = np.exp(-((d - r) ** 2) / (2 * (w * 0.006) ** 2)) * 70 + (d < r) * 28
        a -= ring
        fold = np.exp(-((yy - h * 0.48) ** 2) / (2 * 6.0 ** 2)) * 45
        a -= fold
    a += np_rng.normal(0, level["noise"], a.shape)
    a[np_rng.random(a.shape) < level["speckle"]] = 40
    img = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    img = img.resize((int(w * level["scale"]), int(h * level["scale"])), Image.BILINEAR)
    img.save(out.with_suffix(".jpg"), quality=level["quality"])
    Image.open(out.with_suffix(".jpg")).save(out)
    out.with_suffix(".jpg").unlink()


def main() -> None:
    names = sys.argv[1:] or list(DOCS)
    for i, name in enumerate(names):
        body = DOCS[name]
        truth = ground_truth(body)
        clean = render(name, body)
        for suffix, level in LEVELS.items():
            (HERE / f"{name}{suffix}.txt").write_text(truth)
            degrade(clean, HERE / f"{name}{suffix}.png", seed=i + 1, level=level)
            print("wrote", HERE / f"{name}{suffix}.png")


if __name__ == "__main__":
    main()
