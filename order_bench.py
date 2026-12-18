"""Score reading order: does each paragraph come out whole, and in the right sequence?

    uv run python order_bench.py [engine ...]          # Python engines, run now
    uv run python order_bench.py --desktop              # the desktop app's saved results (.runs/desktop)

Per sample:
  found     paragraphs/rows located in the output as one piece (fuzzy match >= 90)
  order     share of found pairs that appear in the true order (1.0 = perfect)
  labels    diagram labels found, and how many landed inside a paragraph (splitting it)
"""

import json
import re
import sys
from pathlib import Path

from rapidfuzz import fuzz

ROOT = Path(__file__).parent
SAMPLES = ROOT / "samples"
LAYOUTS = ["columns", "diagram", "sidebyside", "mixed", "spec", "drawing"]
LEVELS = ["", "_rough", "_awful"]


def norm(s: str) -> str:
    s = re.sub(r"<[^>]+>", " ", s)
    s = re.sub(r"[*#|]", " ", s)
    s = re.sub(r"_{2,}", "__", s)  # blank fill-in lines: their length isn't text
    return re.sub(r"\s+", " ", s).strip()


def segments(truth: str) -> list[str]:
    """True paragraphs and table rows, in reading order. Wrapped source lines are rejoined."""
    out: list[str] = []
    for line in truth.splitlines():
        if out and out[-1][-1:] not in '.:!?"' and line[:1].islower():
            out[-1] += " " + line
        else:
            out.append(line)
    return out


def locate(seg: str, text: str) -> tuple[float, int, int]:
    a = fuzz.partial_ratio_alignment(seg, text, score_cutoff=0)
    return a.score, a.dest_start, a.dest_end


def score(name: str, output: str) -> dict:
    text = norm(output)
    segs = segments((SAMPLES / f"{name}.txt").read_text())
    spots = []
    for i, s in enumerate(segs):
        # The sample stylesheet renders the section heading in uppercase.
        if i == 0 and name.startswith(("spec", "drawing")):
            sc, start, end = locate(norm(s).lower(), text.lower())
        else:
            sc, start, end = locate(norm(s), text)
        spots.append((sc >= 90, start, end, s))
    found = [(st, en, s) for ok, st, en, s in spots if ok]
    pairs = concordant = 0
    for i in range(len(found)):
        for j in range(i + 1, len(found)):
            pairs += 1
            concordant += found[i][0] < found[j][0]
    result = {
        "found": f"{len(found)}/{len(segs)}",
        "order": round(concordant / pairs, 3) if pairs else None,
        "missing": [s[:50] for ok, _, _, s in spots if not ok],
    }
    for kind in ("labels", "furniture"):
        extra_file = SAMPLES / f"{name}.{kind}.txt"
        if not extra_file.exists():
            continue
        items = extra_file.read_text().split("\n")[:-1]
        if kind == "labels" and name.startswith("spec"):
            # The generator splits the formula at each superscript. Match it as one label.
            items = [" ".join(items)]
            expression = re.compile(r"Q\s*=\s*\(?\s*1\.486\s*/\s*n\s*\)?\s*A\s*R\s*(?:2/3|²⁄³|⅔)\s*S\s*(?:1/2|¹⁄²|½)")
        else:
            expression = None
        hits = inside = 0
        for item in items:
            for m in re.finditer(expression or re.escape(item), text):
                hits += 1
                inside += any(st < m.start() < en - len(m[0]) for st, en, _ in found)
        result[kind] = f"{hits} of {len(items)} kept, {inside} inside a paragraph"
    header_rows = [s for s in segs if s.startswith("Step Work When")]
    if header_rows:
        result["table header"] = f"appears {text.count('Step Work When')}x (once is right)"
    return result


def report(engine: str, name: str, output: str) -> None:
    r = score(name, output)
    extra = "".join(f"  {k} {r[k]}" for k in ("labels", "furniture", "table header") if k in r)
    print(f"{engine:10} {name:18} found {r['found']:6} order {r['order']}{extra}")
    for m in r["missing"]:
        print(f"{'':30}not whole: {m}…")


def page_images(name: str, work: Path) -> list[Path]:
    """A sample's page images: the PNG itself, or each page of its scanned PDF."""
    if (SAMPLES / f"{name}.png").exists():
        return [SAMPLES / f"{name}.png"]
    import subprocess

    prefix = work / f".{name}-page"
    subprocess.run(["pdftoppm", "-r", "200", "-png", str(SAMPLES / f"{name}.pdf"), str(prefix)], check=True)
    return sorted(work.glob(f".{name}-page-*.png"))


def main() -> None:
    names = [f"{n}{lvl}" for n in LAYOUTS for lvl in LEVELS] + ["multipage"]
    if sys.argv[1:] == ["--desktop"]:
        for name in names:
            doc = ROOT / ".runs" / "desktop" / name / "document.json"
            if doc.exists():
                units = json.loads(doc.read_text())["units"]
                report("desktop", name, "\n".join(u["original"] for u in units))
        return
    sys.path.insert(0, str(ROOT))
    from ocr.engines import run

    out_dir = ROOT / ".runs" / "order"
    for engine in sys.argv[1:] or ["tesseract", "apple", "paddle"]:
        (out_dir / engine).mkdir(parents=True, exist_ok=True)
        for name in names:
            text = "\n".join(run(engine, img).plain_text() for img in page_images(name, out_dir))
            (out_dir / engine / f"{name}.txt").write_text(text)
            report(engine, name, text)


if __name__ == "__main__":
    main()
