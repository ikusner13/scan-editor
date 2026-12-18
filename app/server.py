"""Scan editor: upload a scan, OCR it, edit and annotate it, export a PDF.

    uv run uvicorn app.server:app --port 8765

Documents live in data/<id>/: the page images, ocr.json (what the OCR read, never changed
afterwards) and state.json (the current text, annotations and the edit log).
"""

from __future__ import annotations

import difflib
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import uuid
from datetime import datetime, timezone
from pathlib import Path

from fastapi import FastAPI, File, Form, HTTPException, UploadFile
from fastapi.responses import FileResponse, Response
from fastapi.staticfiles import StaticFiles
from rapidfuzz import fuzz

ROOT = Path(__file__).resolve().parent.parent
# Documents may be sensitive: never let the model library reach the network from the app.
# Models are fetched once beforehand with `hf download` (see README).
os.environ["HF_HUB_OFFLINE"] = "1"
sys.path.insert(0, str(ROOT))
from ocr.engines import ENGINES, Block, run  # noqa: E402

DATA = ROOT / "data"
DATA.mkdir(exist_ok=True)
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"

app = FastAPI()
app.mount("/static", StaticFiles(directory=Path(__file__).parent / "static"), name="static")


@app.get("/")
def index() -> FileResponse:
    return FileResponse(Path(__file__).parent / "static" / "index.html")


@app.get("/api/engines")
def engines() -> list[str]:
    return list(ENGINES)


def _doc_dir(doc_id: str) -> Path:
    if not re.fullmatch(r"[a-f0-9]{12}", doc_id):
        raise HTTPException(404)
    d = DATA / doc_id
    if not d.is_dir():
        raise HTTPException(404)
    return d


# ---------- OCR ----------

TOKEN = re.compile(r"\S+")


def _units(page_blocks: list[Block], page_no: int) -> list[dict]:
    """Flatten a page into editable units: one per paragraph/title, one per table cell."""
    units = []
    for bi, b in enumerate(page_blocks):
        if b.type == "table" and b.rows:
            for ri, row in enumerate(b.rows):
                for ci, cell in enumerate(row):
                    units.append({"id": f"p{page_no}b{bi}r{ri}c{ci}", "text": cell})
        else:
            units.append({"id": f"p{page_no}b{bi}", "text": b.text})
    return units


def _doubts(primary: list[dict], checker_text: str) -> dict[str, list[dict]]:
    """Mark words where a second OCR engine read something different.

    Returns {unit_id: [{"word": index of the word in the unit, "alt": what the checker read}]}.
    A word only the checker saw is pinned to the neighbouring word of the primary text.
    """
    tokens = [(u["id"], i, m.group()) for u in primary for i, m in enumerate(TOKEN.finditer(u["text"]))]
    a = [t[2].strip(".,:;") for t in tokens]
    b_raw = TOKEN.findall(checker_text)
    b = [w.strip(".,:;") for w in b_raw]
    out: dict[str, list[dict]] = {}
    sm = difflib.SequenceMatcher(None, a, b, autojunk=False)
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        if op == "equal":
            continue
        alt = " ".join(b_raw[j1:j2]) or "(nothing)"
        span = range(i1, i2) if i2 > i1 else [min(i1, len(tokens) - 1)]
        if len(span) > 12 or (j2 - j1) > 12:  # a reading-order difference, not a misread
            continue
        for k in span:
            if 0 <= k < len(tokens):
                uid, wi, _ = tokens[k]
                note = f"read it as “{alt}”" if i2 > i1 else f"also saw “{alt}” next to this word"
                out.setdefault(uid, []).append({"word": wi, "alt": note})
    return out


def _initial_html(text: str, doubts: list[dict]) -> str:
    """The unit's starting HTML: its text, with words the checker disagreed on wrapped for review."""
    alts: dict[int, list[str]] = {}
    for dt in doubts:
        alts.setdefault(dt["word"], []).append(dt["alt"])
    out, last = [], 0
    for i, m in enumerate(TOKEN.finditer(text)):
        out.append(html.escape(text[last:m.start()]))
        word = html.escape(m.group())
        if i in alts:
            alt = html.escape(" / ".join(alts[i]), quote=True)
            out.append(f'<span class="doubt" data-alt="{alt}" data-word="{word}">{word}</span>')
        else:
            out.append(word)
        last = m.end()
    out.append(html.escape(text[last:]))
    return "".join(out)


def _attach_boxes(blocks: list[Block], located: list[Block]) -> None:
    """Borrow positions from an engine that reports them, matching blocks by text."""
    for b in blocks:
        if b.bbox:
            continue
        best, score = None, 0.0
        for c in located:
            if c.bbox and (c.type == "table") == (b.type == "table"):
                s = fuzz.partial_ratio(b.text, c.text) if len(b.text) >= 4 else (100.0 if b.text == c.text else 0.0)
                if s > score:
                    best, score = c, s
        if best and score >= 80:
            b.bbox = best.bbox
            if best.type == "title" and b.type == "paragraph":
                b.type = "title"


def _page_images(src: Path, out: Path) -> list[Path]:
    if src.suffix.lower() == ".pdf":
        subprocess.run(["pdftoppm", "-r", "200", "-png", str(src), str(out / "page")], check=True, capture_output=True)
        return sorted(out.glob("page-*.png"))
    from PIL import Image, ImageOps

    target = out / "page-1.png"
    with Image.open(src) as im:
        ImageOps.exif_transpose(im).convert("RGB").save(target)
    return [target]


@app.post("/api/docs")
async def create_doc(file: UploadFile = File(...), engine: str = Form("paddle"), checker: str = Form("apple")) -> dict:
    if engine not in ENGINES or (checker and checker not in ENGINES):
        raise HTTPException(400, "unknown engine")
    doc_id = uuid.uuid4().hex[:12]
    d = DATA / doc_id
    d.mkdir()
    src = d / f"upload{Path(file.filename or 'scan.png').suffix.lower() or '.png'}"
    with src.open("wb") as f:
        shutil.copyfileobj(file.file, f)
    try:
        images = _page_images(src, d)
    except Exception as e:  # unreadable upload
        shutil.rmtree(d)
        raise HTTPException(400, f"could not read the file: {e}") from e

    pages, units, doubts = [], [], {}
    for n, img in enumerate(images, start=1):
        page = run(engine, img)
        located = page.blocks
        check = None
        if checker and checker != engine:
            check = run(checker, img)
            if check.blocks and check.blocks[0].bbox:
                located = check.blocks
        _attach_boxes(page.blocks, located)
        page_units = _units(page.blocks, n)
        if check:
            doubts.update(_doubts(page_units, check.plain_text()))
        units += page_units
        pages.append({
            "image": img.name, "width": page.width, "height": page.height,
            "seconds": page.seconds, "check_seconds": check.seconds if check else None,
            "blocks": [{"type": b.type, "bbox": b.bbox,
                        "rows": len(b.rows) if b.rows else None,
                        "cols": max(len(r) for r in b.rows) if b.rows else None} for b in page.blocks],
        })

    ocr = {
        "id": doc_id, "name": file.filename, "engine": engine, "checker": checker or None,
        "created": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "pages": pages, "units": units, "doubts": doubts,
    }
    (d / "ocr.json").write_text(json.dumps(ocr, indent=2))
    state = {"units": {u["id"]: {"html": _initial_html(u["text"], doubts.get(u["id"], []))} for u in units},
             "notes": [], "log": []}
    (d / "state.json").write_text(json.dumps(state, indent=2))
    return {"ocr": ocr, "state": state}


@app.get("/api/docs")
def list_docs() -> list[dict]:
    docs = []
    for p in sorted(DATA.glob("*/ocr.json"), key=lambda p: p.stat().st_mtime, reverse=True):
        o = json.loads(p.read_text())
        docs.append({"id": o["id"], "name": o["name"], "created": o["created"], "engine": o["engine"]})
    return docs


@app.get("/api/docs/{doc_id}")
def get_doc(doc_id: str) -> dict:
    d = _doc_dir(doc_id)
    return {"ocr": json.loads((d / "ocr.json").read_text()), "state": json.loads((d / "state.json").read_text())}


@app.put("/api/docs/{doc_id}")
async def save_doc(doc_id: str, state: dict) -> dict:
    d = _doc_dir(doc_id)
    (d / "state.json").write_text(json.dumps(state, indent=2))
    return {"ok": True}


@app.get("/api/docs/{doc_id}/image/{name}")
def page_image(doc_id: str, name: str) -> FileResponse:
    d = _doc_dir(doc_id)
    if not re.fullmatch(r"page-\d+\.png", name):
        raise HTTPException(404)
    return FileResponse(d / name)


# ---------- PDF export ----------

@app.post("/api/docs/{doc_id}/pdf")
def export_pdf(doc_id: str, body: dict) -> Response:
    """The browser sends the finished HTML for the chosen view; Chrome prints it.

    A plain def, so FastAPI runs it on a worker thread: the page can link the scan images
    on this server, and the event loop must stay free to serve them while Chrome prints.
    """
    _doc_dir(doc_id)
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp) / "doc.html"
        out = Path(tmp) / "doc.pdf"
        src.write_text(body["html"])
        subprocess.run(
            [CHROME, "--headless=new", "--disable-gpu", "--no-pdf-header-footer",
             f"--user-data-dir={Path(tmp) / 'profile'}", f"--print-to-pdf={out}", src.as_uri()],
            check=True, capture_output=True, timeout=60,
        )
        pdf = out.read_bytes()
    name = re.sub(r"[^\w.-]+", "_", body.get("filename") or "document.pdf")
    return Response(pdf, media_type="application/pdf", headers={"Content-Disposition": f'attachment; filename="{name}"'})
