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
    text(s.into()).font(type_::LABEL).color(c(MUTED))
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
                .child(button(
                    "choose",
                    if s.busy {
                        "Preparing…"
                    } else {
                        "Open a scan"
                    },
                    true,
                    State::choose,
                ))
                .gap(14.)
                .items_center()
                .child(label("PNG, JPG or PDF")),
        )
        .child(label(s.status.clone()).wrap())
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
            .on_focus_change(move |s: &mut State, focused, _| {
                if focused {
                    s.active = Some(i)
                }
            })
            .on_input_selection(move |s: &mut State, _| s.active = Some(i))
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
                tx.scroll_into_view(format!("scan-{}", s.doc.units[i].page))
            } else if s.hover == Some(i) {
                s.hover = None
            }
        })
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
                        .on_press(move |s: &mut State| s.active = Some(i)),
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
        .w(width)
        .h_full()
        .gap(12.)
        .scroll(ScrollSpec::default());
    for (i, im) in s.scans.iter().enumerate() {
        let scale = width / im.w;
        let mut page = el()
            .key(format!("scan-{i}"))
            .size(width, im.h * scale)
            .pixels(&im.pixels);
        if let Some(u) = s
            .hover
            .and_then(|i| s.doc.units.get(i))
            .filter(|u| u.page == i)
            && let Some([x, y, w, h]) = u.bbox
        {
            page = page.child(
                el().absolute(x as f32 * scale, y as f32 * scale)
                    .size(w as f32 * scale, h as f32 * scale)
                    .border(2., c(TEAL))
                    .fill(c(TEAL).alpha(0.12)),
            );
        }
        list = list.child(page);
    }
    list
}
fn card(i: usize, name: String) -> El {
    col()
        .w_full()
        .padding(12.)
        .gap(7.)
        .radius(8.)
        .fill(c(PAPER))
        .child(
            label(name)
                .hit()
                .on_press(move |_: &mut State, tx: &mut Tx| tx.scroll_center(format!("unit-{i}"))),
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
    let mut count = 0;
    for (i, u) in s.doc.units.iter().enumerate() {
        let entry = || card(i, u.label(i));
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
                count += 1;
                list = list.child(entry().child(redline(u)).child(button(
                    &format!("undo-{i}"),
                    "Undo this change",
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
                    list = list.child(
                        entry()
                            .child(
                                text(format!("“{}” · GLM {}", &u.text[f.range.clone()], f.alt))
                                    .font(type_::BODY)
                                    .wrap()
                                    .color(c(INK)),
                            )
                            .child(button(
                                &format!("check-{i}-{j}"),
                                "It's right",
                                false,
                                move |s| s.check(i, j),
                            )),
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
                card(e.unit, format!("{} · {}", e.kind, e.at))
                    .child(label(format!("{} → {}", e.before, e.after)).wrap()),
            )
        }
    }
    for (j, name) in ["Changes", "Notes", "To check", "Log"].iter().enumerate() {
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
                    "No disagreements left to check.",
                    "No activity yet.",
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
        .child(label(if count == 1 {
            "1 entry".into()
        } else {
            format!("{count} entries")
        }))
        .child(list)
}
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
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
        .child(button("edit", "Edit", !s.red, |s| s.red = false))
        .child(button("red", "Show changes", s.red, |s| s.red = true))
        .child(button("highlight", "Highlight", false, |s| {
            s.annotate(false)
        }))
        .child(button("note", "Add note", false, |s| s.annotate(true)))
        .child(button("up", "Move block up", false, |s| s.move_active(-1)))
        .child(button("down", "Move block down", false, |s| {
            s.move_active(1)
        }))
        .child(el().grow(1.))
        .child(button(
            "attach",
            if s.attach {
                "✓ Attach scan"
            } else {
                "Attach scan"
            },
            s.attach,
            |s| s.attach = !s.attach,
        ))
        .child(button("clean", "Clean PDF", false, |s| s.export(false)))
        .child(button("red-pdf", "Redline PDF", true, |s| s.export(true)));
    let side = 318.;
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
    main.child(body).pb(16.)
}
