# Scan Editor

## Install on Windows

1. Open https://github.com/ikusner13/scan-editor/releases/latest and under **Assets** choose **Scan-Editor-Windows.zip**. No GitHub account is needed. The source code downloads don't contain the app.
2. In Downloads, right-click the ZIP and choose **Extract All**, then **Extract**. Open the extracted folder and double-click **Scan Editor.exe**.
3. This personal build is unsigned. If Windows says **Windows protected your PC**, check that you got the ZIP directly from this repository's release page. Choose **More info**, then **Run anyway** only if the source and filename are right. If your computer blocks it, leave its security settings on.
4. Keep the internet connected during first setup. The app downloads the local reader and checker (about 2.73 GB on Windows). The setup checklist shows download progress and checks the files. Closing keeps completed files, and the unfinished file starts over on the next launch. Wait for **Open a scan**. You can disconnect after setup. If you’re upgrading from 0.2.0, connect once to download the new reader (about 1.10 GB). The old reader stays on disk so the earlier version still works.
5. **Quick read** is on by default. It finds the layout and reads the text with PaddleOCR-VL. To add a third step that double-checks the text with GLM-OCR, untick **Settings → Quick read** before opening a scan. This takes longer. Saved documents keep their original reading mode.
6. Choose **Open a scan** and select a PNG, JPG or PDF. The left side shows the original. Edit the middle and review the right side. Select text in one paragraph or cell to highlight it or add a note. Only scans read with both readers have a **To check** list of words they disagreed on. For each one, choose **Use “…”** to take the second reading, **Type a fix**, or **Keep “…”** if the current text is right. They can both get the same digit wrong. Check important dates, names and amounts against the paper even when the list is empty.
7. **Show changes** compares your edits to the first computer reading. **Undo this change** restores one paragraph or cell. Choose **Save as PDF**, then **Save** next to the copy you want. **Clean copy** contains the corrected text and figures. **Marked-up copy** adds highlights, notes, marked changes and a summary. Tick **Also add the original scanned pages at the end** to include the scan. Review what you're sharing.
8. Use **Documents** to reopen your work. Scans, notes and edit history are saved automatically in `%LOCALAPPDATA%\Scan Editor\documents`. They are ordinary files accessible to your Windows account. Choose a local folder outside OneDrive or other synced folders when exporting sensitive files.

On Windows, Scan Editor shows a tip before and during reading if the laptop is on battery, battery saver is on, or Power mode is below **Best performance**. **Power settings** opens the Windows controls. Reading continues while you make changes.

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

Run `target/release/scan-editor` (add `.exe` on Windows). The workflow packages the unsigned Windows executable and licenses for manual release. It does not publish anything. The headless test opens an invoice using recorded OCR output, drives Rune's fields and buttons, saves both PDFs under `target/renders/documents/example`, rasterizes them, and verifies reopening. The debug scenes replay an earlier, unstraightened scan with a known misread price so a correction is visible. Headless testing on macOS does not exercise Windows drivers, native dialogs or SmartScreen.

### Reproduce local recognition

```sh
cargo +1.99.1 test --locked benchmark -- --ignored --nocapture
../.venv/bin/python tests/score.py
```

The benchmark defaults to Quick read. Set `SCAN_EDITOR_QUICK_READ=0` for the two-reader run. The optional scorer imports the repository's existing `bench.score` using the prototype environment. The ignored test uses the real downloader and engines, storing runtime assets in `../.runs/gguf` and results in `../.runs/desktop`. Set `SCAN_EDITOR_LLAMA` to an absolute local llama-server path to test a development build instead. Normal app data lives under the OS local data directory in **Scan Editor**. The model and release manifests pin the model revisions, llama.cpp b13435 and SHA-256 checksums. Downloads go to temporary files and only verified files are installed. The app runs the models one at a time on a private loopback port with an API key, proxies and redirects disabled for OCR, and llama.cpp offline. Windows installs both builds and tries Vulkan first with all layers offloaded. If startup or a request fails, it can retry the pass on CPU. The feedback log identifies the build that completed each pass. The performance record stays local. There is no updater.

The [PaddleOCR-VL 1.8 Q8_0 model files](https://github.com/ikusner13/scan-editor/releases/tag/models-1) were converted from the official BF16 weights with b13435. They have their own setup marker in `engines/paddle-q8`, so an existing installation fetches only those two files. The layout model, llama.cpp and GLM-OCR are unchanged.

### Why the table crop works

On the three invoice scans a global dark-pixel test produced peaks covering 80%, 39% and 39% of the width. Comparing the ink with the paper above and below it raised the peaks to 82%, 80% and 76%. Searching slopes from −0.070 to +0.070 in steps of 0.001 covers the sample generator's ±4° skew. The detector measures local contrast over 0.4% of the page width, uses a 24-level contrast difference and requires at least three rules above 40% width. It found the grid on all three invoices and none of the six letter/form scans. It straightens the crop with the prototype's 12-pixel margin. The whole-page pass alone found 81.82% of numbers on the awful invoice. The initial unstraightened crop reached 96.97%.

The layout model separates text, tables, drawings, page numbers and running headers. It proposes reading order. Click a paragraph, table cell or diagram and choose **Move block up** or **Move block down** to adjust it. Headers and footers are editable at the end of the transcript and exported on their source pages. Simple single-page scans get a whole-page reading with a second pass over a wide grid when available. The grid detector handles one wide ruled region per page. Narrow, borderless, heavily skewed or separated tables may stay as lines or be combined. Whole-page HTML, OTSL and aligned rows are parsed when available. Only matching rows are replaced so a subtotal outside the crop remains. The scan overlay is available for detected grids. Whole-page text has no individual paragraph coordinates.

The PDF reader renders at 200 dpi. The generation settings follow the prototype (temperature zero and 4,096 output tokens). With Quick read off, the second reader uses up to 1,024 tokens on small regions. If it runs out, the app flags the primary reading for review. Other truncated responses fail the import. Large documents and model loading can require substantial memory. Exports use US Letter, reflow text with embedded Inter, and append rasterized page images when requested. This is a transcription, not a reproduction of the original typography. Characters outside the font's coverage may be missing.

### Results on the supplied scans

The original BF16 benchmark on Apple silicon used llama.cpp b13435. The straightened crop restored the remaining price. Paddle produced 30 of 30 exact cells on each of the office, rough and awful invoices. All three totals appeared once on each page. Scores use the same normalization, character error rate and word and number recall as the prototype. Lower character error is better.

| Awful scan | Paddle character error | Words found | Numbers found | GLM character error | Words found | Numbers found |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Form | 1.58% | 97.92% | 75% | 1.27% | 97.92% | 75% |
| Invoice | 0.18% | 100% | 100% | 0.18% | 98.86% | 96.97% |
| Letter | 0.22% | 99.33% | 93.75% | 0.11% | 99.33% | 93.75% |

Both engines mistook permit 04471 for 04491, so the comparison missed it. The letter's 38 feet came back as 14 and 18, so it was flagged even though both readings were wrong.

## Saved corrections

**Settings → Save my corrections to improve reading later** is on by default. It saves examples locally when an edit enters History or you choose **Keep “…”** under **To check**. No training runs in the app. No corrections are uploaded. Unticking it stops new examples and updates. **Delete saved corrections** asks before removing the entire local collection. It leaves documents, their original recognition data, history and previously exported ZIP files alone. The collection and ZIP are unencrypted and can contain sensitive text or entire pages.

New documents store the source geometry, input pixel hash, prompt, model revision and raw main reading with the transcript. Documents from older builds without these details can still be edited but cannot supply examples. The app reconstructs the region from the original page, including the same straightening or grid extraction, and checks the pixel hash before writing a PNG. It refuses to pair a mismatched crop. When a reader needed a full page for context, the example also contains that page.

The collection is under the local Scan Editor data folder in `training/` (on Windows, `%LOCALAPPDATA%\Scan Editor\training`). Each document and region has a PNG and a single-record UTF-8 JSONL file named with the document ID and region index. Editing again replaces the record. Restoring the original text removes the pair when no edits remain in that region. A confirmation creates a record even without edits. Review unconfirmed portions of a region before training, since a confirmation may cover just one flagged word.

Each record includes these fields.

- `images` lists the relative PNG name. `messages` contains the user prompt and assistant target as role/content pairs.
- `region_type`, `prompt`, `original`, `target` and `confirmed` describe the input and result. The original is the raw model response. The target is the current transcription. A table target is the complete OTSL region, including empty and merged cell markers. A continued table gets its header back in each source crop. Joined text uses the page break to separate the two targets.
- `engine`, `model` and `model_revision` identify the pinned runtime and reader. `document_id`, `unit_id`, `region_id`, `page` and `time` identify the source and triggering edit. Indices start at zero. Time is RFC 3339.

**Export corrections…** creates a ZIP containing the PNGs and a combined `train.jsonl`. Extract it and run from that directory, or resolve each relative path in `images` against the extraction directory. The installed mlx-vlm trainer's `trainer/datasets/next_token.py` reads `images` and `messages` directly. No column conversion is required. Model and processor selection, filtering and any train/validation split are separate training decisions. Keep all regions of a document in the same split.
