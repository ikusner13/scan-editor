# Scan Editor

Turn a scanned document into text you can edit, keep track of every change, and save it as a PDF. Everything runs on your own computer. Your documents are never uploaded anywhere.

If reading is slow or something goes wrong, choose **Send feedback**. Review the preview, then click **Save report**. The app selects the ZIP on your Desktop and opens an email draft with the summary. Enter Ian’s address, attach the ZIP and send it. If no email app opens, paste the copied summary into your usual email service.

Scan Editor keeps a small record on this computer of the hardware, power settings, reading times and errors. Every report includes it. The record contains no scan images, document text or filenames. You can choose to include the scan or text separately. Scan Editor never sends a report automatically.

## Download (Windows)

1. **[Download Scan-Editor-Windows.zip](https://github.com/ikusner13/scan-editor/releases/latest/download/Scan-Editor-Windows.zip)**. You can also open **Releases** on the right side of this page and choose the zip under **Assets**.
2. Open your Downloads folder, right-click the zip, choose **Extract All**, then **Extract**.
3. Open the extracted folder and double-click **Scan Editor.exe**.
4. If Windows says **Windows protected your PC**, choose **More info**, then **Run anyway**. This appears because the app isn't from a big publisher.

## First time you open it

The app downloads its reading tools once, about 2.73 GB. Upgrading from 0.2.0 downloads just the new reader, about 1.10 GB. Keep the internet on and leave the app open. A progress bar shows how far along it is. When it finishes, the **Open a scan** button turns on. After that, the app works without the internet.

![The Scan Editor home screen with Open a scan, Send feedback and Settings](docs/screenshots/home.png)

## Using it

**Quick read** is on by default. The app finds the layout, reads the text and looks for possible missing or extra decimal points and digits in printed text. Turn off **Settings → Quick read** before opening a scan to have a second reader check the text too. This takes longer. Saved documents keep their original reading mode.

On Windows, Scan Editor shows a tip before and during reading if the laptop is on battery, battery saver is on, or Power mode is below **Best performance**. **Power settings** opens the Windows controls. Reading continues while you make changes.

![The editor: the scan on the left with the selected paragraph highlighted, the editable text in the middle and To check on the right](docs/screenshots/editor.png)

*The scan (left), the text you edit (middle) and the review panel (right). The green box on the scan marks the part you're editing.*

1. Choose **Open a scan** and pick a PDF, PNG or JPG.
2. The scan is on the left and the editable text is in the middle. Click any text to fix it. Every edit is tracked automatically.
3. Look for **To check** on the right. It lists possible number errors and, if you used both readers, words they disagreed on. Compare each item with the scan. Always check important numbers, names and dates against the paper, even when there are no warnings.
4. Normal edits are **Changes**. If you’re fixing a misread word, tick **Reading fix** beside that edit in **Changes**. **Use** and **Type a fix** in **To check** do that for you.
5. Select text to see where it is on the scan, highlight it or add a note. Review any approximate positions.
6. Choose **Save as PDF → Original scan with my changes** to keep the scanned pages. Changes match the original print where possible. Reading fixes correct the text you can search and copy without marking the paper.

Your documents are saved on your computer, in `%LOCALAPPDATA%\Scan Editor\documents`. Reopen them with **Documents**.

Diagrams stay as pictures in the text, with their labels listed underneath so you can search and edit them.

![A scanned drain diagram kept as a picture, with its labels listed below it](docs/screenshots/diagram.png)

## How it works

### The big picture

Everything below happens on your computer. The internet is only used once, the first time, to download the reading tools.

```mermaid
flowchart LR
    A["📄 Your scan<br/>(PDF, PNG or JPG)"] --> B["1. Find the layout<br/>What is a paragraph, a table,<br/>a drawing, a page number?"]
    B --> C["2. Read each part<br/>An AI reader turns each<br/>piece into text.<br/>Check numbers against the scan"]
    C --> D{"Quick read<br/>turned off?"}
    D -- "yes" --> E["3. Double-check<br/>A second reader reads it again.<br/>Disagreements go to To check"]
    D -- "no (default)" --> F
    E --> F["Put it back together<br/>in reading order"]
    F --> G["✏️ Edit, highlight,<br/>add notes"]
    G --> H["💾 Save as PDF"]
```

### Step 1: Find the layout

Ordinary PDF tools read a page left to right, top to bottom. That's why tables, columns and diagrams come out jumbled. Scan Editor first looks at the whole page and marks out each part, the way you would with a highlighter, then decides the order a person would read them in.

```
┌─────────────────────────────────────────┐
│  [header]  Chapter 3              ← kept apart from the text
│                                         │
│  ① Paragraph ......................     │
│    ...................................  │
│                                         │
│  ② ┌──────── table ────────┐            │
│    │ Part │ Qty │ Price    │  ← read as a table,
│    │ ...  │ ... │ ...      │    cell by cell
│    └───────────────────────┘            │
│                                         │
│  ③ ┌──── drawing ────┐                  │
│    │  ↖ LABEL  30°   │  ← kept as a picture;
│    └─────────────────┘    its labels are read too
│     Fig. 3-1 caption                    │
│                                         │
│  ④ Paragraph that continues on the      │
│    next page ...  ──────────────► joined up with page 2
│                                         │
│  [page number]                     24   │
└─────────────────────────────────────────┘
```

- **Paragraphs** are read in the right order, even in two columns.
- **Tables** are read as tables, so every value stays in its own row and column.
- **Drawings and photos** stay as pictures. The words written on them are listed underneath.
- **Headers, footers and page numbers** are kept apart so they don't land in the middle of a sentence.
- **A sentence that runs onto the next page** is joined back together, even when a page of drawings sits in between.

### Step 2 and 3: Read, then (optionally) double-check

Each part is cut out of the page and handed to an AI reader, which turns the picture of the text into real text. Scan Editor checks the shapes on the paper for clues that a number may be wrong. For example, a small dot before a digit could mean the reader missed a decimal point. When the surrounding words line up, **To check** points you to the number. You decide whether to change it.

This works best on clearly separated printed characters. It skips table cells and drawing labels, and it can’t tell two digits of the same size apart. With **Quick read** off, a second reader also reads every part, including tables and drawings. Differences such as `4 ft` and `4ft` are ignored. A change from `4 ft` to `4 in` or `.4 ft` goes on the list.

```mermaid
flowchart LR
    P["A piece of the page"] --> R1["Reader 1"]
    P --> R2["Reader 2<br/>(only with Quick read off)"]
    P --> N["Check printed numbers"]
    R1 --> N
    N -- "possible error" --> TC
    R1 --> S{"Readers agree?"}
    R2 --> S
    S -- "yes" --> OK["No reader disagreement"]
    S -- "no" --> TC["Text, with the word<br/>listed under To check"]
```

### Editing: nothing is ever lost

What the reader saw is kept, locked, next to your version. Every edit is compared with it, so the app always knows exactly what you changed and can put any piece back.

```mermaid
flowchart TB
    O["What the reader saw<br/>(kept, never changed)"] --> CMP{"Compare"}
    Y["Your version<br/>(what you type)"] --> CMP
    CMP --> CH["Changes list<br/>Every edit, with an undo"]
    N["Highlights and notes"] --> PDF
    CH --> PDF["Save as PDF"]
    Y --> PDF
```

- The scan stays on the left. Select text in the middle to highlight the matching words on the scan. If the app can only find a line or area, it says so.
- **Changes** lists every edit and every moved block, each with a way to put it back.
- **History** keeps a time-stamped record of everything you did.
- **Move block up / down** fixes the order if the app got it wrong.

### Saving a PDF

![The Save as PDF choices](docs/screenshots/save-as-pdf.png)

- **Original scan with my changes** replaces words and numbers in place, matching the original print. If the wording won’t fit or its position is uncertain, look for a note explaining the change. Check the PDF before sharing.
- **Original scan with changes shown in red** crosses out the old wording and shows the new wording nearby. Choose this to see the changes on paper. You can always review **Changes** and **History** in the editor.
- Both keep notes and highlights as printable PDF comments. Turn on printing comments in your PDF viewer. Neither option is for redacting confidential information.
- **Retyped copy** lays out the edited text and figures again in your chosen order. **Retyped copy with edit history** includes the edits, notes and a summary. Moving blocks changes only these two copies.

### Where things are kept

| What | Where |
|---|---|
| Your documents | `%LOCALAPPDATA%\Scan Editor\documents` |
| The reading tools (downloaded once) | `%LOCALAPPDATA%\Scan Editor\engines` |
| Recent activity, for **Send feedback** | `%LOCALAPPDATA%\Scan Editor\recent.log` |

Nothing is sent anywhere unless you choose **Send feedback** and email the report yourself.

## For developers

Build instructions for Windows, macOS and Linux, the test setup and the model details are in [desktop/README.md](desktop/README.md).
