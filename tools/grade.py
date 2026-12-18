"""Grade fresh desktop benchmark documents against independent JSON or sample text."""

import argparse
import json
import re
import sys
from collections import Counter, defaultdict
from difflib import SequenceMatcher
from itertools import combinations, groupby
from pathlib import Path

from rapidfuzz import fuzz

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import bench
import order_bench

FURNITURE = {"header", "header_image", "footer", "footer_image", "number"}
# bench.score treats a leading decimal point as punctuation. Preserve it and units here.
NUMBER = re.compile(r"[-+−]?(?:\d+(?:[.,/-]\d+)*|\.\d+)(?:°[CF]?|%)?|[⁰¹²³⁴⁵⁶⁷⁸⁹]+")
DIGITS = str.maketrans("⁰¹²³⁴⁵⁶⁷⁸⁹", "0123456789")


def numbers(text):
    return [re.sub(r"^([+−-]?)\.", r"\g<1>0.", n.translate(DIGITS)) for n in NUMBER.findall(text)]


def clean(text):
    return " ".join(text.split())


def read_truth(path):
    if path.suffix == ".json":
        return json.loads(path.read_text())

    body = order_bench.segments(path.read_text())
    if path.stem.startswith(("drawing", "spec")):
        body[0] = body[0].upper()  # make_samples.py uses CSS text-transform.
    if path.stem.startswith("spec"):
        # ground_truth strips the two <sup> tags on the footnote reference and marker.
        body = [s.replace("D2564.1", "D2564.¹") for s in body]
        body[-1] = re.sub("^1 ", "¹ ", body[-1])
    labels = path.with_suffix(".labels.txt")
    diagrams = []
    if labels.exists():
        items = labels.read_text().splitlines()
        if path.stem.startswith("spec"):
            # The generator writes the exponents as separate lines.
            base, first, variable, second = items
            superscript = str.maketrans("0123456789/", "⁰¹²³⁴⁵⁶⁷⁸⁹⁄")
            items = [base + first.translate(superscript) + " " + variable + second.translate(superscript)]
        diagrams.append({"page": 1, "labels": items})
    furniture = []
    extra = path.with_suffix(".furniture.txt")
    if extra.exists():
        header, *footers = extra.read_text().splitlines()
        for page, footer in enumerate(footers, 1):
            furniture.extend(
                [
                    {"page": page, "kind": "header", "text": header},
                    {"page": page, "kind": "footer", "text": footer},
                ]
            )
    return {"body": body, "diagrams": diagrams, "furniture": furniture}


def order(segments, blocks):
    text = order_bench.norm(" ".join(blocks))
    positions = []
    whole = 0
    available = [order_bench.norm(block) for block in blocks if block]
    for segment in segments:
        target = order_bench.norm(segment)
        if not target or not text:
            continue
        score, start, end = order_bench.locate(target, text)
        # Use order_bench’s 90 cutoff and require coverage of the target too.
        if score >= 90 and fuzz.ratio(target, text[start:end]) >= 90:
            positions.append(start)
            text = text[:start] + "\0" * (end - start) + text[end:]
            if available:
                best = max(available, key=lambda block: fuzz.ratio(target, block))
                if fuzz.ratio(target, best) >= 90:
                    whole += 1
                    available.remove(best)
    pairs = len(positions) * (len(positions) - 1) // 2
    return {
        "found": len(positions),
        "total": len(segments),
        "whole": whole,
        "correct_pairs": sum(a < b for a, b in combinations(positions, 2)),
        "pairs": pairs,
    }


def phrase(item):
    return re.compile(r"(?<!\S)" + re.escape(clean(item)) + r"(?!\S)")


def label_text(text, formula=False):
    if formula:
        return "".join(text.split())
    return re.sub(r"\s*/\s*", "/", clean(text))


def token(text):
    word = re.sub(r"_{2,}", "__", label_text(text))
    # Ignore the punctuation the checker itself trims, but preserve decimal points.
    word = word.rstrip(".,:;") or word
    return re.sub(r"^0\.(?=\d)", ".", word)


def spans(text, formula=False):
    if formula:
        if text.strip():
            yield re.fullmatch(r"(?s).+", text), "".join(text.split())
        return
    for match in re.finditer(r"\[\s*\]|\S+(?:\s+/\s+\S+)*", text):
        # Keep a raised note separate even when printed against the number.
        for word in re.split(r"(?<=\d)(?=⁽)", match[0]):
            yield match, token(word.replace("[ ]", "[]"))


def checker(expected, units, details, formula=False):
    """Anchor identical runs first, then match moved words once within this region."""
    actual, flags = [], []
    for u in units:
        ranges = []
        text = u["original"]
        for match, word in spans(text, formula):
            start = len(text[: match.start()].encode())
            ranges.append((start, start + len(match[0].encode()), len(actual)))
            actual.append(word)
        for flag in u["flags"]:
            r = flag["range"]
            indices = {i for a, b, i in ranges if a <= r["start"] < r["end"] <= b}
            if not indices:
                raise ValueError(f"Invalid UTF-8 flag range {r}")
            flags.append((indices, flag["alt"]))

    truth = [word for _, word in spans(expected, formula)]
    remaining = Counter(truth)
    unmatched = set(range(len(actual)))
    for a, b, size in SequenceMatcher(None, truth, actual, autojunk=False).get_matching_blocks():
        remaining.subtract(truth[a : a + size])
        unmatched.difference_update(range(b, b + size))

    wrong = set()
    for i in sorted(unmatched):
        if remaining[actual[i]]:
            remaining[actual[i]] -= 1
        else:
            wrong.add(i)
    # Pair missing and extra tokens as substitutions. A missing word has no byte range.
    missing = list(remaining.elements())
    omissions = max(0, len(missing) - len(wrong))
    hits, false, nearby = [], [], []
    caught = set()
    for indices, alt in flags:
        i = min(indices)
        extra = re.fullmatch("also saw “(.*)” nearby", alt)
        if indices & wrong:
            caught.update(indices & wrong)
            hits.append(actual[min(indices & wrong)])
        elif extra and token(extra[1]) in missing and len(nearby) < omissions:
            nearby.append(token(extra[1]))
            missing.remove(nearby[-1])
        else:
            false.append(actual[i])
    if details is not None and (wrong or omissions or flags):
        details.append(
            {
                "wrong": [actual[i] for i in sorted(wrong)],
                "missing_or_replaced": missing,
                "hits": hits,
                "nearby": nearby,
                "false_alarms": false,
            }
        )
    return Counter(
        errors=len(wrong),
        omissions=omissions,
        caught=len(caught) + len(nearby),
        flags=len(flags),
        hits=len(hits) + len(nearby),
        nearby=len(nearby),
    )


def check_body(expected, units, details):
    # The synthetic text answers include inline tables. Match an intact grid first
    # so any duplicate from the whole-page pass counts as extra text.
    counts = Counter()
    plain = []
    for grid, group in groupby(units, key=lambda u: u["cell"] is not None):
        group = list(group)
        text = clean(" ".join(u["original"] for u in group))
        if grid and text and phrase(text).search(expected):
            expected = phrase(text).sub(" ", expected, count=1)
            counts.update(checker(text, group, details))
        else:
            plain.extend(group)
    counts.update(checker(expected, plain, details))
    return counts


def summarize(counts):
    errors = counts["errors"] + counts["omissions"]
    flags = counts["flags"]
    return dict(
        **counts,
        false_alarms=flags - counts["hits"],
        recall=counts["caught"] / errors if errors else None,
        precision=counts["hits"] / flags if flags else None,
    )


def grade(truth, doc, details=None):
    if doc.get("order") or doc.get("log"):
        raise ValueError("Use an unedited benchmark document")
    body, blocks, cells = [], [], {}
    pictures, margins, captions = defaultdict(list), defaultdict(list), defaultdict(list)
    diagrams = truth.get("diagrams", [])
    caption_pages = {d["page"] for d in diagrams if d.get("caption")}
    indexed = "tables" in truth
    table = -1
    for u in doc["units"]:
        page, kind, cell = u["page"] + 1, u["kind"], u["cell"]
        if kind in FURNITURE:
            margins[page].append(u)
        elif kind == "callouts" or (diagrams and kind.endswith("formula")):
            pictures[page].append(u)
        elif kind == "figure_title" and page in caption_pages:
            captions[page].append(u)
        else:
            if cell is not None and indexed:
                row, col = cell
                if row == col == 0:
                    table += 1
                cells[table, row, col] = u
            else:
                body.append(u)
            if cell is not None and cell[1] and blocks:
                blocks[-1] += " " + u["original"]
            elif cell is not None or u["original"]:
                blocks.append(u["original"])

    expected_cells = {}
    segments = list(truth["body"])
    for t, grid in enumerate(truth.get("tables", [])):
        for r, row in enumerate(grid):
            segments.append(" ".join(row))
            for c, value in enumerate(row):
                expected_cells[t, r, c] = value
    expected, actual = " ".join(segments), " ".join(blocks)
    scores = bench.score(expected, actual)
    numeric = numbers(expected)
    scores["numbers"] = bench.recall(numeric, numbers(actual)) if numeric else None
    scores["number_count"] = len(numeric)
    result = {"text": scores, "order": order(segments, blocks)}
    counts = check_body(clean(" ".join(truth["body"])), body, details)
    if expected_cells or cells:
        correct = filled = 0
        missed = []
        for key in sorted(expected_cells.keys() | cells.keys()):
            value = expected_cells.get(key)
            unit = cells.get(key)
            if unit and value is not None and clean(unit["original"]) == clean(value):
                correct += 1
                filled += bool(value)
            else:
                missed.append(key)
            counts.update(checker(value or "", [unit] if unit else [], details))
        result["cells"] = {
            "correct": correct,
            "total": correct + len(missed),
            "filled_correct": filled,
            "filled": sum(map(bool, expected_cells.values())),
            "mismatches": missed,
        }

    labels, titles = defaultdict(list), defaultdict(list)
    for diagram in diagrams:
        labels[diagram["page"]].extend(diagram["labels"])
        if diagram.get("caption"):
            titles[diagram["page"]].append(diagram["caption"])
    label_count = label_hits = caption_hits = 0
    for page in sorted(labels.keys() | pictures.keys() | captions.keys()):
        # Match a label only once, on its own page. Arrow labels have no reading order.
        text = " ".join(u["original"] for u in pictures[page])
        formula = (
            len(labels[page]) == 1
            and len(pictures[page]) == 1
            and pictures[page][0]["kind"].endswith("formula")
        )

        rest = label_text(text, formula)
        for label in sorted(labels[page], key=len, reverse=True):
            label_count += 1
            match = phrase(label_text(label, formula)).search(rest)
            if match:
                label_hits += 1
                rest = rest[: match.start()] + "·" + rest[match.end() :]
        caption = " ".join(titles[page])
        caption_hits += sum(
            bool(phrase(t).search(clean(" ".join(u["original"] for u in captions[page]))))
            for t in titles[page]
        )
        counts.update(checker(caption, captions[page], details))
        counts.update(checker(" ".join(labels[page]), pictures[page], details, formula))
    result["labels"] = {
        "found": label_hits,
        "total": label_count,
        "captions": caption_hits,
        "caption_total": sum(map(len, titles.values())),
    }

    furniture = defaultdict(list)
    for item in truth.get("furniture", []):
        furniture[item["page"]].append(item["text"])
    kept = 0
    phrases = Counter()
    for page in sorted(furniture.keys() | margins.keys()):
        margin = " ".join(u["original"] for u in margins[page])
        for item in furniture[page]:
            kept += bool(phrase(item).search(clean(margin)))
            phrases[item] += 1
        counts.update(checker(" ".join(furniture[page]), margins[page], details))
    leaks = 0
    for item, count in phrases.items():
        pattern = phrase(item)
        extra = len(pattern.findall(clean(actual))) - len(pattern.findall(clean(expected)))
        leaks += min(count, max(0, extra))
    result["furniture"] = {"kept": kept, "total": sum(map(len, furniture.values())), "body_leaks": leaks}
    if counts["flags"] != sum(len(u["flags"]) for u in doc["units"]):
        raise ValueError("Some flags were not graded. Check for duplicate grid coordinates.")
    result["checker"] = None if doc.get("quick_read") else summarize(counts)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("truth", type=Path, help="Directory of JSON truth or synthetic sample answers")
    parser.add_argument("output", type=Path, help="Directory containing sample folders with document.json")
    parser.add_argument("--details", action="store_true", help="Include private error and flag text")
    args = parser.parse_args()
    paths = sorted(args.truth.glob("*.json")) + sorted(
        p for p in args.truth.glob("*.txt") if "." not in p.stem
    )
    if (args.output / "document.json").exists():
        paths = [p for p in paths if p.stem == args.output.name]
    if not paths:
        parser.error("No answers found")
    totals, results, unchecked = Counter(), {}, []
    for path in paths:
        folder = args.output if (args.output / "document.json").exists() else args.output / path.stem
        doc = json.loads((folder / "document.json").read_text())
        details = [] if args.details else None
        result = grade(read_truth(path), doc, details)
        if details is not None:
            result["details"] = details
        results[path.stem] = result
        if result["checker"] is None:
            unchecked.append(path.stem)
            continue
        for key in ("errors", "omissions", "flags", "hits", "caught", "nearby"):
            totals[key] += result["checker"][key]
    summary = {"samples": results, "quick_read": unchecked, "checker": summarize(totals) if totals else None}
    print(json.dumps(summary, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
