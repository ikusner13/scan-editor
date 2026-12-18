"""Check the typewriter and PDFium fixtures saved by SCAN_EDITOR_PDF_FIXTURES.

Run with the same Pillow, NumPy and Poppler installation as pdf_diff.py.
All measurement boxes come from the fixture layout, independent of export.
"""

import argparse
import json
import subprocess
from pathlib import Path

import numpy as np
from PIL import Image

from pdf_diff import compare, pixels, render


def spans(row):
    return np.where(np.diff(np.r_[False, row, False]))[0].reshape(-1, 2)


def measurements(page, box, word):
    x, y, r, b = box
    gray = page[y:b, x:r].mean(axis=2)
    # Blank strips above and below the type in the fixture line box.
    paper = np.r_[gray[:2], gray[-2:]]
    mask = gray < paper.mean() / 2
    rows, _ = np.where(mask)
    columns = spans(mask.any(axis=0))
    xheights = []
    if word.isalpha():
        for (left, right), c in zip(columns, word, strict=True):
            if c in "acemnosruvwxyz":
                ink = np.where(mask[:, left:right])[0]
                xheights.append(int(np.ptp(ink)) + 1)
    # Median horizontal intercept through the ink, excluding blank runs.
    strokes = [end - start for row in mask for start, end in spans(row)]
    return dict(height=int(np.ptp(rows)) + 1,
                xheight=float(np.median(xheights)) if xheights else None,
                stroke=float(np.median(strokes)), darkness=float(255 - np.median(gray[mask])),
                baseline=int(rows.max()) + y, paper=float(paper.mean()),
                noise=float(paper.std()))


def evaluate(before, after, target, controls):
    values = measurements(after, *target)
    refs = [measurements(before, *control) for control in controls]
    report = {}
    for key, val in values.items():
        if val is None:
            continue
        samples = [r[key] for r in refs if r[key] is not None]
        # No fixed tolerance. Compare with the full observed range of
        # unedited peers, expressing baseline relative to their median.
        zero = float(np.median(samples)) if key == "baseline" else 0
        report[key] = [val - zero, min(samples) - zero, max(samples) - zero]
    return report


def scan_cases():
    # Source Courier at 400 dpi, 40 px pitch, first baseline at 140.
    lines = ["160 460 800 500 650 060 950 780 300",
             "hold wall tall mill hall ball fill will",
             "read held test red    road tool reed line"]
    for line, baseline, new in zip(lines, (140, 320, 500), ("600", "halt", "reed")):
        def region(word):
            left = 135 + 40 * line.index(word)
            size = max(len(word), len(new)) if word == line.split()[3] else len(word)
            return left - 2, baseline - 52, left + size * 40 + 2, baseline + 10
        words = line.split()
        old = words.pop(3)
        yield old, new, region(old), [(region(w), w) for w in words]


def missing_cases():
    old, _, box, controls = next(scan_cases())
    yield old, "200", box, controls


def table_cases():
    # The 7 pt Helvetica row in datasheet.pdf. Group peers by paper tone.
    def box(x):
        return round(x * 400 / 72), 1658, round((x + 21.406) * 400 / 72), 1701

    for old, new, x, peers in [
        ("0.0025", "0.0030", 437.6, [460.775, 483.95, 507.125, 530.3, 553.475, 576.65]),
        ("0.0004", "0.0009", 623, [646.175, 669.35, 692.525, 715.7, 738.875]),
    ]:
        yield old, new, box(x), [(box(p), "0") for p in peers]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    failed = False
    for group, cases in [("scan", scan_cases), ("table", table_cases), ("missing", missing_cases)]:
        root = args.root / f"seamless-{group}"
        src, dest = root / "in.pdf", root / "out.pdf"
        before, after = [pixels(render(pdf, pdf.with_suffix(""), 400)[0]) for pdf in (src, dest)]
        boxes = [box for _, _, box, _ in cases()]
        (root / "boxes.json").write_text(json.dumps([[1, *b] for b in boxes]))
        diff = compare(before, after, boxes, root / "diff.png")
        print(group, diff)
        failed |= diff["changed"] != 0
        text = subprocess.check_output(["pdftotext", str(dest), "-"], text=True)
        results = {}
        for old, new, box, controls in cases():
            x, y, r, b = box
            report = evaluate(before, after, (box, new), controls)
            print(old, new, report)
            results[old] = report
            failed |= new not in text or not np.any(before[y:b, x:r] != after[y:b, x:r])
            failed |= any(not low <= value <= high for value, low, high in report.values())
            # One word of context on each side, at the source pixel scale.
            margin = r - x
            crops = [im[y:b, x-margin:r+margin] for im in (before, after)]
            separator = np.full((b-y, 1, 3), 128, dtype=np.uint8)
            Image.fromarray(np.hstack([crops[0], separator, crops[1]])).save(root / f"{old}.png")
        (root / "metrics.json").write_text(json.dumps(dict(diff=diff, edits=results), indent=2))
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
