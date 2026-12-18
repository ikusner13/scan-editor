"""A three-page scanned PDF where content runs across page breaks.

Writes samples/multipage.pdf (image-only, like a scanner makes), samples/multipage.txt (body text
in reading order) and samples/multipage.furniture.txt (running header and page footers, which
belong to no paragraph). The paragraph after the table and the table itself cross page breaks.
"""

import subprocess
import tempfile
from pathlib import Path

from PIL import Image

from make_samples import CHROME, HERE, LEVELS, PAGE_CSS, degrade, ground_truth

HEADER = "Linden Avenue Renovation - Scope of Work"

ROWS = [
    ("1", "Protect floors and stairs with board", "Day 1"),
    ("2", "Remove basement plaster", "Day 1"),
    ("3", "Cut and remove damaged slab", "Day 2"),
    ("4", "Remove cast iron drain line", "Day 2"),
    ("5", "Haul debris to transfer station", "Day 3"),
    ("6", "Trench for new drain line", "Day 3"),
    ("7", "Lay 4-inch PVC at 1/4 in per ft", "Day 4"),
    ("8", "Install cleanout A under stairs", "Day 4"),
    ("9", "Install cleanout B at laundry", "Day 4"),
    ("10", "Install cleanout C at stack", "Day 5"),
    ("11", "Pressure test drain line", "Day 5"),
    ("12", "Plumbing rough inspection", "Day 6"),
    ("13", "Backfill trench with gravel", "Day 6"),
    ("14", "Place vapor barrier", "Day 7"),
    ("15", "Pour slab patch", "Day 7"),
    ("16", "Cure slab, keep damp", "Days 8 to 10"),
    ("17", "Prime floor drain trap", "Day 11"),
    ("18", "Install cleanout cover plates", "Day 11"),
    ("19", "Seal slab", "Day 12"),
    ("20", "Paint basement walls", "Day 13"),
    ("21", "Final plumbing inspection", "Day 14"),
    ("22", "Clean up and walkthrough", "Day 14"),
]

BODY = (
    '<div class="doc">'
    "<h1>Scope of Work</h1>"
    "<p>This scope covers the basement drain replacement at 92 Linden Avenue for Ortega Properties. "
    "It lists the work in the order it will be done, the inspections that must pass before the next "
    "step, and what the owner needs to provide. Any work not listed here is excluded and would need "
    "a written change order before it starts.</p>"
    "<p>The crew works weekdays from 7:30 to 4:00. Water will be off during the tie-in on Day 4 "
    "between 8:00 and 11:00. Dust barriers stay up until the slab is sealed, and the stair door "
    "stays closed during demolition so dust does not reach the first floor.</p>"
    "<h2>Sequence</h2>"
    '<table><thead><tr><th>Step</th><th>Work</th><th>When</th></tr></thead><tbody>'
    + "".join(f"<tr><td>{a}</td><td>{b}</td><td>{c}</td></tr>" for a, b, c in ROWS)
    + "</tbody></table>"
    "<h2>Owner responsibilities</h2>"
    "<p>The owner clears the basement of stored items before Day 1, keeps pets out of the work area, "
    "and provides access to the water shutoff and the electrical panel. The owner also chooses the "
    "wall paint color by Day 10 so it can be ordered in time. If the basement is not clear on Day 1, "
    "the start moves to the next open slot in the schedule, which may be two weeks later.</p>"
    "<p>Payment is due in three parts: one third at signing, one third when the plumbing rough "
    "inspection passes, and the rest after the final walkthrough. Retainage is not held on this job.</p>"
    "<h2>Warranty</h2>"
    "<p>All labor is warranted for one year from the final walkthrough. Materials carry the maker's "
    "warranty, which for the PVC pipe and fittings is the life of the building when installed to code. "
    "The warranty does not cover damage from roots, from items flushed that should not be, or from "
    "changes made by others after we finish. If a problem comes up, call the office and we will come "
    "out within two working days to look at it. If the cause is our work, the repair is free, including "
    "any concrete or finish work needed to reach the pipe. If the cause is something else, we will tell "
    "you what we found and give you a price before doing anything. Keep this page with your house papers "
    "so whoever owns the house next knows the history of the drain and who to call about it.</p>"
    "<p>Accepted by owner: ____________________ Date: __________</p>"
    "</div>"
)

PRINT_CSS = f"""
@page {{ size: Letter; margin: 0.9in 0.9in 0.9in 0.9in;
  @top-right {{ content: "{HEADER}"; font: italic 10px 'Times New Roman', serif; color: #444; }}
  @bottom-center {{ content: "Page " counter(page) " of " counter(pages); font: 10px 'Times New Roman', serif; }} }}
body {{ font: 15.5px/1.6 'Times New Roman', serif; }}
h2 {{ font-size: 16px; margin: 18px 0 6px; }}
p {{ margin: 0 0 10px; text-align: justify; }}
td, th {{ padding: 9px 8px; }}
"""


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        src = tmp / "doc.html"
        src.write_text(f"<!doctype html><meta charset=utf-8><style>{PAGE_CSS}{PRINT_CSS}</style>{BODY}")
        clean_pdf = tmp / "clean.pdf"
        subprocess.run([CHROME, "--headless=new", "--disable-gpu", "--no-pdf-header-footer",
                        f"--user-data-dir={tmp / 'profile'}", f"--print-to-pdf={clean_pdf}", src.as_uri()],
                       check=True, capture_output=True)
        subprocess.run(["pdftoppm", "-r", "250", "-png", str(clean_pdf), str(tmp / "page")], check=True)
        pages = sorted(tmp.glob("page-*.png"))
        scans = []
        for i, page in enumerate(pages):
            out = tmp / f"scan-{i}.png"
            degrade(page, out, seed=100 + i, level=LEVELS["_rough"])
            scans.append(Image.open(out).convert("L"))
        scans[0].save(HERE / "multipage.pdf", save_all=True, append_images=scans[1:], resolution=150)
    (HERE / "multipage.txt").write_text(ground_truth(BODY))
    footers = [f"Page {n} of {len(pages)}" for n in range(1, len(pages) + 1)]
    (HERE / "multipage.furniture.txt").write_text("\n".join([HEADER, *footers]) + "\n")
    print("wrote", HERE / "multipage.pdf", f"({len(pages)} pages)")


if __name__ == "__main__":
    main()
