use crate::doc::{Join, Unit};

// Layout labels a continued paragraph either way; a full-page figure may sit between its halves.
fn prose(u: &Unit) -> bool {
    matches!(u.kind.as_str(), "text" | "abstract")
}
fn figure(u: &Unit) -> bool {
    u.figure.is_some() || matches!(u.kind.as_str(), "callouts" | "figure_title")
}

pub fn append(body: &mut Vec<Unit>, mut block: Vec<Unit>) {
    if let (Some(last), Some(first)) = (body.last(), block.first())
        && first.page > last.page
    {
        if let Some((row, _)) = last.cell
            && first.cell == Some((0, 0))
        {
            let start = body.iter().rposition(|u| u.cell == Some((0, 0))).unwrap();
            let header = |u: &&Unit| u.cell.is_some_and(|(r, _)| r == 0);
            let count = block.iter().take_while(header).count();
            if body[start..]
                .iter()
                .take_while(header)
                .map(|u| u.text.trim())
                .eq(block[..count].iter().map(|u| u.text.trim()))
            {
                let split = Join {
                    page: first.page,
                    bbox: first.bbox.unwrap(),
                    offset: row + 1,
                    original_offset: row + 1,
                    source: first.source,
                };
                body[start].joins.push(split);
                block.drain(..count);
                for u in &mut block {
                    if let Some((r, _)) = &mut u.cell {
                        *r += row
                    }
                }
            }
        } else if let Some(k) = body.iter().rposition(|u| !figure(u))
            && prose(&body[k])
            && prose(first)
            && first.page > body[k].page
            && !body[k].text.ends_with(['.', '!', '?', ':'])
            && first.text.starts_with(char::is_lowercase)
        {
            let first = block.remove(0);
            let last = &mut body[k];
            let offset = last.text.len() + 1;
            last.joins.push(Join {
                page: first.page,
                bbox: first.bbox.unwrap(),
                offset,
                original_offset: offset,
                source: first.source,
            });
            last.text.push(' ');
            last.text.push_str(&first.text);
            last.original = last.text.clone();
            for mut flag in first.flags {
                flag.range = flag.range.start + offset..flag.range.end + offset;
                last.flags.push(flag)
            }
        }
    }
    body.extend(block)
}

#[test]
fn keeps_one_header_and_offsets_flags() {
    let read = |text: &str, kind: &str, page| crate::parse::region(text, kind, page, [1; 4]);
    let mut units = read("<fcel>A<nl><fcel>1<nl>", "table", 0);
    append(&mut units, read("<fcel>A<nl><fcel>2<nl>", "table", 1));
    assert_eq!(units.len(), 3);
    assert_eq!(units[2].cell, Some((2, 0)));
    append(&mut units, read("We need", "text", 1));
    let mut next = read("more.", "text", 2);
    crate::doc::doubts(&mut next, "less.");
    append(&mut units, next);
    let u = units.last().unwrap();
    assert_eq!(u.text, "We need more.");
    assert_eq!(&u.text[u.flags[0].range.clone()], "more.");
    let at = u.flags[0].range.start;
    assert_eq!(u.section(at), 1);
    assert_eq!(u.label_at(3, at), "Page 3 · Block 4");
}

#[test]
fn joins_a_sentence_across_a_figure_page() {
    let read = |text: &str, kind: &str, page| crate::parse::region(text, kind, page, [1; 4]);
    let mut units = read("the spacecraft would", "text", 0);
    let picture = Unit {
        kind: "image".into(),
        page: 1,
        figure: Some("figure-1.png".into()),
        ..Default::default()
    };
    append(&mut units, vec![picture]);
    append(&mut units, read("Fig. 3-1 Capabilities", "figure_title", 1));
    append(&mut units, read("be launched.", "abstract", 2));
    assert_eq!(units.len(), 3);
    assert_eq!(units[0].text, "the spacecraft would be launched.");
    assert_eq!(units[0].joins[0].page, 2);
}
