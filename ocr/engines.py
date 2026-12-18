"""OCR engines behind one interface.

Every engine returns a Page: the image size and a list of blocks in reading order.
A block is a title, paragraph or table; tables carry rows of cell strings.
bbox is [x, y, w, h] in image pixels when the engine reports positions, otherwise None.
"""

from __future__ import annotations

import csv
import html
import io
import json
import re
import subprocess
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
APPLE_VISION_BIN = ROOT / "bin" / "apple_vision"


@dataclass
class Block:
    type: str  # "title" | "paragraph" | "table"
    text: str
    bbox: list[float] | None = None
    rows: list[list[str]] | None = None


@dataclass
class Page:
    engine: str
    width: int
    height: int
    blocks: list[Block] = field(default_factory=list)
    seconds: float = 0.0
    raw: str = ""

    def plain_text(self) -> str:
        return "\n".join(b.text for b in self.blocks)

    def to_dict(self) -> dict:
        return asdict(self)


# ---------- Tesseract ----------

def tesseract(path: Path) -> Page:
    with Image.open(path) as im:
        w, h = im.size
    out = subprocess.run(
        ["tesseract", str(path), "-", "--psm", "3", "-l", "eng", "tsv"],
        check=True, capture_output=True, text=True,
    ).stdout
    paras: dict[tuple[int, int], dict] = {}
    for row in csv.DictReader(io.StringIO(out), delimiter="\t", quoting=csv.QUOTE_NONE):
        if row["level"] != "5" or not row["text"].strip():
            continue
        key = (int(row["block_num"]), int(row["par_num"]))
        x, y, bw, bh = (int(row[k]) for k in ("left", "top", "width", "height"))
        p = paras.setdefault(key, {"lines": {}, "box": [x, y, x + bw, y + bh]})
        p["lines"].setdefault(int(row["line_num"]), []).append(row["text"])
        b = p["box"]
        p["box"] = [min(b[0], x), min(b[1], y), max(b[2], x + bw), max(b[3], y + bh)]
    blocks = []
    for p in paras.values():
        text = "\n".join(" ".join(ws) for _, ws in sorted(p["lines"].items()))
        x0, y0, x1, y1 = p["box"]
        blocks.append(Block("paragraph", text, [x0, y0, x1 - x0, y1 - y0]))
    return Page("tesseract", w, h, blocks, raw=out)


# ---------- Apple Vision (macOS 26 RecognizeDocumentsRequest) ----------

def apple_vision(path: Path) -> Page:
    out = subprocess.run([str(APPLE_VISION_BIN), str(path)], check=True, capture_output=True, text=True).stdout
    d = json.loads(out)
    blocks = [Block(b["type"], b["text"], b.get("bbox"), b.get("rows")) for b in d["blocks"]]
    return Page("apple", d["width"], d["height"], blocks, raw=out)


# ---------- Local vision-language OCR models (MLX) ----------

VLM_MODELS = {
    # name: (weights, whole-page prompt, table prompt or None)
    "paddle": ("mlx-community/PaddleOCR-VL-1.8-bf16", "OCR:", "Table Recognition:"),
    "glm": ("mlx-community/GLM-OCR-8bit", "Text Recognition:", "Table Recognition:"),
    "deepseek": ("deepseek-ai/DeepSeek-OCR-2", "<|grounding|>Convert the document to markdown.", None),
    "oxr": ("bxespinozar/OXR-1.0-mlx-bf16", "Recognize the whole page content of the image.",
            "Recognize the table of the image into html format."),
}
_loaded: dict[str, tuple] = {}


def _vlm_generate(name: str, path: Path, prompt: str | None = None) -> str:
    from mlx_vlm import apply_chat_template, generate, load

    repo, page_prompt, _ = VLM_MODELS[name]
    if name not in _loaded:
        _loaded[name] = load(repo)
    model, processor = _loaded[name]
    formatted = apply_chat_template(processor, model.config, prompt or page_prompt, num_images=1)
    result = generate(model, processor, formatted, image=[str(path)], max_tokens=4096, temperature=0.0, verbose=False)
    return result.text


def _otsl_rows(text: str) -> list[list[str]]:
    """PaddleOCR-VL table output: <fcel>text cells, <ecel> empty, <lcel>/<ucel>/<xcel> merged, <nl> row end."""
    rows = []
    for line in text.split("<nl>"):
        cells = re.split(r"<(fcel|ecel|lcel|ucel|xcel)>", line)
        row, kind = [], None
        for piece in cells:
            if piece in ("fcel", "ecel", "lcel", "ucel", "xcel"):
                kind = piece
                continue
            if kind:
                row.append(piece.strip() if kind == "fcel" else "")
                kind = None
        if row:
            rows.append(row)
    return rows


def _cells(line: str) -> list[str]:
    if line.strip().startswith("|"):
        return [c.strip() for c in line.strip().strip("|").split("|")]
    return [c.strip() for c in re.split(r"\t| {3,}", line.strip())]


def _html_table_rows(fragment: str) -> list[list[str]]:
    rows = []
    for tr in re.findall(r"<tr[^>]*>(.*?)</tr>", fragment, flags=re.S | re.I):
        cells = re.findall(r"<t[dh][^>]*>(.*?)</t[dh]>", tr, flags=re.S | re.I)
        rows.append([html.unescape(re.sub(r"<[^>]+>", "", c)).strip() for c in cells])
    return rows


def parse_model_text(text: str) -> list[Block]:
    """Turn a model's markdown-ish output into blocks.

    Handles HTML tables, pipe tables, tab/multi-space aligned tables, # headings
    and blank-line-separated paragraphs. Position tags some models emit are dropped.
    """
    text = re.sub(r"<\|ref\|>.*?<\|/ref\|>", "", text)
    text = re.sub(r"<\|det\|>.*?<\|/det\|>", "", text)
    text = re.sub(r"<\|LOC_\d+\|>", "", text)
    # PaddleOCR-VL writes filled-in form fields as LaTeX: \(\underline{\text{Walt Brennan}}\)
    for _ in range(3):
        text = re.sub(r"\\(?:underline|text|textbf|mathrm)\{([^{}]*)\}", r"\1", text)
    text = re.sub(r"\\\(\s*(.*?)\s*\\\)", r"\1", text)
    blocks: list[Block] = []

    parts = re.split(r"(<table.*?</table>)", text, flags=re.S | re.I)
    for part in parts:
        if part.lower().startswith("<table"):
            rows = _html_table_rows(part)
            if rows:
                blocks.append(Block("table", "\n".join(" ".join(r) for r in rows), rows=rows))
            continue
        lines = part.splitlines()
        i = 0
        while i < len(lines):
            line = lines[i]
            if not line.strip():
                i += 1
                continue
            if len(_cells(line)) >= 3 or line.strip().startswith("|"):
                rows = []
                while i < len(lines) and lines[i].strip() and (len(_cells(lines[i])) >= 2 or lines[i].strip().startswith("|")):
                    cells = _cells(lines[i])
                    if not all(re.fullmatch(r":?-{2,}:?", c) for c in cells if c):
                        rows.append(cells)
                    i += 1
                blocks.append(Block("table", "\n".join(" ".join(r) for r in rows), rows=rows))
                continue
            para = []
            while i < len(lines) and lines[i].strip() and len(_cells(lines[i])) < 3 and not lines[i].strip().startswith("|"):
                para.append(lines[i].strip())
                i += 1
            first = para[0]
            if first.startswith("#"):
                blocks.append(Block("title", first.lstrip("# ").strip()))
                para = para[1:]
            for ln in para:
                # Models put one visual line per text line; keep each as its own paragraph
                # unless it clearly continues the previous sentence.
                ln = re.sub(r"\*\*(.+?)\*\*", r"\1", ln)
                if blocks and blocks[-1].type == "paragraph" and blocks[-1].text and blocks[-1].text[-1] not in ".:!?" and ln[:1].islower():
                    blocks[-1].text += " " + ln
                else:
                    blocks.append(Block("paragraph", ln))
    return blocks


def _read_tables(name: str, path: Path, page: Page) -> None:
    """Re-read each table as a table.

    Whole-page prompts often flatten a table into lines of text. Apple Vision finds the table
    regions; the model then reads each cropped region with its table prompt, and the flattened
    lines are swapped for the table.
    """
    from rapidfuzz import fuzz

    table_prompt = VLM_MODELS[name][2]
    if not table_prompt or not APPLE_VISION_BIN.exists():
        return
    regions = [b for b in apple_vision(path).blocks if b.type == "table" and b.bbox]
    for region in regions:
        x, y, w, h = region.bbox
        pad = 12
        with Image.open(path) as im:
            crop = im.crop((max(0, x - pad), max(0, y - pad), min(im.width, x + w + pad), min(im.height, y + h + pad)))
        crop_path = path.with_name(f".{path.stem}.table.png")
        crop.save(crop_path)
        try:
            raw = _vlm_generate(name, crop_path, table_prompt)
        finally:
            crop_path.unlink(missing_ok=True)
        rows = _otsl_rows(raw) if "<fcel>" in raw or "<ecel>" in raw else _html_table_rows(raw)
        if not rows:
            continue
        table = Block("table", "\n".join(" ".join(r) for r in rows), region.bbox, rows)
        row_texts = [" ".join(r) for r in rows]
        keep, insert_at = [], None
        for b in page.blocks:
            covered = b.type != "title" and any(fuzz.token_set_ratio(b.text, rt) >= 90 for rt in row_texts) or (
                b.type == "table" and fuzz.token_set_ratio(b.text, table.text) >= 80)
            if covered:
                insert_at = len(keep) if insert_at is None else insert_at
            else:
                keep.append(b)
        keep.insert(len(keep) if insert_at is None else insert_at, table)
        page.blocks = keep
        page.raw += "\n\n[table]\n" + raw


def vlm(name: str, path: Path) -> Page:
    with Image.open(path) as im:
        w, h = im.size
    raw = _vlm_generate(name, path)
    page = Page(name, w, h, parse_model_text(raw), raw=raw)
    _read_tables(name, path, page)
    return page


ENGINES = {
    "tesseract": tesseract,
    "apple": apple_vision,
    "paddle": lambda p: vlm("paddle", p),
    "glm": lambda p: vlm("glm", p),
    "deepseek": lambda p: vlm("deepseek", p),
    "oxr": lambda p: vlm("oxr", p),
}


def run(engine: str, path: Path | str) -> Page:
    start = time.perf_counter()
    page = ENGINES[engine](Path(path))
    page.seconds = round(time.perf_counter() - start, 2)
    return page


if __name__ == "__main__":
    import sys

    page = run(sys.argv[1], sys.argv[2])
    print(json.dumps(page.to_dict() | {"raw": page.raw[:2000]}, indent=2))
