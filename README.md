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

## Using it

**Quick read** is on by default. The app finds the layout and reads the text. For a third step that double-checks the text with a second reader, turn off **Settings → Quick read** before opening a scan. This takes longer and adds a **To check** list. Saved documents keep their original reading mode.

On Windows, Scan Editor shows a tip before and during reading if the laptop is on battery, battery saver is on, or Power mode is below **Best performance**. **Power settings** opens the Windows controls. Reading continues while you make changes.

1. Choose **Open a scan** and pick a PDF, PNG or JPG.
2. The scan is on the left and the editable text is in the middle. Click any text to fix it. Every edit is tracked automatically.
3. If you used both readers, **To check** on the right lists words they disagreed on. Compare each one with the scan and pick the right version. Important numbers, names and dates are still worth checking against the paper.
4. **Save as PDF** gives you a choice:
   - **Clean copy:** the corrected text.
   - **Marked-up copy:** shows what you changed, plus highlights and notes.

Your documents are saved on your computer, in `%LOCALAPPDATA%\Scan Editor\documents`. Reopen them with **Documents**.

## For developers

Build instructions for Windows, macOS and Linux, the test setup and the model details are in [desktop/README.md](desktop/README.md).
