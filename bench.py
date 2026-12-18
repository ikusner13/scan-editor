"""Score each OCR engine against the known text of the sample scans.

    uv run python bench.py [engine ...]

Writes .runs/bench/<engine>/<sample>.json and prints a table.
Scores:
  CER      character error rate over whitespace-collapsed text (lower is better; reading-order sensitive)
  words    share of true words found in the output, any order
  numbers  share of true numbers (amounts, dates, phone, permit no.) found exactly; one wrong digit counts as a miss
"""

import json
import re
import sys
from collections import Counter
from pathlib import Path

from rapidfuzz.distance import Levenshtein

sys.path.insert(0, str(Path(__file__).parent))
from ocr.engines import ENGINES, run  # noqa: E402

ROOT = Path(__file__).parent
SAMPLES = sorted(p.stem for p in (ROOT / "samples").glob("*.png") if not p.name.startswith("."))
OUT = ROOT / ".runs" / "bench"


def norm(s: str) -> str:
    s = s.replace("’", "'").replace("“", '"').replace("”", '"').replace("—", "-").replace("–", "-")
    s = re.sub(r"<[^>]+>", " ", s)
    s = re.sub(r"[*#|]", " ", s)
    return re.sub(r"\s+", " ", s).strip()


def recall(truth: list[str], got: list[str]) -> float:
    t, g = Counter(truth), Counter(got)
    return sum(min(n, g[w]) for w, n in t.items()) / max(1, sum(t.values()))


def score(truth: str, got: str) -> dict:
    t, g = norm(truth), norm(got)
    words = lambda s: re.findall(r"[A-Za-z0-9][A-Za-z0-9.,'/()%$-]*[A-Za-z0-9%)]|[A-Za-z0-9]", s)
    nums = lambda s: re.findall(r"\$?\(?\d[\d,./()-]*\d|\d", s)
    return {
        "cer": round(Levenshtein.normalized_distance(t, g), 4),
        "words": round(recall(words(t), words(g)), 4),
        "numbers": round(recall(nums(t), nums(g)), 4),
    }


def main() -> None:
    engines = sys.argv[1:] or list(ENGINES)
    results = {}
    for engine in engines:
        (OUT / engine).mkdir(parents=True, exist_ok=True)
        for sample in SAMPLES:
            page = run(engine, ROOT / "samples" / f"{sample}.png")
            truth = (ROOT / "samples" / f"{sample}.txt").read_text()
            s = score(truth, page.plain_text()) | {"seconds": page.seconds}
            (OUT / engine / f"{sample}.json").write_text(json.dumps(page.to_dict() | {"score": s}, indent=2))
            results[(engine, sample)] = s
            print(f"{engine:10} {sample:15} cer={s['cer']:.3f} words={s['words']:.3f} numbers={s['numbers']:.3f} {s['seconds']:.1f}s", flush=True)


if __name__ == "__main__":
    main()
