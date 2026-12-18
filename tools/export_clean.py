"""Exercise the desktop clean PDF exporter on a saved benchmark document."""

import argparse
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

DESKTOP = Path(__file__).resolve().parents[1] / "desktop"
HARNESS = """
#[test]
fn export_benchmark_copy() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::var_os("BENCH_DOCUMENT").unwrap());
    let dest = std::path::PathBuf::from(std::env::var_os("BENCH_PDF").unwrap());
    pdf::export(&doc::Doc::load(&dir)?, &dir, &dest, pdf::Copy::Clean)
}
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("document", type=Path, help="Directory containing document.json and figure images")
    parser.add_argument("pdf", type=Path)
    args = parser.parse_args()
    if not (args.document / "document.json").is_file():
        parser.error("No document.json in input directory")
    if args.pdf.exists():
        parser.error("Choose a new output filename")
    args.pdf.parent.mkdir(parents=True, exist_ok=True)
    # The exporter is private to the GUI binary. Add a test entry point in a disposable copy.
    with tempfile.TemporaryDirectory() as temp:
        crate = Path(temp) / "desktop"
        shutil.copytree(DESKTOP, crate, ignore=shutil.ignore_patterns("target", ".git"))
        with (crate / "src/main.rs").open("a") as source:
            source.write(HARNESS)
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--target-dir",
                str(DESKTOP / "target"),
                "export_benchmark_copy",
                "--",
                "--exact",
            ],
            cwd=crate,
            check=True,
            env=dict(
                os.environ, BENCH_DOCUMENT=str(args.document.resolve()), BENCH_PDF=str(args.pdf.resolve())
            ),
        )
    if not args.pdf.is_file():
        raise RuntimeError("No PDF produced")


if __name__ == "__main__":
    main()
