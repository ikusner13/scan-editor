"""Compare visible PDF pages at a common DPI, masking only specified edits."""

import argparse
import json
import subprocess
import tempfile
from itertools import zip_longest
from pathlib import Path

import numpy as np
from PIL import Image


def render(pdf, prefix, dpi):
    subprocess.run(["pdftoppm", "-r", str(dpi), "-png", str(pdf.resolve()), str(prefix)], check=True)
    pages = sorted(prefix.parent.glob(prefix.name + "-*.png"), key=lambda p: int(p.stem.split("-")[-1]))
    if not pages:
        raise ValueError(f"No pages rendered for {pdf}")
    return pages


def pixels(path):
    if path is None:
        return np.empty((0, 0, 3), dtype=np.uint8)
    with Image.open(path) as image:
        return np.asarray(image.convert("RGB"))


def compare(a, b, boxes, dest):
    h, w = a.shape[:2]
    y, x = b.shape[:2]
    rows, cols = min(h, y), min(w, x)
    outside = np.ones((rows, cols), dtype=bool)
    for left, top, right, bottom in boxes:
        if not (0 <= left < right <= cols and 0 <= top < bottom <= rows):
            raise ValueError(f"Box outside shared page area on {dest.name}")
        outside[top:bottom, left:right] = False

    # The same renderer and resolution allow exact comparison, including a one-level change.
    changed = np.any(a[:rows, :cols] != b[:rows, :cols], axis=2) & outside
    geometry = h * w + y * x - 2 * rows * cols
    diff = np.zeros((max(h, y), max(w, x), 3), dtype=np.uint8)
    diff[:h, :w] = (0, 128, 255)
    diff[:y, :x] = (255, 180, 0)
    diff[:rows, :cols] = 0
    diff[:rows, :cols][changed] = (255, 0, 0)
    Image.fromarray(diff).save(dest)
    return {
        "input_px": [w, h],
        "output_px": [x, y],
        "compared": int(outside.sum()) + geometry,
        "masked": int((~outside).sum()),
        "geometry": geometry,
        "changed": int(changed.sum()) + geometry,
        "diff": dest.name,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("original", type=Path)
    parser.add_argument("export", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--dpi", type=int, default=200, help="Match desktop import at 200 dpi by default")
    parser.add_argument("--boxes", type=Path, help="JSON list of [page, left, top, right, bottom] in pixels")
    args = parser.parse_args()
    if args.dpi <= 0:
        parser.error("DPI must be positive")
    boxes = json.loads(args.boxes.read_text()) if args.boxes else []
    if not isinstance(boxes, list) or any(
        not isinstance(b, list) or len(b) != 5 or not all(type(v) is int for v in b) for b in boxes
    ):
        parser.error("Expected a list of five-integer boxes")
    args.out.mkdir(parents=True, exist_ok=True)
    pages = []
    with tempfile.TemporaryDirectory() as temp:
        before = render(args.original, Path(temp) / "before", args.dpi)
        after = render(args.export, Path(temp) / "after", args.dpi)
        if any(not 1 <= b[0] <= min(len(before), len(after)) for b in boxes):
            parser.error("Expected edit on a missing page")
        for i, (a, b) in enumerate(zip_longest(before, after), 1):
            edits = [box[1:] for box in boxes if box[0] == i]
            result = compare(pixels(a), pixels(b), edits, args.out / f"diff-{i}.png")
            pages.append(dict(page=i, **result))
    totals = {key: sum(p[key] for p in pages) for key in ("changed", "compared", "masked", "geometry")}
    summary = dict(dpi=args.dpi, input_pages=len(before), output_pages=len(after), **totals, pages=pages)
    report = json.dumps(summary, indent=2)
    (args.out / "summary.json").write_text(report + "\n")
    print(report)
    return int(totals["changed"] != 0)


if __name__ == "__main__":
    raise SystemExit(main())
