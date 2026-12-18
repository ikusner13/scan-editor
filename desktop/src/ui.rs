use crate::{doc::Unit, state::State};
use rune::{
    Color, Cx, El, ScrollSpec, Span, TextDecoration, Tx, col, el, row, text, text_input,
    tok::{TextStyle, type_},
};
use similar::ChangeTag;

const INK: u32 = 0x19313c;
const MUTED: u32 = 0x516873;
const TEAL: u32 = 0x006a61;
const PAPER: u32 = 0xffffff;
const LINE: u32 = 0xd9e2e4;
const BG: u32 = 0xeff3f4;
fn c(rgb: u32) -> Color {
    Color::srgb(rgb)
}
fn label(s: impl Into<String>) -> El {
    text(s.into())
        .font(TextStyle::new(14., 450.).lh(20.))
        .color(c(MUTED))
}
fn button(
    key: &str,
    name: impl Into<String>,
    on: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let name = name.into();
    row()
        .key(key.to_owned())
        .role("button")
        .label(name.clone())
        .focusable(true)
        .hit()
        .px(11.)
        .h(32.)
        .radius(7.)
        .center()
        .fill(c(if on { TEAL } else { BG }))
        .child(
            text(name)
                .font(type_::TITLE)
                .color(c(if on { PAPER } else { INK })),
        )
        .on_press(action)
}
use crate::state::Job;
fn bar(ratio: f32) -> El {
    el().w(616.).h(10.).radius(5.).fill(c(LINE)).child(
        el().w(616. * ratio.clamp(0., 1.))
            .h(10.)
            .radius(5.)
            .fill(c(TEAL)),
    )
}
fn checkbox(key: &str, name: &str, on: bool, action: impl Fn(&mut State) + 'static) -> El {
    row()
        .key(key.to_owned())
        .role("checkbox")
        .label(name.to_owned())
        .focusable(true)
        .hit()
        .items_center()
        .gap(10.)
        .child(
            el().size(22., 22.)
                .radius(5.)
                .border(2., c(if on { TEAL } else { MUTED }))
                .fill(c(if on { TEAL } else { PAPER }))
                .center()
                .child(
                    text(if on { "✓" } else { "" })
                        .font(type_::TITLE)
                        .color(c(PAPER)),
                ),
        )
        .child(
            text(name.to_owned())
                .font(TextStyle::new(16., 600.))
                .color(c(INK)),
        )
        .on_press(action)
}
fn heading(title: &str) -> El {
    text(title.to_owned())
        .font(TextStyle::new(25., 650.).lh(33.))
        .color(c(INK))
        .wrap()
}
fn panel(title: &str) -> El {
    col()
        .w(680.)
        .padding(32.)
        .radius(16.)
        .gap(16.)
        .fill(c(PAPER))
        .child(
            text("SCAN EDITOR")
                .font(TextStyle::new(13., 700.))
                .color(c(TEAL)),
        )
        .child(heading(title))
}
fn screen(content: El) -> El {
    col()
        .w_full()
        .h_full()
        .fill(c(BG))
        .scroll(ScrollSpec::default())
        .items_center()
        .pt(44.)
        .pb(36.)
        .child(content)
}
fn details(mut p: El, s: &State, value: &str) -> El {
    p = p.child(row().child(button(
        "details",
        if s.details { "Hide details" } else { "Details" },
        false,
        |s| s.details = !s.details,
    )));
    if s.details {
        p = p.child(label(value).wrap())
    }
    p
}
pub fn error_message(job: &Job, error: &str) -> &'static str {
    let lower = error.to_lowercase();
    if [
        "space left",
        "disk full",
        "disk is full",
        "os error 112",
        "os error 28",
        "not enough space",
    ]
    .iter()
    .any(|v| lower.contains(v))
    {
        "There isn’t enough room on this computer. Free up disk space and try again."
    } else if matches!(job, Job::Setup)
        && [
            "network",
            "dns",
            "resolve",
            "connect",
            "timed out",
            "offline",
        ]
        .iter()
        .any(|v| lower.contains(v))
    {
        "This computer couldn’t reach the internet. Check that you’re online, then try again."
    } else if lower.contains("checksum") {
        "A download was damaged. Check your internet connection and try again."
    } else if lower.contains("missing local file") {
        "A reading tool is missing. Restore it from a backup, then try again. Details shows the missing file."
    } else {
        match job {
            Job::Collection | Job::QuickRead | Job::Tips => {
                "The setting couldn’t be saved. Check that this computer allows saving files and try again."
            }
            Job::Delete => {
                "Some saved corrections couldn’t be deleted. Close any open copies and try again."
            }
            Job::Archive => {
                "The ZIP file couldn’t be saved. Check that you have saved corrections and choose a writable folder."
            }
            Job::Correction(_, _) => {
                "Your document is saved. The extra copy for improving reading couldn’t be saved. Check that the original scan is available, then try again."
            }
            Job::Setup => {
                "Setup couldn’t finish. Check your internet connection and make sure you can save files on this computer."
            }
            Job::Save => {
                "Your latest edits couldn’t be saved. Keep this document open, check disk space and try again."
            }
            Job::Import(_) => {
                "We couldn’t read this scan. Check that the file opens and the text is visible. Try again or choose another scan."
            }
            Job::Open(_) => {
                "We couldn’t open this document. Check that the original pages are still in your documents folder."
            }
            Job::Export(_) => {
                "The PDF couldn’t be saved. Close any open copy and try saving in another folder."
            }
            Job::Folder(_) => "The folder couldn’t be opened. Check that it’s still available.",
        }
    }
}
fn problem(s: &State, error: &str) -> El {
    let msg = error_message(&s.job, error);
    let mut buttons = row()
        .gap(10.)
        .child(button("retry", "Try again", true, State::retry));
    if !matches!(s.job, Job::Setup | Job::Save) {
        buttons = buttons.child(button("back", "Go back", false, |s| s.problem = None))
    }
    screen(details(
        panel("Something needs your attention")
            .child(label(msg).wrap())
            .child(buttons.child(feedback_button())),
        s,
        error,
    ))
}
fn power_hint(panel: El, s: &State) -> El {
    let Some(hint) = s.power.hint() else {
        return panel;
    };
    panel.child(
        row()
            .w_full()
            .items_center()
            .gap(10.)
            .child(label(hint).wrap())
            .child(el().grow(1.))
            .child(button("power-settings", "Power settings", false, |_| {
                crate::power::settings()
            })),
    )
}
fn working(s: &State) -> El {
    let elapsed = s.started.map_or(0, |t| t.elapsed().as_secs());
    let timer = label(format!(
        "Time elapsed   {}:{:02}",
        elapsed / 60,
        elapsed % 60
    ));
    if !matches!(s.job, Job::Setup) {
        let mut p = panel(&s.status);
        if !s.step.is_empty() {
            p = p.child(
                text(s.step.clone())
                    .font(TextStyle::new(16., 600.))
                    .color(c(INK))
                    .wrap(),
            )
        }
        if let Some((done, total)) = s.part {
            p = p.child(bar(done as f32 / total.max(1) as f32)).child(
                row()
                    .w_full()
                    .child(label(format!("Part {done} of {total}")).color(c(TEAL)))
                    .child(el().grow(1.))
                    .child(timer),
            )
        } else {
            p = p.child(timer)
        }
        if matches!(s.job, Job::Import(_)) {
            p = power_hint(p, s);
        }
        if matches!(s.job, Job::Import(_) | Job::Open(_)) {
            p = p
                .child(label("Your original file stays unchanged."))
                .child(row().child(button("cancel-read", "Cancel", false, State::cancel)))
        }
        return screen(p);
    }
    let state = &s.setup_progress;
    let (summary, ratio) = state.summary();
    let mut p=panel("Setting up Scan Editor (one time only)")
        .child(label("We’re downloading reading tools to this computer so you can work offline afterwards, and your documents never leave this computer.").wrap())
        .child(bar(ratio))
        .child(row().child(text(summary).color(c(TEAL)).font(type_::TITLE)).child(el().grow(1.)).child(timer));
    for (i, title) in [
        "Reading tools",
        "Page layout model",
        "Main reader",
        "Second reader for double-checking",
        "Checking the downloads are intact",
    ]
    .iter()
    .enumerate()
    {
        let done = i < 4 && state.total[i] == state.done[i];
        let active = state.step == i && !done;
        let status = if done {
            "Done".into()
        } else if !active {
            "Waiting".into()
        } else if i == 4 {
            "Checking…".into()
        } else {
            format!(
                "Downloading · {} of {} MB",
                state.done[i] / 1_000_000,
                state.total[i].div_ceil(1_000_000)
            )
        };
        p = p.child(
            row()
                .w_full()
                .items_center()
                .gap(12.)
                .child(el().size(10., 10.).radius(5.).fill(c(if active {
                    0xd67b21
                } else if done {
                    TEAL
                } else {
                    LINE
                })))
                .child(text(*title).font(TextStyle::new(15., 500.)).color(c(INK)))
                .child(el().grow(1.))
                .child(label(status).color(c(if active || done { TEAL } else { MUTED }))),
        )
    }
    p=p.child(el().w_full().h(1.).fill(c(LINE)))
       .child(label("You can close the app. Completed files are kept. The unfinished file starts over next time.").wrap())
       .child(row().gap(12.).child(label("Open a scan (available after setup)").padding(10.).radius(7.).fill(c(BG))));
    screen(details(p, s, &state.file))
}
fn export_options(s: &State) -> El {
    use crate::pdf::Copy;
    let choice = |key: &str, name: &str, about: &str, kind: Copy| {
        row()
            .w_full()
            .items_center()
            .gap(16.)
            .padding(14.)
            .radius(10.)
            .border(1., c(LINE))
            .child(
                col()
                    .grow(1.)
                    .gap(4.)
                    .child(
                        text(name.to_owned())
                            .font(TextStyle::new(16., 600.))
                            .color(c(INK)),
                    )
                    .child(label(about.to_owned()).wrap()),
            )
            .child(button(key, "Save", kind == Copy::Original, move |s| {
                s.export(kind)
            }))
    };
    let mut panel = panel("Save as PDF")
        .child(choice(
            "original",
            "Original scan with my changes",
            "Match the original print. Changes that won’t fit appear as notes.",
            Copy::Original,
        ))
        .child(choice(
            "original-red",
            "Original scan with changes shown in red",
            "Cross out the old text and show the new wording beside it.",
            Copy::OriginalRed,
        ));
    if s.doc.units.iter().any(|u| {
        (!u.notes.is_empty() || u.edits().iter().any(|e| !e.fix))
            && (u.words.is_empty() || u.words.iter().any(|w| !w.exact))
    }) {
        panel = panel
            .child(label("If the position is uncertain, check the notes before sharing.").wrap());
    }
    screen(
        panel
            .child(label("Make a new layout instead"))
            .child(choice(
                "clean",
                "Retyped copy",
                "Rearrange the text and figures in your chosen order.",
                Copy::Clean,
            ))
            .child(choice(
                "red-pdf",
                "Retyped copy with edit history",
                "Include edits, notes and a summary in the new layout.",
                Copy::Marked,
            ))
            .child(row().child(button("back", "Cancel", false, |s| s.options = false))),
    )
}
fn settings(s: &State) -> El {
    if s.confirm_delete {
        return screen(panel("Delete all saved corrections?")
            .child(label("This permanently removes the saved scan images and corrections used for improving reading. Your documents, edit history and any copies you exported stay where they are.").wrap())
            .child(row().gap(12.).child(button("keep","Keep corrections",true,|s|s.confirm_delete=false))
            .child(button("confirm-delete","Delete saved corrections",false,State::delete_corrections))));
    }
    let mut p=panel("Settings")
        .child(label("Editing").color(c(TEAL)))
        .child(checkbox("show-hint","Show editing tips",!s.hide_hint,State::toggle_hint))
        .child(label("Shows a one-line reminder about editing when you open a document.").wrap())
        .child(el().w_full().h(1.).fill(c(LINE)))
        .child(label("Reading and privacy").color(c(TEAL)))
        .child(checkbox("quick-read","Quick read",!s.quick_read_off,State::toggle_quick_read))
        .child(label("Skips the second reader. To check can still flag possible decimal or digit errors in the scan.").wrap())
        .child(checkbox("collect","Save my corrections to improve reading later",!s.collection_off,State::toggle_collection))
        .child(label("Saves reading fixes and confirmed words with the scan area on this computer. Content changes are excluded.").wrap());
    if s.correction_count == 0 {
        p = p.child(label(if s.status == "Saved corrections deleted" {
            "Saved corrections deleted."
        } else {
            "No saved corrections yet."
        }))
    } else {
        p = p
            .child(label(format!(
                "Saved corrections on this computer   ·   {}",
                s.correction_count
            )))
            .child(
                row()
                    .gap(10.)
                    .child(button(
                        "zip",
                        "Export corrections…",
                        false,
                        State::export_corrections,
                    ))
                    .child(button("delete", "Delete saved corrections", false, |s| {
                        s.confirm_delete = true
                    })),
            )
            .child(
                label("The ZIP file includes parts of your scans. Save it somewhere private.")
                    .wrap(),
            )
    }
    screen(p.child(row().child(button("done", "Done", true, |s| s.settings = false))))
}
fn home(s: &State) -> El {
    let mut list = col()
        .w(600.)
        .gap(12.)
        .padding(28.)
        .radius(14.)
        .fill(c(PAPER))
        .child(
            text("Scan Editor")
                .font(TextStyle::new(28., 600.))
                .color(c(INK)),
        )
        .child(
            text("Open a scan to edit the text and check it against the original.")
                .font(type_::BODY)
                .color(c(MUTED)),
        )
        .child(
            row()
                .child(button("choose", "Open a scan", true, State::choose))
                .gap(14.)
                .items_center()
                .child(label("PNG, JPG or PDF"))
                .child(el().grow(1.))
                .child(feedback_button())
                .child(button("settings", "Settings", false, State::settings_view)),
        )
        .child(label(s.status.clone()).wrap());
    list = power_hint(list, s)
        .child(el().w_full().h(1.).fill(c(LINE)))
        .child(text("Recent documents").font(type_::TITLE).color(c(INK)));
    if s.recent.is_empty() {
        list = list.child(label("Documents you open will appear here."))
    }
    for (i, (path, name)) in s.recent.iter().enumerate() {
        let path = path.clone();
        list = list.child(button(
            &format!("recent-{i}"),
            name.clone(),
            false,
            move |s| s.open(path.clone()),
        ));
    }
    col()
        .w_full()
        .h_full()
        .items_center()
        .pt(78.)
        .fill(c(BG))
        .scroll(ScrollSpec::default())
        .child(list)
}
fn redline(u: &Unit) -> El {
    let mut value = String::new();
    let mut spans = vec![];
    let mut strikes = vec![];
    let mut last = ChangeTag::Equal;
    for (tag, word) in u.diff() {
        if last == ChangeTag::Delete && tag == ChangeTag::Insert {
            value.push(' ')
        }
        let start = value.len();
        value.push_str(&word);
        let span = Span::new(start, value.len());
        match tag {
            ChangeTag::Delete => {
                spans.push(span.color(c(0xb62240)).bg(c(0xffe8eb), 0.));
                strikes.push((start, value.len(), Some(c(0xb62240))))
            }
            ChangeTag::Insert => {
                spans.push(span.underline(c(TEAL)).color(c(TEAL)).bg(c(0xdaf7e9), 0.))
            }
            _ => {}
        }
        last = tag;
    }
    text(value)
        .color(c(INK))
        .spans(spans)
        .strikes(strikes)
        .wrap()
}
fn unit(s: &State, i: usize, width: f32) -> El {
    let u = &s.doc.units[i];
    let style = if u.title {
        TextStyle::new(19., 600.).lh(26.)
    } else if u.cell.is_some() {
        type_::BODY.lh(18.)
    } else {
        TextStyle::new(14., 400.).lh(21.)
    };
    let mut field = if s.red {
        redline(u).font(style)
    } else {
        let mut field = text_input(&s.fields[i], style)
            .color(c(INK))
            .spellcheck(false)
            .on_edit(move |s: &mut State| &mut s.fields[i])
            .on_input_key(move |s: &mut State, ev, _| {
                if let rune::Key::Text(typed) = &ev.key
                    && !typed.is_empty()
                    && s.fields[i].selected() == typed
                {
                    let (a, b) = s.fields[i].range();
                    if let Some(j) = s.doc.units[i].flags.iter().position(|f| f.range == (a..b)) {
                        s.check(i, j);
                    }
                }
                false
            })
            .on_input_change(move |s: &mut State, _| s.edit(i))
            .on_focus_change(move |s: &mut State, focused, tx| {
                if !focused {
                    s.fixing = None;
                }
                if focused {
                    s.active = Some(i);
                    reveal(s, i, tx)
                }
            })
            .on_input_selection(move |s: &mut State, tx| {
                s.active = Some(i);
                if let Some((id, range)) = &s.fixing {
                    let (a, b) = s.fields[i].range();
                    if i != *id || a < range.start || b > range.end {
                        s.fixing = None;
                    }
                }
                reveal(s, i, tx)
            })
            .spans(
                u.notes
                    .iter()
                    .map(|n| Span::new(n.range.start, n.range.end).bg(c(0xffe594), 0.))
                    .collect::<Vec<_>>(),
            );
        for f in &u.flags {
            field = field.text_decoration(
                TextDecoration::underline(f.range.clone())
                    .wavy()
                    .color(c(0xd76a14)),
            )
        }
        field
    };
    if u.cell.is_some() {
        field = field.border(0.5, c(LINE))
    }
    let bg = if u.original != u.text {
        0xe3f6f1
    } else if u.cell.is_some_and(|(r, _)| r == 0) {
        BG
    } else {
        PAPER
    };
    field
        .key(format!("unit-{i}"))
        .label(u.label(i))
        .w(width)
        .min_h(30.)
        .padding(5.)
        .fill(c(bg))
        .on_hover_change(move |s: &mut State, over, tx| {
            if over {
                s.hover = Some(i);
                reveal(s, i, tx)
            } else if s.hover == Some(i) {
                s.hover = None
            }
        })
}
fn reveal(s: &State, i: usize, tx: &mut Tx) {
    reveal_at(s, i, s.fields[i].range().0, tx)
}
fn reveal_at(s: &State, i: usize, offset: usize, tx: &mut Tx) {
    if let Some(u) = s.doc.units.get(i).filter(|u| u.bbox.is_some()) {
        tx.scroll_center_unless_visible_in("scans", format!("mark-{i}-{}", u.section(offset)))
    }
}
fn document(s: &State, width: f32) -> El {
    let mut body = col()
        .key("paper")
        .w(width)
        .h_full()
        .scroll(ScrollSpec::default())
        .fill(c(PAPER))
        .padding(18.);
    let inner = width - 36.;
    let units = &s.doc.units;
    let mut previous = None;
    for block in s.doc.display() {
        let mut i = block.start;
        while i < block.end {
            let u = &units[i];
            if previous != Some(u.page) {
                previous = Some(u.page);
                body = body.child(label(format!("PAGE  {}", u.page + 1)).h(24.))
            }
            if let Some(im) = s.figures.get(&i) {
                body = body.child(
                    el().key(format!("unit-{i}"))
                        .size(inner, inner * im.h / im.w)
                        .pixels(&im.pixels)
                        .hit()
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.active = Some(i);
                            reveal(s, i, tx)
                        }),
                );
                i += 1;
                continue;
            }
            if u.kind == "callouts" {
                body = body.child(label("Diagram labels"))
            }
            if u.furniture() {
                body = body.child(label("Header or footer"))
            }
            if u.cell.is_none() {
                body = body.child(unit(s, i, inner));
                i += 1;
                continue;
            }
            let mut end = i + 1;
            while end < units.len() && units[end].cell.is_some_and(|(_, c)| c > 0) {
                end += 1
            }
            let count = end - i;
            let mut line = row().w(inner);
            for j in i..end {
                let fraction = if count == 5 {
                    [0.12, 0.36, 0.10, 0.20, 0.22][j - i]
                } else {
                    1. / count as f32
                };
                line = line.child(unit(s, j, inner * fraction));
            }
            body = body.child(line);
            i = end;
        }
    }
    body
}
fn scans(s: &State, width: f32) -> El {
    let mut list = col()
        .key("scans")
        .on_scroll_offset_state(move |s: &mut State, pos, tx| {
            let mut y = pos.offset[1] + pos.viewport[1] / 2.;
            for (i, im) in s.scans.iter().enumerate() {
                s.visible_page = i;
                y -= im.h * width / im.w + 12.;
                if y <= 0. {
                    break;
                }
            }
            tx.live_only();
        })
        .w(width)
        .h_full()
        .gap(12.)
        .scroll(ScrollSpec::default());
    let marks = [
        (s.active, true),
        (s.hover.filter(|&h| Some(h) != s.active), false),
    ];
    for (i, im) in s.scans.iter().enumerate() {
        let scale = width / im.w;
        let mut page = el()
            .key(format!("scan-{i}"))
            .size(width, im.h * scale)
            .pixels(&im.pixels);
        for (unit, filled) in marks {
            let Some(unit) = unit else { continue };
            let Some(u) = s.doc.units.get(unit) else {
                continue;
            };
            let (a, b) = s.fields[unit].range();
            let boxes = if filled { u.selection(a..b) } else { u.boxes() };
            for (n, (p, [x, y, w, h])) in boxes.into_iter().enumerate() {
                if p != i {
                    continue;
                }
                let mut mark = el()
                    .key(format!("mark-{unit}-{n}"))
                    .absolute(x as f32 * scale, y as f32 * scale)
                    .size(w as f32 * scale, h as f32 * scale)
                    .border(2., c(TEAL));
                if filled {
                    mark = mark.fill(c(TEAL).alpha(0.12))
                }
                page = page.child(mark);
            }
        }
        list = list.child(page);
    }
    list
}
fn card(i: usize, name: String, offset: usize) -> El {
    col()
        .w_full()
        .padding(12.)
        .gap(7.)
        .radius(8.)
        .fill(c(PAPER))
        .child(
            label(name)
                .hit()
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.active = Some(i);
                    tx.scroll_center(format!("unit-{i}"));
                    reveal_at(s, i, offset, tx)
                }),
        )
}
fn sidebar(s: &State, width: f32) -> El {
    let mut tabs = row().gap(4.);
    let mut list = col()
        .key(format!("list-{}", s.tab))
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(8.)
        .scroll(ScrollSpec::default());
    let flagged = s.doc.units.iter().any(|u| !u.flags.is_empty());
    if s.tab == 2 && flagged {
        list = list
            .child(label("Compare each item with the scan on the left. Check important numbers even if they aren’t listed.").wrap())
    }
    let mut count = 0;
    for (i, u) in s.doc.units.iter().enumerate() {
        let entry = || card(i, u.label(i), 0);
        if s.tab == 0
            && let Some(msg) = s.doc.movement(i)
        {
            count += 1;
            list = list.child(entry().child(label(msg)).child(button(
                &format!("restore-{i}"),
                "Undo move",
                false,
                move |s| s.shift(i, None),
            )));
        }
        match s.tab {
            0 if u.original != u.text => {
                let mut details = entry().child(redline(u));
                let edits = u.edits();
                count += edits.len();
                for (j, e) in edits.iter().enumerate() {
                    let old = e.old.clone();
                    if edits.len() > 1 {
                        details = details.child(
                            label(format!(
                                "{} → {}",
                                &u.original[old.clone()],
                                &u.text[e.new.clone()]
                            ))
                            .wrap(),
                        );
                    }
                    details = details
                        .child(checkbox(
                            &format!("kind-{i}-{j}"),
                            "Reading fix",
                            e.fix,
                            move |s| s.classify(i, old.clone()),
                        ))
                        .child(label(if e.fix {
                            "Searchable text only"
                        } else {
                            "Change · visible on the saved page"
                        }));
                }
                list = list.child(details.child(button(
                    &format!("undo-{i}"),
                    if edits.len() > 1 {
                        "Undo edits in this block"
                    } else {
                        "Undo this edit"
                    },
                    false,
                    move |s| s.undo(i),
                )))
            }
            1 => {
                for (j, n) in u.notes.iter().enumerate() {
                    count += 1;
                    list = list.child(
                        entry()
                            .child(text(n.quote.clone()).wrap().color(c(INK)).fill(c(0xffe594)))
                            .child(label(n.body.clone()).wrap())
                            .child(button(
                                &format!("remove-{i}-{j}"),
                                "Remove",
                                false,
                                move |s| s.remove(i, j),
                            )),
                    )
                }
            }
            2 => {
                for (j, f) in u.flags.iter().enumerate() {
                    count += 1;
                    let word = &u.text[f.range.clone()];
                    let mut actions = row().gap(8.);
                    if let Some(value) = f.replacement.clone() {
                        let range = f.range.clone();
                        actions = actions.child(button(
                            &format!("use-{i}-{j}"),
                            format!("Use “{value}”"),
                            true,
                            move |s| {
                                let mut corrected = s.doc.units[i].text.clone();
                                corrected.replace_range(range.clone(), &value);
                                s.fields[i] = rune::TextEdit::new(&corrected);
                                s.fix(i, range.clone());
                            },
                        ));
                    }
                    list = list.child(
                        card(i, u.label_at(i, f.range.start), f.range.start)
                            .child(
                                text(if f.scan {
                                    format!("Now reads “{word}”. {}.", f.alt)
                                } else {
                                    format!("Now reads “{word}”. The second reader {}.", f.alt)
                                })
                                .font(type_::BODY)
                                .wrap()
                                .color(c(INK)),
                            )
                            .child(
                                actions
                                    .child({
                                        let range = f.range.clone();
                                        row()
                                            .key(format!("fix-{i}-{j}"))
                                            .hit()
                                            .role("button")
                                            .label("Type a fix")
                                            .focusable(true)
                                            .px(12.)
                                            .h(32.)
                                            .radius(7.)
                                            .center()
                                            .fill(c(BG))
                                            .child(
                                                text("Type a fix").color(c(INK)).font(type_::TITLE),
                                            )
                                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                                s.red = false;
                                                s.active = Some(i);
                                                s.fixing = Some((i, range.clone()));
                                                s.fields[i].set_selection(range.start, range.end);
                                                tx.focus(format!("unit-{i}"), false);
                                                tx.scroll_center(format!("unit-{i}"));
                                                reveal(s, i, tx)
                                            })
                                    })
                                    .child(button(
                                        &format!("check-{i}-{j}"),
                                        format!("Keep “{word}”"),
                                        false,
                                        move |s| s.check(i, j),
                                    )),
                            ),
                    )
                }
            }
            _ => {}
        }
    }
    if s.tab == 3 {
        for e in s.doc.log.iter().rev() {
            count += 1;
            list = list.child(
                card(e.unit, format!("{} · {}", e.kind, e.at), 0)
                    .child(label(format!("{} → {}", e.before, e.after)).wrap()),
            )
        }
    }
    for (j, name) in ["Changes", "Notes", "To check", "History"]
        .iter()
        .enumerate()
    {
        if j == 2 && s.doc.quick_read && !flagged && s.tab != 2 {
            continue;
        }
        tabs = tabs.child(button(&format!("tab-{j}"), *name, j == s.tab, move |s| {
            s.tab = j
        }))
    }
    if count == 0 {
        list = list.child(
            label(
                [
                    "Your edits will appear here.",
                    "Select text to highlight it or add a note.",
                    "No items left to check.",
                    "Your edits, notes and checks will appear here in time order.",
                ][s.tab],
            )
            .wrap(),
        )
    }
    col()
        .w(width)
        .h_full()
        .gap(10.)
        .child(tabs)
        .child(label({
            let (one, many) = [
                ("change", "changes"),
                ("note", "notes"),
                ("item to check", "items to check"),
                ("event", "events"),
            ][s.tab];
            format!("{count} {}", if count == 1 { one } else { many })
        }))
        .child(list)
}
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    if let Some(f) = &s.feedback {
        return feedback(s, f);
    }
    if let Some(e) = &s.problem {
        return problem(s, e);
    }
    if s.busy {
        return working(s);
    }
    if let Some(path) = s.saved.clone() {
        return screen(
            panel("Saved on this computer")
                .child(label(path.display().to_string()).wrap())
                .child(
                    row()
                        .gap(12.)
                        .child(button("folder", "Open folder", true, move |s| {
                            s.folder(path.clone())
                        }))
                        .child(button("done", "Done", false, |s| s.saved = None)),
                ),
        );
    }
    if s.settings {
        return settings(s);
    }
    if s.options {
        return export_options(s);
    }
    if s.scans.is_empty() {
        return home(s);
    }
    let w = cx.window_size().0;
    let top = row()
        .w_full()
        .h(58.)
        .px(16.)
        .items_center()
        .gap(8.)
        .fill(c(PAPER))
        .child(button("home", "Documents", false, State::home))
        .child(feedback_button())
        .child(button("edit", "Edit", !s.red, |s| s.red = false))
        .child(button("red", "Show changes", s.red, |s| s.red = true))
        .child(button("highlight", "Highlight", false, |s| {
            s.annotate(false)
        }))
        .child(button("note", "Add note", false, |s| s.annotate(true)))
        .child(button(
            "up",
            if w < 1180. { "Up" } else { "Move block up" },
            false,
            |s| s.move_active(-1),
        ))
        .child(button(
            "down",
            if w < 1180. { "Down" } else { "Move block down" },
            false,
            |s| s.move_active(1),
        ))
        .child(el().grow(1.))
        .child(button("settings", "Settings", false, State::settings_view))
        .child(button("export", "Save as PDF", true, |s| s.options = true));
    let side = 360.;
    let avail = w - side - 56.;
    let left = avail * 0.46;
    let body = row()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(16.)
        .gap(12.)
        .child(scans(s, left))
        .child(document(s, avail - left))
        .child(sidebar(s, side));
    let mut main = col()
        .w_full()
        .h_full()
        .gap(12.)
        .fill(c(BG))
        .child(top)
        .child(
            row()
                .px(16.)
                .items_center()
                .gap(12.)
                .child(text(s.doc.name.clone()).color(c(INK)).font(type_::TITLE))
                .child(label(s.status.clone()).wrap()),
        );
    if s.hint && !s.hide_hint {
        main=main.child(row().px(16.).gap(12.).items_center()
        .child(label("Click text in the middle to edit. Every edit is tracked automatically. Use Changes to restore the original. Select text to highlight or add a note.").wrap())
        .child(button("dismiss","Got it",false,State::toggle_hint)));
    }
    if let Some((i, r)) = &s.pending {
        main = main.child(
            row()
                .px(16.)
                .gap(10.)
                .items_center()
                .child(label(format!(
                    "Note on “{}”",
                    s.doc.units[*i].text[r.clone()]
                        .chars()
                        .take(30)
                        .collect::<String>()
                )))
                .child(
                    text_input(&s.note, type_::BODY)
                        .key("note-body")
                        .label("Note text")
                        .grow(1.)
                        .min_h(34.)
                        .padding(7.)
                        .fill(c(PAPER))
                        .color(c(INK))
                        .on_edit(|s: &mut State| &mut s.note),
                )
                .child(button("save-note", "Save note", true, State::add_note))
                .child(button("cancel", "Cancel", false, |s| s.pending = None)),
        );
    }
    main.child(
        row()
            .px(16.)
            .gap(12.)
            .child(
                label(
                    match s.hover.or(s.active).and_then(|i| s.doc.units.get(i)) {
                        Some(u) if u.boxes().is_empty() => "SCAN · Position unavailable",
                        Some(u) if u.words.iter().any(|w| !w.exact) => {
                            "SCAN · Approximate position"
                        }
                        _ => "ORIGINAL SCAN",
                    },
                )
                .w(left),
            )
            .child(
                label(if s.red {
                    "PREVIEW OF CHANGES"
                } else {
                    "EDITABLE TEXT"
                })
                .w(avail - left),
            )
            .child(label("REVIEW")),
    )
    .child(body)
    .pb(16.)
}

fn feedback_button() -> El {
    button("feedback", "Send feedback", false, crate::feedback::open)
}

fn feedback(s: &State, f: &crate::feedback::Form) -> El {
    use crate::feedback::CATEGORIES;
    let close = |s: &mut State| s.feedback = None;
    if let Some(path) = f.saved.clone() {
        let mut saved = panel("Report saved to Desktop")
            .child(label(path.file_name().unwrap().to_string_lossy()).wrap())
            .child(label(
                "Attach the report from your Desktop and send it to Ian.",
            ));
        if let Some(notice) = f.mail_notice {
            saved = saved.child(label(notice).wrap());
        }
        saved = saved.child(
            row()
                .gap(12.)
                .child(button("folder", "Open folder", true, move |s| {
                    if let Err(e) = State::open_folder(&path) {
                        crate::diagnostics::log(&crate::diagnostics::error(
                            &Job::Folder(path.clone()),
                            &e.to_string(),
                        ));
                        s.feedback.as_mut().unwrap().error =
                            Some("Couldn’t open the folder. Look on your Desktop for the ZIP.");
                    }
                }))
                .child(button("done", "Done", false, close)),
        );
        if let Some(error) = f.error {
            saved = saved.child(label(error).wrap());
        }
        return screen(saved);
    }
    let question = "What went wrong or what would help?";
    let mut form = col()
        .w(506.)
        .gap(12.)
        .child(heading("Send feedback"))
        .child(label(
            "Save a ZIP and open an email draft. You decide whether to send it. Your Desktop may sync the ZIP to the cloud.",
        ).wrap())
        .child(text(question).font(type_::TITLE).color(c(INK)))
        .child(
            text_input(&f.message, type_::BODY)
                .key("message")
                .label(question)
                .w_full()
                .min_h(80.)
                .padding(10.)
                .radius(8.)
                .border(1., c(LINE))
                .color(c(INK))
                .on_edit(|s: &mut State| &mut s.feedback.as_mut().unwrap().message),
        );
    for n in [0, 3] {
        let mut choices = row().gap(6.);
        for (i, &name) in CATEGORIES.iter().enumerate().skip(n).take(3) {
            choices = choices.child(button(
                &format!("category-{i}"),
                name,
                i == f.category,
                move |s| s.feedback.as_mut().unwrap().category = i,
            ));
        }
        form = form.child(choices);
    }
    form = form.child(
        text("Include in the report")
            .font(type_::TITLE)
            .color(c(INK)),
    );
    if f.page.is_some() {
        form = form
            .child(checkbox(
                "include-page",
                "This page of the scan",
                f.scan,
                |s| {
                    let f = s.feedback.as_mut().unwrap();
                    f.scan = !f.scan;
                },
            ))
            .child(label(
                "Contains your document, including the selected region.",
            ))
            .child(checkbox(
                "include-text",
                "The text the app read and my edits to it",
                f.text,
                |s| {
                    let f = s.feedback.as_mut().unwrap();
                    f.text = !f.text;
                },
            ))
            .child(label(
                "Contains document text from this page and joined paragraphs.",
            ));
    }
    form = form
        .child(checkbox(
            "include-tech",
            "Extra troubleshooting details",
            f.technical,
            |s| {
                let f = s.feedback.as_mut().unwrap();
                f.technical = !f.technical;
            },
        ))
        .child(label(
            "Includes the reading tool versions and recent app activity.",
        ));
    if let Some(e) = f.error {
        form = form.child(label(e).wrap());
    }
    form = form.child(
        row()
            .gap(10.)
            .child(
                button("save-report", "Save report", true, crate::feedback::save)
                    .chain_on_press(crate::feedback::handoff),
            )
            .child(button("cancel", "Cancel", false, close)),
    );
    let title = |name: &str| text(name.to_owned()).font(type_::TITLE).color(c(TEAL));
    let mut preview = col()
        .key("preview")
        .w(388.)
        .h(500.)
        .padding(16.)
        .gap(10.)
        .radius(10.)
        .fill(c(BG))
        .scroll(ScrollSpec::default())
        .child(title("Report preview · scroll to see all files"))
        .child(title("summary.txt · also in the email draft"))
        .child(label(f.summary.clone()).wrap())
        .child(title("telemetry.jsonl · always included"))
        .child(
            label(
                "Computer, power, reading times and errors. No scans, filenames or document text.",
            )
            .wrap(),
        )
        .child(title("feedback.json"))
        .child(label(CATEGORIES[f.category]))
        .child(label(f.location.clone()).wrap())
        .child(label(f.message.text.clone()).wrap());
    if f.scan {
        for (name, image) in [
            ("page.png", f.page.and_then(|p| s.scans.get(p))),
            ("region.png", f.crop.as_ref()),
        ] {
            if let Some(im) = image {
                let w = 342_f32.min(im.w);
                preview = preview
                    .child(title(name))
                    .child(el().size(w, w * im.h / im.w).pixels(&im.pixels));
            }
        }
    }
    if f.text {
        preview = preview
            .child(title("reading.txt"))
            .child(label(f.reading.clone()).wrap());
    }
    if f.technical {
        preview = preview
            .child(title("technical.txt"))
            .child(label(f.details.clone()).wrap());
    }
    screen(
        row()
            .padding(24.)
            .gap(22.)
            .fill(c(PAPER))
            .radius(16.)
            .child(form)
            .child(preview),
    )
}
