# Scan Editor

## Install on Windows

1. Open https://github.com/ikusner13/scan-editor/releases/latest and under **Assets** choose **Scan-Editor-Windows.zip**. No GitHub account is needed. The source code downloads don't contain the app.
2. In Downloads, right-click the ZIP and choose **Extract All**, then **Extract**. Open the extracted folder and double-click **Scan Editor.exe**.
3. This personal build is unsigned. If Windows says **Windows protected your PC**, check that you got the ZIP directly from this repository's release page. Choose **More info**, then **Run anyway** only if the source and filename are right. If your computer blocks it, leave its security settings on.
4. Keep the internet connected during first setup. The app downloads the local reader and checker (about 2.73 GB on Windows). The setup checklist shows download progress and checks the files. Closing keeps completed files, and the unfinished file starts over on the next launch. Wait for **Open a scan**. You can disconnect after setup. If you’re upgrading from 0.2.0, connect once to download the new reader (about 1.10 GB). The old reader stays on disk so the earlier version still works.
5. **Quick read** is on by default. It finds the layout, reads the text with PaddleOCR-VL and checks printed numbers against the scan. To add a third step that double-checks the text with GLM-OCR, untick **Settings → Quick read** before opening a scan. This takes longer. Saved documents keep their original reading mode.
6. Choose **Open a scan** and select a PNG, JPG or PDF. The left side shows the original. Edit the middle and review the right side. Select text in one paragraph or cell to highlight it or add a note. **To check** appears in Quick read when a number looks suspect. Compare it with the scan, then choose **Type a fix** or **Keep “…”**. With both readers on, the list also shows disagreements. **Use “…”** takes the second reading when there’s a single replacement. Both readers can get the same digit wrong. Check important dates, names and amounts against the paper even when the list is empty.
7. **Show changes** compares your edits to the first reading. A normal edit is a **Change**. To correct a misreading, tick **Reading fix** for that edit in **Changes**. **Use** and **Type a fix** in **To check** do this automatically. Untick it to change the document instead. **Undo** restores the paragraph or cell.
8. Use **Documents** to reopen your work. Scans, notes and edit history are saved automatically in `%LOCALAPPDATA%\Scan Editor\documents`. They are ordinary files accessible to your Windows account. Choose a local folder outside OneDrive or other synced folders when exporting sensitive files.

On Windows, Scan Editor shows a tip before and during reading if the laptop is on battery, battery saver is on, or Power mode is below **Best performance**. **Power settings** opens the Windows controls. Reading continues while you make changes.

## Saving a PDF

Choose **Original scan with my changes** to replace words and numbers in place. The editor uses the PDF’s own print or copies letters and digits from the scan. A longer word can use clear space on the same line. When the position is uncertain or the replacement won’t fit, a printable note explains the change. Check the notes before sharing.

Choose **Original scan with changes shown in red** to cross out the old wording and show the new wording nearby. An uncertain change gets an outline and label. An uncertain table cell gets a margin note naming the row and column. **Changes** and **History** stay available in the editor whichever copy you save.

Both options keep notes and highlights as editable PDF comments. Include comments when printing. On scans the invisible text replaces any earlier invisible OCR. Search and copy include reading fixes without changing the paper. The default copy also includes your content changes in that text. Pages with visible PDF text use the printed text for search. Reading fixes on those pages apply to the transcript and retyped copies. Neither export is a redaction tool.

**Retyped copy** lays out the edited text and figures in your chosen order. **Retyped copy with edit history** adds the edits, notes and a summary to that layout. Moving blocks affects only these two copies.

New PDF imports keep the original PDF in the local document folder. Older projects use their saved page images. To preserve a higher-resolution original in an older project, import the PDF again as a new document. Existing edits without an edit type default to changes.

## Feedback

Choose **Send feedback** on the home screen, in the editor or on an error. Click a block first to identify the problem. Review the preview and choose **Save report**. Scan Editor selects the Desktop ZIP in File Explorer and opens an email draft with the summary. Enter Ian’s address, attach the report and send it. If there is no mail app, paste the copied summary into your email service. The ZIP is unencrypted and Windows may sync the Desktop to OneDrive.

Every ZIP includes `summary.txt` and `telemetry.jsonl`. The local record in `%LOCALAPPDATA%\Scan Editor` uses the same 128 KiB cap and rotation policy as `recent.log`. It records the app version and commit, Windows build, CPU, core and thread counts, RAM, GPU names, power state, reading mode, reader builds, pages, regions, step times, errors and possible crashes. The summary shows up to three recent completed reads and three recent errors. No account is needed. Nothing is sent automatically.

Document text, images, filenames, usernames, paths, raw server output and panic messages are excluded from the performance record. Scan and text attachments are separate and off by default. **Extra troubleshooting details** adds `technical.txt` with the reading tool versions and recent app activity. An uncleared `running` file flags a possible crash or overlapping session on the next launch.

From the repository root run `uv run --no-project tools/feedback.py "/path/to/feedback.zip"`. It creates a new folder beside the ZIP with `REPORT.md` and any included images. The summary comes first. The performance section includes per-region llama.cpp prompt and generation times. Image encoding, when available, is part of prompt time. It uses the interval between the [encoder start](https://github.com/ggml-org/llama.cpp/blob/b13435/tools/server/server-context.cpp#L928-L936) and [first image decode](https://github.com/ggml-org/llama.cpp/blob/b13435/tools/mtmd/mtmd-helper.cpp#L177-L182) in [b13435 trace level 4](https://github.com/ggml-org/llama.cpp/blob/b13435/common/log.h#L24-L28). The trace stays in memory and is discarded. Replay commands appear only when a page is available. Run them from `desktop`. The benchmark may download missing models. Replaying one page omits cross-page context. Keep reports and replay results private.

Use the snapshot command below with `feedback-empty`, `feedback-filled`, `feedback-saved` and `feedback-no-mail`. The saved scenes write sample ZIPs under `target/renders` without opening other apps.

## Build and verify

Use the whole checkout including the sibling samples directory. Run the commands from `desktop`. Rust 1.99.1 matches Rune's pinned toolchain. The lockfile pins dependencies. No Python, browser, external PDF utilities or paid services are needed to run Scan Editor.

- **Windows x64** — Install Visual Studio 2022 Build Tools with **Desktop development with C++** and the Windows SDK. Install Rust through rustup using MSVC. Use Developer PowerShell. Install CMake and NASM for native dependencies if the build tools don't provide them.
- **macOS on Apple silicon** — Run `xcode-select --install`, then install Rust with rustup and install CMake. The pinned llama.cpp release supplies an ARM64 Mac runtime.
- **Linux x64 or ARM64** — On Ubuntu install `build-essential pkg-config cmake libwayland-dev libxkbcommon-dev libvulkan1 mesa-vulkan-drivers libdbus-1-dev` and Rust with rustup. The file picker uses the desktop's file chooser portal.

```sh
rustup toolchain install 1.99.1 --profile minimal
cargo +1.99.1 build --locked --release
cargo +1.99.1 test --locked
cargo +1.99.1 build --locked
target/debug/scan-editor --scene invoice --snap target/renders/invoice.png --settle --scale 1
target/debug/scan-editor --scene redline --snap target/renders/redline.png --settle --scale 1
```

Run `target/release/scan-editor` (add `.exe` on Windows). The workflow packages the unsigned Windows executable and licenses for manual release. It does not publish anything. The headless test opens an invoice using recorded OCR output, drives Rune's fields and buttons, saves all three PDFs under `target/renders/documents/example`, rasterizes them, and verifies reopening. The debug scenes replay an earlier, unstraightened scan with a known misread price so a correction is visible. Headless testing on macOS does not exercise Windows drivers, native dialogs or SmartScreen.

### Reproduce local recognition

```sh
cargo +1.99.1 test --locked benchmark -- --ignored --nocapture
../.venv/bin/python tests/score.py
```

The benchmark defaults to Quick read. Set `SCAN_EDITOR_QUICK_READ=0` for the two-reader run. The optional scorer imports the repository's existing `bench.score` using the prototype environment. The ignored test uses the real downloader and engines, storing runtime assets in `../.runs/gguf` and results in `../.runs/desktop`. Set `SCAN_EDITOR_LLAMA` to an absolute local llama-server path to test a development build instead. Normal app data lives under the OS local data directory in **Scan Editor**. The model and release manifests pin the model revisions, llama.cpp b13435 and SHA-256 checksums. Downloads go to temporary files and only verified files are installed. The app runs the models one at a time on a private loopback port with an API key, proxies and redirects disabled for OCR, and llama.cpp offline. Windows installs both builds and tries Vulkan first with all layers offloaded. If startup or a request fails, it can retry the pass on CPU. The feedback log identifies the build that completed each pass. The performance record stays local. There is no updater.

The [PaddleOCR-VL 1.8 Q8_0 model files](https://github.com/ikusner13/scan-editor/releases/tag/models-1) were converted from the official BF16 weights with b13435. They have their own setup marker in `engines/paddle-q8`, so an existing installation fetches only those two files. The layout model, llama.cpp and GLM-OCR are unchanged.

### Grade a benchmark and compare PDFs

These development tools run from the repository root with the Python environment in `pyproject.toml`. PDF comparison also needs Poppler's `pdftoppm`. Keep scans, answers, exports, diffs and detailed scores in ignored local folders. Check exclusions with `git check-ignore` before adding private material. The following shell commands run the supplied samples with both readers.

```sh
mkdir -p .runs/grade
(cd desktop && SCAN_EDITOR_QUICK_READ=0 SCAN_EDITOR_SAMPLES="$(cd ../samples && printf '%s\n' *.png multipage.pdf | paste -sd, -)" cargo test --locked benchmark -- --ignored --nocapture)
uv run python tools/grade.py samples .runs/desktop > .runs/grade/scores.json
uv run python tools/export_clean.py .runs/desktop/multipage .runs/grade/clean.pdf
uv run python tools/pdf_diff.py samples/multipage.pdf .runs/grade/clean.pdf .runs/grade/diff
```

For independent answers, run `uv run python tools/grade.py ANSWERS OUTPUT`. Supply a folder of UTF-8 `NAME.json` files and either the parent of the matching `NAME/document.json` folders or one such folder. Use unedited benchmark results. Add `--details` for local error and flag text. The grader excludes Quick read documents from two-reader scores, including those with scan-based number warnings.

Transcribe the visible scan independently. Put paragraphs in reading order and join continuations across pages. List tables after the prose, in order, with one array per row and empty strings for blank or covered cells. Use one-based pages. A minimal example follows.

```json
{
  "body": ["Inventory"],
  "tables": [[["Part", "Stock"], ["A", "7"]]],
  "diagrams": [{"page": 1, "caption": "Plan", "labels": ["Outlet", "Inlet"]}],
  "furniture": [{"page": 1, "kind": "number", "text": "1"}]
}
```

- Character error and word recall use `bench.score` on prose and rows. Number recall keeps decimal points, signs, degrees and percentages. It treats an optional zero before a decimal and raised versus ordinary digits as equivalent. Exact cell scores retain symbols, placement and superscripts. Mismatch coordinates are zero-based table, row and column.
- Order counts correctly ordered pairs among paragraphs and rows located at the existing `order_bench.py` cutoff of 90. Check coverage alongside it. **Whole** requires a match to one block. Diagram labels are consumed once per occurrence on their page. Captions and page furniture are separate. Leaks count extra exact furniture phrases in the body beyond legitimate repetitions.
- **To check** recall counts distinct errors flagged, including omissions. Precision counts useful flags out of all flags, even when several point to one word. A flag can identify a missing word through its exact “also saw” suggestion. A useful flag can still suggest the wrong fix. The grader matches UTF-8 byte ranges, anchors equal word sequences and matches remaining occurrences once within the body, each grid cell, or each page's labels, captions and margins. Extra and missing words pair as substitutions within a group. Reordering is scored separately. The checker comparison ignores trailing periods, commas, colons and semicolons, optional leading decimal zeros, blank-line length and spacing in empty checkboxes, fractions and equivalent formulas. Repeated words can make attribution ambiguous.
- `export_clean.py` calls the desktop clean exporter through a temporary test build. Choose a new output filename. To test any other exporter, pass its PDF directly to `pdf_diff.py ORIGINAL.pdf OUTPUT.pdf DIFF_FOLDER`. Both pages render at the desktop import resolution of 200 dpi unless overridden with `--dpi`. For expected edits, pass `--boxes edits.json` with a list such as `[[1,100,200,300,250]]`. Each entry is page, left, top, right, bottom in rendered pixels from the top left. Right and bottom are exclusive. Only changes inside the boxes are ignored.
- The comparison writes `summary.json` and one PNG per page. Red marks any RGB change, blue input-only area and orange output-only area. Missing pages and page-size differences count even on blank paper. Using the same renderer on both sides allows exact comparison. Exit status is zero for identical unmasked pixels and one for differences. A reflowed export will normally differ.

### How To check compares numbers

Both modes compare word shapes in printed text with the original crop. This runs on the CPU without another model call. It can spot a misplaced decimal point or a different count of characters in a number. It never supplies a guessed replacement. It skips cells and drawings, needs clear gaps between characters, and cannot detect a substitution with the same shape. Existing saved documents keep the warnings from their original import.

At the midpoint of the 8-bit gray scale (128), two measured typewritten lines had a median character width of 15 pixels, gaps within words of 1–5 pixels and word gaps of 12 pixels or more. The split at two thirds of the median width falls between them. Dots were 6 pixels high against a median character height of 16–17 pixels. The check looks for marks shorter than half that height near the baseline and separates raised marks above the midline. Requiring two matching neighboring word shapes, on either side combined, kept both confirmed decimal errors and removed all spurious scan warnings on the 28 supplied examples.

With both readers on, the comparison also ignores trailing punctuation, the optional zero before a decimal point, the length of blank rules, and spacing in empty checkboxes, fractions and formulas. It keeps digits, signs, units and degree symbols significant. Separate digit groups stay separate. A disagreement can still be a mistake by the second reader.

### Why the table crop works

On the three invoice scans a global dark-pixel test produced peaks covering 80%, 39% and 39% of the width. Comparing the ink with the paper above and below it raised the peaks to 82%, 80% and 76%. Searching slopes from −0.070 to +0.070 in steps of 0.001 covers the sample generator's ±4° skew. The detector measures local contrast over 0.4% of the page width, uses a 24-level contrast difference and requires at least three rules above 40% width. It found the grid on all three invoices and none of the six letter/form scans. It straightens the crop with the prototype's 12-pixel margin. The whole-page pass alone found 81.82% of numbers on the awful invoice. The initial unstraightened crop reached 96.97%.

The layout model separates text, tables, drawings, page numbers and running headers. It proposes reading order. Click a paragraph, table cell or diagram and choose **Move block up** or **Move block down** to adjust it. Headers and footers are editable at the end of the transcript and exported on their source pages. Simple single-page scans get a whole-page reading with a second pass over a wide grid when available. The grid detector handles one wide ruled region per page. Narrow, borderless, heavily skewed or separated tables may stay as lines or be combined. Whole-page HTML, OTSL and aligned rows are parsed when available. Only matching rows are replaced so a subtotal outside the crop remains. The editor estimates the scan positions of words and cells from the stored pixels, including whole-page readings. It finds the page skew, projects dark strokes into lines, removes table rules and aligns gaps against the widths of the words. The matching thresholds were calibrated on the supplied scans and their rough variants. Short, faint words, merged cells, handwriting and diagram labels may only get an approximate position. No extra model or download is required.

The PDF reader renders at 200 dpi. The generation settings follow the prototype (temperature zero and 4,096 output tokens). With Quick read off, the second reader uses up to 1,024 tokens on small regions. If it runs out, the app flags the primary reading for review. Other truncated responses fail the import. Large documents and model loading can require substantial memory. The original-page exporter uses lopdf to edit page streams, add render-mode 3 text with an embedded Inter font and Unicode map, and append annotation appearances. For images it embeds all the saved pixels losslessly at the working scale of 200 dpi. The retyped copies use Krilla and US Letter. Characters outside the font's coverage may be missing.

### Checking in-place replacements

From the repository root, run the following with Poppler, Pillow and NumPy installed.

```sh
(cd desktop && SCAN_EDITOR_PDF_FIXTURES="$PWD/../.runs/print" cargo test --locked original::fixtures)
python tools/print_match.py .runs/print
```

The test renders the 400 dpi CCITT typewriter and PDFium Helvetica table fixtures with Poppler. It checks exact pixel equality outside the predefined edit boxes and saves before-and-after crops and `metrics.json`. Each triple gives the result and the observed minimum and maximum among unchanged words on the same line and paper tone. Height, lowercase body height, horizontal stroke width and baseline displacement use pixels. Darkness is 255 minus median ink intensity. Paper tone and noise are the mean and standard deviation of the blank strips above and below each word. Numbers have no lowercase height.

The editor pairs Hayro’s positioned glyphs with the source PDF text commands, substitutes the new codes and restores the advance before the next word. For a missing code it tries a matching standard Helvetica, Times or Courier style. On an upright single-image scan, the editor samples the source pixels, borrows paper beside the line and reuses separated characters. A missing printable ASCII character uses fitted Courier. Hayro decodes CCITT Group 3 and Group 4 scans at their source resolution. For edited one-bit images the Rust `fax` encoder writes a new Group 4 stream. Unedited images retain their original streams. It can reduce character spacing only as far as the closest measured centers on that line. The longer-word fixture has a median pitch of 40 pixels and a minimum of 39. Digital text keeps the original font metrics. Adjacent words on one line can be replaced together. Complex text streams, inseparable letters, uncertain positions and changes spanning lines can produce a note in the nearest clear space. With no position to anchor the note, it goes in the margin.

The default PDF export logs counts of content changes, replacements and fallback notes in `recent.log`. It checks that every change has either been applied or received a note before saving. Reading fixes and ordinary notes do not count as content changes. To test all three CCITT modes and the fallback counts, run `cargo test --locked ccitt -- --nocapture` in `desktop`.

### Check scan placement

After the benchmark, run `SCAN_EDITOR_EXPORT_SAMPLES=1 cargo test --release --locked position::measure -- --ignored --nocapture` in `desktop`. It times the CPU positioning step separately on decoded pixels. It writes the word positions, unmarked PDF and example markups in `../.runs/placed`. Run the comparison above against the input PDF. For PNG input compare with the corresponding unmarked PDF at the same resolution and check its embedded pixels against the PNG.

### Results on the supplied scans

The original BF16 benchmark on Apple silicon used llama.cpp b13435. The straightened crop restored the remaining price. Paddle produced 30 of 30 exact cells on each of the office, rough and awful invoices. All three totals appeared once on each page. Scores use the same normalization, character error rate and word and number recall as the prototype. Lower character error is better.

| Awful scan | Paddle character error | Words found | Numbers found | GLM character error | Words found | Numbers found |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Form | 1.58% | 97.92% | 75% | 1.27% | 97.92% | 75% |
| Invoice | 0.18% | 100% | 100% | 0.18% | 98.86% | 96.97% |
| Letter | 0.22% | 99.33% | 93.75% | 0.11% | 99.33% | 93.75% |

Both engines mistook permit 04471 for 04491, so the comparison missed it. The letter's 38 feet came back as 14 and 18, so it was flagged even though both readings were wrong.

## Saved corrections

**Settings → Save my corrections to improve reading later** is on by default. It saves examples locally when you mark a reading fix or choose **Keep “…”** under **To check**. No training runs in the app. No corrections are uploaded. Unticking it stops new examples and updates. **Delete saved corrections** asks before removing the entire local collection. It leaves documents, their original recognition data, history and previously exported ZIP files alone. The collection and ZIP are unencrypted and can contain sensitive text or entire pages.

New documents store the source geometry, input pixel hash, prompt, model revision and raw main reading with the transcript. Documents from older builds without these details can still be edited but cannot supply examples. The app reconstructs the region from the original page, including the same straightening or grid extraction, and checks the pixel hash before writing a PNG. It refuses to pair a mismatched crop. When a reader needed a full page for context, the example also contains that page.

The collection is under the local Scan Editor data folder in `training/` (on Windows, `%LOCALAPPDATA%\Scan Editor\training`). Each document and region has a PNG and a single-record UTF-8 JSONL file named with the document ID and region index. Changing a reading fix replaces the record. Restoring the original text removes the pair when no reading fixes remain in that region. A confirmation creates a record even without edits. Review unconfirmed portions of a region before training, since a confirmation may cover just one flagged word.

Each record includes these fields.

- `images` lists the relative PNG name. `messages` contains the user prompt and assistant target as role/content pairs.
- `region_type`, `prompt`, `original`, `target` and `confirmed` describe the input and result. The original is the raw model response. The target is the original reading with reading fixes applied. Content changes are excluded, even in another cell of the same table. A table target is the complete OTSL region, including empty and merged cell markers. A continued table gets its header back in each source crop. Joined text uses the page break to separate the two targets.
- `engine`, `model` and `model_revision` identify the pinned runtime and reader. `document_id`, `unit_id`, `region_id`, `page` and `time` identify the source and triggering edit. Indices start at zero. Time is RFC 3339.

**Export corrections…** creates a ZIP containing the PNGs and a combined `train.jsonl`. Extract it and run from that directory, or resolve each relative path in `images` against the extraction directory. The installed mlx-vlm trainer's `trainer/datasets/next_token.py` reads `images` and `messages` directly. No column conversion is required. Model and processor selection, filtering and any train/validation split are separate training decisions. Keep all regions of a document in the same split.
