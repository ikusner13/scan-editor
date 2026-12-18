"""Turn a local Scan Editor ZIP into a private Markdown report."""

import argparse
import json
import shlex
import shutil
from pathlib import Path
from zipfile import ZipFile


def literal(value: str) -> str:
    # Quoted document text must not become Markdown links or remote images.
    return "\n".join("    " + line for line in value.splitlines())


def telemetry(lines: str) -> str:
    rows = []
    for line in lines.splitlines():
        try:
            item = json.loads(line)
        except json.JSONDecodeError:
            continue
        if not isinstance(item, dict):
            continue
        stamp = item.pop("utc", "")
        event = item.pop("event", "")
        if event == "region":
            reader = "checker" if item.get("checker") else "primary"
            image = item.get("image_ms")
            detail = (
                f"page {item.get('page')}, region {item.get('region')}, "
                f"{reader} {item.get('build')}, prompt {item.get('prompt_ms')} ms"
            )
            if image is not None:
                detail += f" (includes {image} ms image encoding)"
            detail += f", generated {item.get('predicted_n')} tokens in {item.get('predicted_ms')} ms"
        elif event == "step":
            detail = f"{item.get('step')} took {item.get('ms')} ms"
        else:
            detail = ", ".join(
                f"{key}={json.dumps(value, ensure_ascii=False)}"
                for key, value in item.items() if key != "read"
            )
        rows.append(f"{stamp} {event} {detail}")
    return literal("\n".join(rows) or "No recent activity.")


def report(path: Path) -> Path:
    folder = path.resolve().with_suffix("")
    with ZipFile(path) as archive:
        info = json.loads(archive.read("feedback.json"))
        parts = ["# Scan Editor feedback"]
        if "summary.txt" in archive.namelist():
            parts.extend(["## Performance summary", literal(archive.read("summary.txt").decode())])
        parts.extend([
            "## What happened",
            literal(info["message"] or "(No message)"),
            "## Category",
            literal(info["category"]),
            "## Location",
            literal(info["location"]),
        ])
        if "telemetry.jsonl" in archive.namelist():
            parts.extend([
                "## Reading performance and errors",
                telemetry(archive.read("telemetry.jsonl").decode()),
            ])
        folder.mkdir(mode=0o700)
        for name, title in [("region.png", "Selected region"), ("page.png", "Scan")]:
            if name in archive.namelist():
                with archive.open(name) as source, (folder / name).open("xb") as dest:
                    shutil.copyfileobj(source, dest)
                parts.extend([f"## {title}", f"![{title}]({name})"])
        for name, title in [
            ("reading.txt", "Reading and edits"),
            ("technical.txt", "Technical details and recent activity"),
        ]:
            if name in archive.namelist():
                parts.extend([f"## {title}", literal(archive.read(name).decode())])
        if "page.png" in archive.namelist():
            parts.append("## Replay this page")
            page = str(folder / "page.png")
            if "," in page:
                parts.append("Move the ZIP to a path without commas and run the script again.")
            else:
                cmd = "cargo test --locked import::benchmark -- --ignored --nocapture"
                parts.extend([
                    "Run from the checkout’s desktop directory. The benchmark may download "
                    "missing models. Results go in the page folder next to this report. "
                    "A single page cannot reproduce joins across pages.",
                    "PowerShell",
                    literal("$env:SCAN_EDITOR_SAMPLES = '" + page.replace("'", "''") + "'\n" + cmd),
                    "macOS or Linux",
                    literal(f"SCAN_EDITOR_SAMPLES={shlex.quote(page)} {cmd}"),
                ])
    output = folder / "REPORT.md"
    output.write_text("\n\n".join(parts) + "\n", encoding="utf-8")
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zip", type=Path)
    args = parser.parse_args()
    try:
        print(report(args.zip))
    except FileExistsError:
        parser.error("Report folder already exists. Rename the ZIP or move it to a new folder.")
