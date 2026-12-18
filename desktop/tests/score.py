"""Run from desktop with ../.venv/bin/python tests/score.py after the ignored benchmark."""
import json
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root))
from bench import score

for folder in sorted((root / ".runs/desktop").glob("*/document.json")):
    name = folder.parent.name
    truth = (root / "samples" / f"{name}.txt").read_text()
    doc = json.loads(folder.read_text())
    text = " ".join(u["original"] for u in doc["units"])
    raw, crop, _, _, checker = json.loads((folder.parent / "raw-0.json").read_text())
    print(name, "Paddle", score(truth, text), "GLM", score(truth, checker))
    if crop:
        print("  whole page alone", score(truth, raw))
        for unit in doc["units"]:
            if unit["cell"] is not None:
                print(unit["original"], end=" | ")
        print()
