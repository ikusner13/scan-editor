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

# Layouts where reading order is easy to get wrong. The DOM order is the true reading order.
# Diagram labels sit between <!--fig--> markers: they have no single right order, so they are
# left out of the .txt truth and listed in <name>.labels.txt instead.

COLUMNS = """
<div class="page">
<h1>Linden Avenue Project Update</h1>
<p class="byline">Harbor Point Construction LLC, Issue 4, March 2026</p>
<div class="cols">
<p>Demolition in the basement finished on March 6, two days ahead of plan. Crews removed the old
plaster, the cast iron drain line and a section of damaged slab near the north wall.</p>
<p>The new drain line is 4-inch PVC laid at a quarter inch per foot. Three cleanouts were added so
future blockages can be cleared without opening the floor.</p>
<div class="pull">"The slab patch cured clean, with no cracks at the joints."</div>
<p>Plumbing passed inspection on March 21. The inspector asked for a cover plate on the cleanout
access before final sign-off, and that part is on order.</p>
<p>Next week the electricians start rough-in for the kitchen. Expect the water to be shut off on
Tuesday morning between 8 and 11 while the new supply lines are tied in.</p>
<p>Questions about the schedule go to Margaret Hale at (937) 555-0142. Billing questions go to the
office at (937) 555-0100.</p>
</div>
</div>
"""

DIAGRAM = """
<div class="page">
<h1>Basement Drain Layout</h1>
<p>The sketch below shows how the new drain line runs from the laundry corner to the main stack.
Flow goes from left to right.</p>
<!--fig--><div class="fig">
<div class="box" style="left:20px;top:40px">Laundry sink</div>
<div class="box" style="left:230px;top:40px">Cleanout A</div>
<div class="box" style="left:440px;top:40px">Main stack</div>
<div class="box" style="left:230px;top:170px">Floor drain</div>
<div class="arrow" style="left:150px;top:62px;width:78px"></div>
<div class="arrow" style="left:360px;top:62px;width:78px"></div>
<div class="varrow" style="left:290px;top:100px;height:68px"></div>
<div class="tag" style="left:120px;top:20px">38 ft</div>
<div class="tag" style="left:335px;top:20px">12 ft</div>
</div><!--/fig-->
<p class="caption">Figure 1. Drain line plan, not to scale.</p>
<p>Cleanout A sits under the stairs and needs a removable cover plate. The floor drain ties in from
below, so its trap must be primed before the final inspection on April 15.</p>
</div>
"""

SIDEBYSIDE = """
<div class="page">
<h1>Fixture Schedule</h1>
<div class="split">
<div class="left">
<table class="plain">
<tr><td>Kitchen faucet</td><td>Model K-596</td><td>1</td></tr>
<tr><td>Bath faucet</td><td>Model B-210</td><td>2</td></tr>
<tr><td>Toilet</td><td>Model T-12</td><td>2</td></tr>
<tr><td>Water heater</td><td>50 gal gas</td><td>1</td></tr>
</table>
</div>
<div class="right">
<p>Notes: The owner supplies the kitchen faucet. All other fixtures are ordered by us and
delivered on April 2.</p>
<p>Substitutions need written approval before ordering.</p>
</div>
</div>
<table>
<tr><th rowspan="2">Room</th><th colspan="2">Finish</th></tr>
<tr><th>Floor</th><th>Walls</th></tr>
<tr><td>Kitchen</td><td>Tile</td><td>Paint</td></tr>
<tr><td>Bath</td><td>Tile</td><td>Tile</td></tr>
<tr><td>Basement</td><td>Sealed slab</td><td>Paint</td></tr>
</table>
</div>
"""

MIXED = """
<div class="page">
<h1>Change Order 8</h1>
<div class="split">
<div class="left">
<p>The owner asked to move the laundry from the basement to the first floor. This changes the
drain and the venting.</p>
<table>
<tr><th>Item</th><th class="r">Cost</th></tr>
<tr><td>Reroute drain</td><td class="r">1,180.00</td></tr>
<tr><td>New vent</td><td class="r">640.00</td></tr>
<tr><td>Framing</td><td class="r">920.00</td></tr>
<tr><td>Total</td><td class="r">2,740.00</td></tr>
</table>
</div>
<div class="right">
<!--fig--><div class="fig small">
<div class="box" style="left:10px;top:20px">Washer</div>
<div class="box" style="left:150px;top:20px">Stack</div>
<div class="arrow" style="left:118px;top:42px;width:30px"></div>
</div><!--/fig-->
<p class="caption">Figure 2. New laundry location.</p>
<p>This adds four working days. Final completion moves to April 28.</p>
</div>
</div>
<p>Approved by: ____________________ Date: __________</p>
</div>
"""

# Technical documents: numbered clauses, symbols and units, merged headers, footnotes, a formula,
# a schematic with callouts and a title block. The formula is kept out of the truth like a diagram
# label, because models may write it as LaTeX.

SPEC = """
<div class="page tech">
<h1>Section 22 13 16 - Sanitary Waste Piping</h1>
<div class="cols">
<p>1.1 SCOPE. Furnish and install sanitary drain, waste and vent piping inside the building to a
point 5 ft outside the foundation wall.</p>
<p>1.2 STANDARDS. PVC pipe shall conform to ASTM D2665. Solvent cement shall conform to
ASTM D2564.<sup>1</sup></p>
<p>1.3 SLOPE. Horizontal drains 3 in and smaller: 1/4 in per ft minimum. Drains 4 in and larger:
1/8 in per ft minimum, 1/4 in per ft preferred.</p>
<p>1.4 TESTING. Fill the system with water to 10 ft above the highest fitting and hold for 15 min
with no drop in level. Air test alternate: 5 psi ± 0.5 psi for 15 min.</p>
<p>1.5 FLOW. Size drains for the design flow from the formula below, with n = 0.009 for PVC.</p>
<!--fig--><div class="formula">Q = (1.486 / n) A R<sup>2/3</sup> S<sup>1/2</sup></div><!--/fig-->
<p>1.6 TEMPERATURE. Do not install or test PVC below 40 °F. Protect pipe from direct sun when
stored longer than 30 days.</p>
</div>
<table class="tight">
<tr><th rowspan="2">Nominal size</th><th colspan="2">Outside diameter</th><th rowspan="2">Hanger spacing</th></tr>
<tr><th>Ø (in)</th><th>Tolerance (in)</th></tr>
<tr><td>2 in</td><td>2.375</td><td>± 0.006</td><td>4 ft</td></tr>
<tr><td>3 in</td><td>3.500</td><td>± 0.008</td><td>4 ft</td></tr>
<tr><td>4 in</td><td>4.500</td><td>± 0.009</td><td>4 ft</td></tr>
<tr><td>6 in</td><td>6.625</td><td>± 0.011</td><td>4 ft</td></tr>
</table>
<p class="foot"><sup>1</sup> Use primer per ASTM F656 on all joints 4 in and larger.</p>
</div>
"""

DRAWING = """
<div class="page tech">
<h1>P-101 Basement Plumbing Plan</h1>
<!--fig--><div class="fig sheet">
<div class="pipe" style="left:30px;top:90px;width:520px"></div>
<div class="pipe v" style="left:300px;top:90px;height:110px"></div>
<div class="node" style="left:20px;top:78px"></div>
<div class="node" style="left:290px;top:78px"></div>
<div class="node" style="left:540px;top:78px"></div>
<div class="callout" style="left:0px;top:40px">(1) LS-1</div>
<div class="callout" style="left:265px;top:40px">(2) CO-A</div>
<div class="callout" style="left:505px;top:40px">(3) STACK</div>
<div class="callout" style="left:310px;top:185px">(4) FD-1</div>
<div class="dim" style="left:90px;top:100px">38'-0"</div>
<div class="dim" style="left:400px;top:100px">12'-0"</div>
<div class="dim" style="left:120px;top:130px">4" PVC @ 1/4"/FT</div>
</div><!--/fig-->
<h2>General notes</h2>
<p>1. All dimensions are to pipe centerline unless noted.</p>
<p>2. Verify invert of existing stack in field before cutting slab.</p>
<p>3. Provide cleanout cover plates flush with finished floor at CO-A.</p>
<p>4. Prime FD-1 trap before final inspection.</p>
<table class="title">
<tr><td>Project</td><td>92 Linden Ave Renovation</td><td>Sheet</td><td>P-101</td></tr>
<tr><td>Drawn</td><td>M. Hale</td><td>Rev</td><td>B</td></tr>
<tr><td>Date</td><td>03/24/2026</td><td>Scale</td><td>1/4" = 1'-0"</td></tr>
</table>
</div>
"""

DOCS = {"letter": LETTER, "invoice": INVOICE, "form": FORM,
        "columns": COLUMNS, "diagram": DIAGRAM, "sidebyside": SIDEBYSIDE, "mixed": MIXED,
        "spec": SPEC, "drawing": DRAWING}

LAYOUT_CSS = """
.byline { color: #555; font-style: italic; margin-top: 0; }
.cols { column-count: 2; column-gap: 36px; text-align: justify; }
.cols p { margin: 0 0 12px; }
.pull { border-top: 2px solid #333; border-bottom: 2px solid #333; font-size: 19px; font-style: italic; padding: 8px 4px; margin: 10px 0 14px; break-inside: avoid; }
.fig { position: relative; height: 230px; margin: 16px 0 6px; font-family: Arial, sans-serif; font-size: 14px; }
.fig.small { height: 90px; }
.box { position: absolute; border: 2px solid #222; padding: 10px 12px; width: 104px; text-align: center; background: #fafafa; }
.arrow { position: absolute; border-top: 2px solid #222; }
.arrow::after { content: ""; position: absolute; right: -2px; top: -7px; border: 6px solid transparent; border-left: 10px solid #222; }
.varrow { position: absolute; border-left: 2px solid #222; }
.tag { position: absolute; font-size: 12px; color: #333; }
.caption { font-style: italic; font-size: 13px; }
.split { display: flex; gap: 32px; }
.split .left { flex: 1.1; } .split .right { flex: 1; }
table.plain td { border: none; padding: 3px 8px 3px 0; }
.tech { font-family: Arial, sans-serif; font-size: 13px; }
.tech h1 { font-size: 17px; text-transform: uppercase; border-bottom: 2px solid #222; padding-bottom: 4px; }
.tech h2 { font-size: 14px; margin: 14px 0 6px; }
.tech .cols p { margin: 0 0 8px; }
.formula { font-family: 'Times New Roman', serif; font-style: italic; font-size: 17px; text-align: center; margin: 6px 0 10px; break-inside: avoid; }
table.tight td, table.tight th { padding: 3px 6px; font-size: 12.5px; }
.foot { font-size: 11px; border-top: 1px solid #555; padding-top: 4px; }
.sheet { height: 230px; border: 1px solid #222; }
.pipe { position: absolute; border-top: 4px solid #222; }
.pipe.v { border-top: none; border-left: 4px solid #222; }
.node { position: absolute; width: 20px; height: 20px; border: 2px solid #222; border-radius: 50%; background: white; }
.callout { position: absolute; font-size: 12px; font-weight: bold; }
.dim { position: absolute; font-size: 11px; }
table.title { width: 60%; margin-left: 40%; font-size: 11px; }
table.title td { padding: 2px 6px; }
"""


def figure_labels(body: str) -> list[str]:
    figs = re.findall(r"<!--fig-->(.*?)<!--/fig-->", body, flags=re.S)
    return [html.unescape(t).strip() for f in figs for t in re.findall(r">([^<>]+)<", f) if t.strip()]


def ground_truth(body: str) -> str:
    body = re.sub(r"<!--fig-->.*?<!--/fig-->", "", body, flags=re.S)
    text = re.sub(r"<br\s*/?>", "\n", body)
    text = re.sub(r"</(p|div|tr|h1|h2)>", "\n", text)
    text = re.sub(r"</t[dh]>", " ", text)
    text = re.sub(r"<[^>]+>", "", text)
    text = html.unescape(text).replace("\xa0", " ")
    lines = [re.sub(r"[ \t]+", " ", ln).strip() for ln in text.splitlines()]
    return "\n".join(ln for ln in lines if ln) + "\n"


def render(name: str, body: str) -> Path:
    src = HERE / f".{name}.html"
    src.write_text(f"<!doctype html><meta charset=utf-8><style>{PAGE_CSS}{LAYOUT_CSS}</style>{body}")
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
    for name in names:
        body = DOCS[name]
        truth = ground_truth(body)
        labels = figure_labels(body)
        clean = render(name, body)
        for suffix, level in LEVELS.items():
            (HERE / f"{name}{suffix}.txt").write_text(truth)
            if labels:
                (HERE / f"{name}{suffix}.labels.txt").write_text("\n".join(labels) + "\n")
            degrade(clean, HERE / f"{name}{suffix}.png", seed=list(DOCS).index(name) + 1, level=level)
            print("wrote", HERE / f"{name}{suffix}.png")


if __name__ == "__main__":
    main()
