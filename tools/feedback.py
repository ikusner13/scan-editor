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


def report(path: Path) -> Path:
    folder = path.resolve().with_suffix("")
    with ZipFile(path) as archive:
        info = json.loads(archive.read("feedback.json"))
        parts = [
            "# Scan Editor feedback",
            "## What happened",
            literal(info["message"] or "(No message)"),
            "## Category",
            literal(info["category"]),
            "## Location",
            literal(info["location"]),
        ]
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
