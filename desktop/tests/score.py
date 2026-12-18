"""Run from desktop with ../.venv/bin/python tests/score.py after the ignored benchmark."""
import json
import re
from xml.etree import ElementTree
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root))
from bench import score

sample_source = (root / "samples/make_samples.py").read_text()
table = ElementTree.fromstring(re.search(r"<table>.*?</table>", sample_source, re.S)[0])
expected = {(r, c): cell.text for r, row in enumerate(table) for c, cell in enumerate(row)}

for folder in sorted((root / ".runs/desktop").glob("*/document.json")):
    name = folder.parent.name
    truth = (root / "samples" / f"{name}.txt").read_text()
    doc = json.loads(folder.read_text())
    text = " ".join(u["original"] for u in doc["units"])
    readings = json.loads((folder.parent / "paddle.json").read_text())
    raw = readings[0][1]
    crop = name.startswith("invoice") and len(readings) == 2
    if doc.get("quick_read"):
        print(name, "Paddle", score(truth, text))
    else:
        checker = (folder.parent / "checker.txt").read_text()
        print(name, "Paddle", score(truth, text), "GLM", score(truth, checker))
    if crop:
        print("  whole page alone", score(truth, raw))
        cells = {tuple(u["cell"]): u["original"] for u in doc["units"] if u["cell"] is not None}
        matches = sum(cells.get(key) == value for key, value in expected.items())
        print(f"  {matches}/{len(expected)} invoice cells correct, {len(cells)} detected")
        for line in truth.splitlines():
            if line.startswith(("Subtotal", "Sales tax", "Total due")):
                assert text.count(line) == 1, (name, line)
