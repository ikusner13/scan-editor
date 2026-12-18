// Scan editor front end. Plain JS, no build step.
//
// The OCR result (ocr.units) is the baseline and is never changed. Each unit is one paragraph,
// title or table cell. state.units[id].html is its current HTML: text, <mark class="note"> for
// highlights and notes, <span class="doubt"> for words the second engine read differently.
// "What changed" is always worked out by diffing the current text against the baseline, so it
// cannot drift; state.log additionally records each edit with a time.

const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const norm = (s) => s.replace(/\s+/g, " ").trim();
const now = () => new Date().toISOString();
const fmtTime = (iso) => new Date(iso).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
const ENGINE_NAMES = { tesseract: "Tesseract", apple: "Apple Vision (built into macOS)", paddle: "PaddleOCR-VL 1.8", glm: "GLM-OCR", deepseek: "DeepSeek-OCR-2", oxr: "OXR-1.0" };

let ocr = null;    // server's OCR result, read-only
let state = null;  // current text, notes, log
let view = "edit";
let baseline = {}; // unit id -> original text
let lastText = {}; // unit id -> text at the last log entry
let saveTimer = null;

// ---------- word diff ----------

function diffWords(a, b) {
  const A = a ? a.split(" ") : [], B = b ? b.split(" ") : [];
  const n = A.length, m = B.length;
  const dp = Array.from({ length: n + 1 }, () => new Int32Array(m + 1));
  for (let i = n - 1; i >= 0; i--)
    for (let j = m - 1; j >= 0; j--)
      dp[i][j] = A[i] === B[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
  const out = [];
  const push = (op, w) => (out.length && out.at(-1).op === op ? (out.at(-1).text += " " + w) : out.push({ op, text: w }));
  let i = 0, j = 0;
  while (i < n && j < m) {
    if (A[i] === B[j]) { push("eq", A[i]); i++; j++; }
    else if (dp[i + 1][j] >= dp[i][j + 1]) push("del", A[i++]);
    else push("ins", B[j++]);
  }
  while (i < n) push("del", A[i++]);
  while (j < m) push("ins", B[j++]);
  return out;
}

const DIFF_TAG = { del: "del", ins: "ins" };

function redline(a, b) {
  return diffWords(a, b).map((p) => {
    const tag = DIFF_TAG[p.op];
    return tag ? `<${tag} class="chg">${esc(p.text)}</${tag}>` : esc(p.text);
  }).join(" ");
}

function describeLog(l) {
  if (l.kind === "note") return `Note: ${esc(l.after)}`;
  if (l.kind === "undo") return `Undid change: ${redline(l.before, l.after)}`;
  if (l.kind === "checked") return `Marked “${esc(l.after)}” as read correctly`;
  return redline(l.before, l.after);
}

// ---------- unit helpers ----------

function unitEl(id) { return $(`.unit[data-id="${id}"]`); }

function currentText(id) {
  const el = unitEl(id);
  if (el && view === "edit") return norm(el.textContent);
  const tmp = document.createElement("div");
  tmp.innerHTML = state.units[id].html;
  return norm(tmp.textContent);
}

function where(id) {
  const m = id.match(/^p(\d+)b(\d+)(?:r(\d+)c(\d+))?$/);
  const page = +m[1], block = ocr.pages[page - 1].blocks[+m[2]];
  const pg = ocr.pages.length > 1 ? `Page ${page}, ` : "";
  if (m[3] !== undefined) return `${pg}table row ${+m[3] + 1}, column ${+m[4] + 1}`;
  const nth = ocr.pages[page - 1].blocks.slice(0, +m[2] + 1).filter((b) => b.type !== "table").length;
  return `${pg}${block.type === "title" ? "title" : "paragraph " + nth}`;
}

function changedIds() { return ocr.units.map((u) => u.id).filter((id) => currentText(id) !== baseline[id]); }

// ---------- rendering ----------

function renderDoc() {
  const doc = $("#doc");
  doc.classList.toggle("readonly", view !== "edit");
  const parts = [];
  ocr.pages.forEach((page, pi) => {
    const p = pi + 1;
    if (pi > 0) parts.push(`<div class="pagebreak"><span>Page ${p}</span></div>`);
    page.blocks.forEach((b, bi) => {
      const body = (id) => (view === "edit" ? state.units[id].html : redline(baseline[id], currentText(id)));
      const attrs = (id) => `class="unit" data-id="${id}" data-block="p${p}b${bi}" ${view === "edit" ? 'contenteditable="true" spellcheck="true"' : ""}`;
      if (b.type === "table") {
        const rows = [];
        for (let r = 0; r < b.rows; r++) {
          const cells = [];
          for (let c = 0; c < b.cols; c++) {
            const id = `p${p}b${bi}r${r}c${c}`;
            cells.push(state.units[id] ? `<td ${attrs(id)}>${body(id)}</td>` : "<td></td>");
          }
          rows.push(`<tr>${cells.join("")}</tr>`);
        }
        parts.push(`<table data-block="p${p}b${bi}">${rows.join("")}</table>`);
      } else {
        const id = `p${p}b${bi}`, tag = b.type === "title" ? "h2" : "p";
        parts.push(`<${tag} ${attrs(id)}>${body(id)}</${tag}>`);
      }
    });
  });
  doc.innerHTML = parts.join("");
  markChanged();
}

function renderScans() {
  $("#scans").innerHTML = ocr.pages.map((page, pi) => {
    const boxes = page.blocks.map((b, bi) => b.bbox ? (() => {
      const [x, y, w, h] = b.bbox;
      const pct = (v, t) => ((v / t) * 100).toFixed(2) + "%";
      return `<div class="box" data-block="p${pi + 1}b${bi}" style="left:${pct(x - 6, page.width)};top:${pct(y - 6, page.height)};width:${pct(w + 12, page.width)};height:${pct(h + 12, page.height)}"></div>`;
    })() : "").join("");
    return `<div class="scan"><img src="/api/docs/${ocr.id}/image/${page.image}" alt="Scanned page ${pi + 1}">${boxes}</div>`;
  }).join("");
}

function markChanged() {
  for (const el of $$(".unit")) el.classList.toggle("changed", currentText(el.dataset.id) !== baseline[el.dataset.id]);
}

function item({ where: w, when, what, actions = [], onClick }) {
  const div = document.createElement("div");
  div.className = "item";
  div.innerHTML = `<div class="where"><span>${esc(w)}</span><span>${when ? esc(fmtTime(when)) : ""}</span></div><div class="what">${what}</div>` +
    (actions.length ? `<div class="actions">${actions.map((a, i) => `<button data-i="${i}">${esc(a.label)}</button>`).join("")}</div>` : "");
  div.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-i]");
    if (b) { e.stopPropagation(); actions[+b.dataset.i].run(); } else if (onClick) onClick();
  });
  return div;
}

function renderSide() {
  const changes = changedIds();
  const lastEdit = (id) => [...state.log].reverse().find((l) => l.unit === id)?.at;
  const tc = $("#tab-changes");
  tc.replaceChildren(...(changes.length ? changes.map((id) => item({
    where: where(id), when: lastEdit(id), what: redline(baseline[id], currentText(id)),
    actions: [{ label: "Undo this change", run: () => revert(id) }], onClick: () => focusUnit(id),
  })) : [Object.assign(document.createElement("div"), { className: "empty", textContent: "No changes yet. Click into the text to edit it; every change shows up here." })]));
  $("#n-changes").textContent = changes.length;

  const tn = $("#tab-notes");
  tn.replaceChildren(...(state.notes.length ? state.notes.map((n) => item({
    where: where(n.unit), when: n.at,
    what: `<div class="quote">${esc(n.quote)}</div>${n.text ? esc(n.text) : '<span class="empty">Highlight</span>'}`,
    actions: [{ label: "Remove", run: () => removeNote(n.id) }], onClick: () => flashNote(n.id),
  })) : [Object.assign(document.createElement("div"), { className: "empty", textContent: "Select text, then press Highlight or Add note." })]));
  $("#n-notes").textContent = state.notes.length;

  const doubts = [];
  for (const u of ocr.units) {
    const tmp = document.createElement("div");
    tmp.innerHTML = state.units[u.id].html;
    $$(".doubt", tmp).forEach((d, k) => doubts.push({ id: u.id, k, word: d.textContent, alt: d.dataset.alt }));
  }
  const tk = $("#tab-check");
  const checkerName = ENGINE_NAMES[ocr.checker] || ocr.checker;
  tk.replaceChildren(...(doubts.length ? doubts.map((d) => item({
    where: where(d.id), what: `<b>${esc(d.word)}</b>, but ${esc(checkerName)} ${esc(d.alt)}`,
    actions: [{ label: "It's right", run: () => clearDoubt(d.id, d.k) }], onClick: () => focusUnit(d.id),
  })) : [Object.assign(document.createElement("div"), { className: "empty", textContent: ocr.checker ? "Both readings agree everywhere, or you have checked every flagged word." : "No second read was done for this document." })]));
  $("#n-check").textContent = doubts.length;

  const tl = $("#tab-log");
  tl.replaceChildren(...(state.log.length ? [...state.log].reverse().map((l) => item({
    where: where(l.unit), when: l.at,
    what: describeLog(l),
    onClick: () => focusUnit(l.unit),
  })) : [Object.assign(document.createElement("div"), { className: "empty", textContent: `Read with ${ENGINE_NAMES[ocr.engine] || ocr.engine} on ${fmtTime(ocr.created)}. Nothing edited since.` })]));
}

function refresh() { markChanged(); renderSide(); }

// ---------- editing ----------

function save() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => fetch(`/api/docs/${ocr.id}`, { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify(state) }), 400);
}

function captureUnit(id) {
  const el = unitEl(id);
  if (!el) return;
  state.units[id].html = el.innerHTML;
  save();
}

function logEdit(id, kind = "edit") {
  const after = currentText(id), before = lastText[id] ?? baseline[id];
  if (after === before && kind === "edit") return;
  state.log.push({ unit: id, kind, before, after, at: now() });
  lastText[id] = after;
  save();
}

function revert(id) {
  const before = currentText(id);
  state.units[id].html = esc(baseline[id]);
  state.notes = state.notes.filter((n) => n.unit !== id);
  state.log.push({ unit: id, kind: "undo", before, after: baseline[id], at: now() });
  lastText[id] = baseline[id];
  save();
  renderDoc();
  renderSide();
}

function clearDoubt(id, k) {
  const tmp = document.createElement("div");
  tmp.innerHTML = state.units[id].html;
  const d = $$(".doubt", tmp)[k];
  if (!d) return;
  state.log.push({ unit: id, kind: "checked", before: d.textContent, after: d.textContent, at: now() });
  d.replaceWith(...d.childNodes);
  state.units[id].html = tmp.innerHTML;
  save();
  if (view === "edit") unitEl(id).innerHTML = state.units[id].html;
  renderSide();
}

function focusUnit(id) {
  const el = unitEl(id);
  if (!el) return;
  el.scrollIntoView({ block: "center", behavior: "smooth" });
  if (view === "edit") el.focus();
  litBlock(el.dataset.block, true);
  setTimeout(() => litBlock(el.dataset.block, false), 1500);
}

function litBlock(block, on) {
  $$(`[data-block="${block}"]`).forEach((el) => el.classList.toggle("lit", on));
  const box = $(`.box[data-block="${block}"]`);
  if (on && box) box.scrollIntoView({ block: "nearest", behavior: "smooth" });
}

// ---------- highlights and notes ----------

let pendingRange = null;

// A selection's container is a text node when dragging, but the unit element itself after a triple-click.
function closestUnit(node) {
  return (node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement)?.closest(".unit");
}

function selectionInUnit() {
  const sel = getSelection();
  if (!sel.rangeCount || sel.isCollapsed) return null;
  const r = sel.getRangeAt(0);
  const a = closestUnit(r.startContainer), b = closestUnit(r.endContainer);
  if (!a || a !== b) return null;
  return r;
}

function wrapRange(range, noteId, hasText) {
  const mark = document.createElement("mark");
  mark.className = "note" + (hasText ? " has-text" : "");
  mark.dataset.note = noteId;
  mark.appendChild(range.extractContents());
  range.insertNode(mark);
  return mark;
}

function addNote(withText) {
  if (view !== "edit") return toast("Switch to Edit to add highlights and notes.");
  const range = selectionInUnit();
  if (!range) return toast("Select some text inside one paragraph or table cell first.");
  if (!withText) return createNote(range, "");
  pendingRange = range.cloneRange();
  const rect = range.getBoundingClientRect();
  const dlg = $("#note-dialog");
  dlg.style.left = Math.min(rect.left, innerWidth - 320) + "px";
  dlg.style.top = rect.bottom + 8 + "px";
  dlg.hidden = false;
  $("#note-text").value = "";
  $("#note-text").focus();
}

function createNote(range, text) {
  const unit = closestUnit(range.startContainer);
  const quote = norm(range.toString());
  const id = "n" + Date.now().toString(36);
  wrapRange(range, id, !!text);
  state.notes.push({ id, unit: unit.dataset.id, quote, text, at: now() });
  state.log.push({ unit: unit.dataset.id, kind: "note", before: "", after: text ? `“${quote}”: ${text}` : `highlighted “${quote}”`, at: now() });
  captureUnit(unit.dataset.id);
  getSelection().removeAllRanges();
  renderSide();
}

function removeNote(noteId) {
  const n = state.notes.find((x) => x.id === noteId);
  state.notes = state.notes.filter((x) => x.id !== noteId);
  const tmp = document.createElement("div");
  tmp.innerHTML = state.units[n.unit].html;
  $$(`mark[data-note="${noteId}"]`, tmp).forEach((m) => m.replaceWith(...m.childNodes));
  state.units[n.unit].html = tmp.innerHTML;
  if (view === "edit") unitEl(n.unit).innerHTML = state.units[n.unit].html;
  save();
  renderSide();
}

function flashNote(noteId) {
  if (view !== "edit") setView("edit");
  const m = $(`mark[data-note="${noteId}"]`);
  if (!m) return;
  m.scrollIntoView({ block: "center", behavior: "smooth" });
  m.classList.add("flash");
  setTimeout(() => m.classList.remove("flash"), 1200);
}

// ---------- PDF export ----------

function exportHtml(kind) {
  const notes = state.notes.map((n, i) => ({ ...n, num: i + 1 }));
  const blocks = [];
  ocr.pages.forEach((page, pi) => {
    const p = pi + 1;
    page.blocks.forEach((b, bi) => {
      const body = (id) => {
        if (kind === "redline") return redline(baseline[id], currentText(id));
        const tmp = document.createElement("div");
        tmp.innerHTML = state.units[id].html;
        $$(".doubt", tmp).forEach((d) => d.replaceWith(...d.childNodes));
        $$("mark.note", tmp).forEach((m) => {
          const n = notes.find((x) => x.id === m.dataset.note);
          m.removeAttribute("class");
          if (n?.text) m.insertAdjacentHTML("afterend", `<sup>${n.num}</sup>`);
        });
        return tmp.innerHTML;
      };
      if (b.type === "table") {
        let rows = "";
        for (let r = 0; r < b.rows; r++) {
          let cells = "";
          for (let c = 0; c < b.cols; c++) {
            const id = `p${p}b${bi}r${r}c${c}`;
            cells += state.units[id] ? `<td>${body(id)}</td>` : "<td></td>";
          }
          rows += `<tr>${cells}</tr>`;
        }
        blocks.push(`<table>${rows}</table>`);
      } else {
        const tag = b.type === "title" ? "h1" : "p";
        blocks.push(`<${tag}>${body(`p${p}b${bi}`)}</${tag}>`);
      }
    });
  });

  const written = notes.filter((n) => n.text);
  const notesHtml = written.length
    ? `<section class="notes"><h3>Notes</h3><ol>${written.map((n) => `<li value="${n.num}"><i>“${esc(n.quote)}”</i>: ${esc(n.text)}</li>`).join("")}</ol></section>` : "";

  const changes = changedIds();
  const changeLog = kind === "redline"
    ? `<section class="log"><h3>Summary of changes from the scanned original</h3>${changes.length ? `<table><tr><th>Where</th><th>Change</th></tr>${changes.map((id) => `<tr><td>${esc(where(id))}</td><td>${redline(baseline[id], currentText(id))}</td></tr>`).join("")}</table>` : "<p>No changes.</p>"}
       <p class="meta">Scanned text read by ${esc(ENGINE_NAMES[ocr.engine] || ocr.engine)} on ${esc(fmtTime(ocr.created))}. ${state.log.filter((l) => l.kind === "edit").length} edits recorded. Deleted text is struck through in red; added text is underlined in green.</p></section>` : "";

  const scans = $("#with-scan").checked
    ? ocr.pages.map((p, i) => `<section class="scanpage"><p class="meta">Original scan, page ${i + 1}</p><img src="${location.origin}/api/docs/${ocr.id}/image/${p.image}"></section>`).join("") : "";

  return `<!doctype html><html><head><meta charset="utf-8"><title>${esc(ocr.name)}</title><style>
    @page { size: Letter; margin: 0.9in 1in; }
    body { font: 11.5pt/1.5 Georgia, "Times New Roman", serif; color: #111; }
    h1 { font-size: 17pt; margin: 0 0 10pt; } h3 { font: 600 11pt -apple-system, sans-serif; margin: 18pt 0 6pt; }
    p { margin: 0 0 7pt; } table { border-collapse: collapse; width: 100%; margin: 8pt 0 12pt; }
    td, th { border: 0.75pt solid #777; padding: 3pt 6pt; text-align: left; vertical-align: top; }
    tr:first-child td { background: #eee; font-weight: 600; }
    mark { background: #fff1a8; } sup { font-size: 7.5pt; color: #8a6d00; }
    del { color: #b42318; background: #fde8e6; } ins { color: #0f7a3d; background: #e4f6eb; }
    .notes, .log { border-top: 0.75pt solid #bbb; margin-top: 16pt; font-size: 10pt; }
    .meta { color: #666; font: 9pt -apple-system, sans-serif; }
    .scanpage { page-break-before: always; } .scanpage img { width: 100%; }
    ${kind === "redline" ? ".banner { font: 600 9pt -apple-system, sans-serif; color: #b42318; border: 1pt solid #b42318; padding: 3pt 6pt; display: inline-block; margin-bottom: 12pt; }" : ""}
  </style></head><body>
  ${kind === "redline" ? `<div class="banner">REDLINE: changes from the scanned original are marked</div>` : ""}
  ${blocks.join("\n")}${notesHtml}${changeLog}${scans}</body></html>`;
}

async function downloadPdf(kind) {
  const name = (ocr.name || "document").replace(/\.[^.]+$/, "") + (kind === "redline" ? " (redline).pdf" : " (edited).pdf");
  toast("Making the PDF…");
  const res = await fetch(`/api/docs/${ocr.id}/pdf`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ html: exportHtml(kind), filename: name }) });
  if (!res.ok) return toast("Could not make the PDF.");
  const url = URL.createObjectURL(await res.blob());
  const a = Object.assign(document.createElement("a"), { href: url, download: name });
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}

// ---------- wiring ----------

function setView(v) {
  for (const el of $$(".unit")) if (view === "edit") state.units[el.dataset.id].html = el.innerHTML;
  view = v;
  $("#view-edit").classList.toggle("on", v === "edit");
  $("#view-changes").classList.toggle("on", v === "changes");
  renderDoc();
}

function toast(msg) {
  const t = Object.assign(document.createElement("div"), { className: "toast", textContent: msg });
  document.body.append(t);
  setTimeout(() => t.remove(), 2200);
}

function openDoc(data) {
  ocr = data.ocr;
  state = data.state;
  baseline = Object.fromEntries(ocr.units.map((u) => [u.id, norm(u.text)]));
  lastText = {};
  for (const l of state.log) if (l.kind === "edit" || l.kind === "undo") lastText[l.unit] = l.after;
  view = "edit";
  $("#home").hidden = true;
  $("#editor").hidden = false;
  $("#doc-actions").hidden = false;
  $("#docname").textContent = `${ocr.name} · read by ${ENGINE_NAMES[ocr.engine] || ocr.engine}`;
  history.replaceState(null, "", `#${ocr.id}`);
  renderScans();
  setView("edit");
  renderSide();
}

async function showHome() {
  history.replaceState(null, "", location.pathname);
  $("#home").hidden = false;
  $("#editor").hidden = true;
  $("#doc-actions").hidden = true;
  $("#docname").textContent = "";
  const docs = await (await fetch("/api/docs")).json();
  $("#recent").innerHTML = docs.length
    ? docs.map((d) => `<li><a href="#${d.id}">${esc(d.name)}</a><span>${esc(fmtTime(d.created))}</span></li>`).join("")
    : '<li class="empty">None yet.</li>';
}

async function route() {
  const id = location.hash.slice(1);
  if (!id) return showHome();
  const res = await fetch(`/api/docs/${id}`);
  if (!res.ok) return showHome();
  openDoc(await res.json());
}

async function init() {
  const engines = await (await fetch("/api/engines")).json();
  for (const e of engines) {
    $("#engine").add(new Option(ENGINE_NAMES[e] || e, e, false, e === "paddle"));
    $("#checker").add(new Option(ENGINE_NAMES[e] || e, e, false, e === "apple"));
  }

  $("#upload-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const fd = new FormData();
    fd.append("file", $("#file").files[0]);
    fd.append("engine", $("#engine").value);
    fd.append("checker", $("#checker").value);
    $("#go").disabled = true;
    $("#busy").hidden = false;
    try {
      const res = await fetch("/api/docs", { method: "POST", body: fd });
      if (!res.ok) throw new Error((await res.json()).detail || res.statusText);
      const data = await res.json();
      history.replaceState(null, "", `#${data.ocr.id}`);
      openDoc(data);
    } catch (err) {
      toast("Could not read it: " + err.message);
    } finally {
      $("#go").disabled = false;
      $("#busy").hidden = true;
    }
  });

  const doc = $("#doc");
  doc.addEventListener("input", (e) => {
    const u = e.target.closest(".unit");
    if (!u) return;
    // Retyping a flagged word settles it: the person has looked at it.
    for (const d of $$(".doubt", u)) if (d.textContent !== d.dataset.word) d.replaceWith(...d.childNodes);
    captureUnit(u.dataset.id);
    refresh();
  });
  doc.addEventListener("focusout", (e) => { const u = e.target.closest(".unit"); if (u) { logEdit(u.dataset.id); renderSide(); } });
  doc.addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target.closest(".unit")) { e.preventDefault(); e.target.closest(".unit").blur(); } });
  doc.addEventListener("paste", (e) => {
    if (!e.target.closest(".unit")) return;
    e.preventDefault();
    document.execCommand("insertText", false, norm(e.clipboardData.getData("text/plain")));
  });
  doc.addEventListener("mouseover", (e) => { const u = e.target.closest("[data-block]"); if (u) litBlock(u.dataset.block, true); });
  doc.addEventListener("mouseout", (e) => { const u = e.target.closest("[data-block]"); if (u) litBlock(u.dataset.block, false); });
  doc.addEventListener("mouseover", (e) => { const d = e.target.closest(".doubt"); if (d) d.title = `${ENGINE_NAMES[ocr.checker] || "The second engine"} ${d.dataset.alt}`; });
  $("#scans").addEventListener("click", (e) => {
    const b = e.target.closest(".box");
    if (!b) return;
    const first = $(`.unit[data-block="${b.dataset.block}"]`);
    if (first) focusUnit(first.dataset.id);
  });

  $("#view-edit").onclick = () => setView("edit");
  $("#view-changes").onclick = () => setView("changes");
  $("#hl-btn").onmousedown = (e) => e.preventDefault();
  $("#note-btn").onmousedown = (e) => e.preventDefault();
  $("#hl-btn").onclick = () => addNote(false);
  $("#note-btn").onclick = () => addNote(true);
  $("#note-save").onclick = () => {
    $("#note-dialog").hidden = true;
    if (pendingRange) createNote(pendingRange, $("#note-text").value.trim());
    pendingRange = null;
  };
  $("#note-cancel").onclick = () => { $("#note-dialog").hidden = true; pendingRange = null; };
  $("#pdf-clean").onclick = () => downloadPdf("clean");
  $("#pdf-redline").onclick = () => downloadPdf("redline");
  $("#home-btn").onclick = () => { location.hash = ""; };
  for (const t of $$(".tabs button")) t.onclick = () => {
    $$(".tabs button").forEach((b) => b.classList.toggle("on", b === t));
    $$(".tab").forEach((p) => (p.hidden = p.id !== "tab-" + t.dataset.tab));
  };

  addEventListener("hashchange", route);
  route();
}

init();
