use crate::doc::{Flag, Unit};
use image::DynamicImage;
use similar::{Algorithm, DiffTag, capture_diff_slices};
use std::ops::Range;

fn runs(ink: impl Iterator<Item = bool>) -> Vec<Range<usize>> {
    let mut start = None;
    let mut spans = vec![];
    for (i, dark) in ink.chain([false]).enumerate() {
        if dark {
            start.get_or_insert(i);
        } else if let Some(a) = start.take() {
            spans.push(a..i);
        }
    }
    spans
}

fn median(mut values: Vec<usize>) -> usize {
    let mid = values.len() / 2;
    *values.select_nth_unstable(mid).1
}

// Project each line onto its columns. Keep low dots and raised marks
// distinct from full-height characters, without trying to read the digits.
fn shapes(image: &DynamicImage) -> Vec<String> {
    let gray = image.to_luma8();
    if gray.is_empty() {
        return vec![];
    }
    let width = gray.width() as usize;
    let mut words = vec![];
    let dark = |&p: &u8| p < 128;
    for line in runs(gray.chunks_exact(width).map(|row| row.iter().any(dark))) {
        let pixels = &gray.as_raw()[line.start * width..line.end * width];
        let rows = || pixels.chunks_exact(width);
        let columns = runs((0..width).map(|x| rows().any(|row| dark(&row[x]))));
        let marks = columns
            .iter()
            .map(|x| {
                let mut ink = rows()
                    .enumerate()
                    .filter_map(|(y, row)| row[x.clone()].iter().any(dark).then_some(y));
                let top = ink.next().unwrap();
                let bottom = ink.next_back().unwrap_or(top);
                top..bottom + 1
            })
            .collect::<Vec<_>>();
        let char_width = median(columns.iter().map(Range::len).collect());
        let height = median(marks.iter().map(Range::len).collect());
        let baseline = median(marks.iter().map(|r| r.end).collect());
        let mut word = String::new();
        let mut end = 0;
        for (x, y) in columns.into_iter().zip(marks) {
            if !word.is_empty() && word != "." && (x.start - end) * 3 > char_width * 2 {
                words.push(std::mem::take(&mut word));
            }
            end = x.end;
            word.push(
                if y.len() * 2 < height && y.start + height / 2 >= baseline {
                    '.'
                } else if y.end + height / 2 < baseline {
                    '°'
                } else {
                    'x'
                },
            );
        }
        words.push(word);
    }
    words
}

pub fn check(units: &mut [Unit], image: &DynamicImage) {
    if !units
        .iter()
        .any(|u| u.cell.is_none() && u.original.contains(|c: char| c.is_ascii_digit()))
    {
        return;
    }
    let mut positions = vec![];
    let mut text = vec![];
    for (i, u) in units.iter().enumerate() {
        for (range, word) in crate::doc::words(&u.original) {
            positions.push((i, range));
            text.push(
                word.chars()
                    .map(|c| match c {
                        '.' | '°' => c,
                        _ => 'x',
                    })
                    .collect::<String>(),
            );
        }
    }
    let ink = shapes(image);
    // Align without dots first so a missing decimal stays on the number.
    let without_dots =
        |words: &[String]| words.iter().map(|w| w.replace('.', "")).collect::<Vec<_>>();
    let ops = capture_diff_slices(Algorithm::Myers, &without_dots(&text), &without_dots(&ink));
    for op in ops {
        let old = op.old_range();
        let new = op.new_range();
        if op.tag() != DiffTag::Equal && !(old.len() == 1 && new.len() == 1) {
            continue;
        }
        for (a, b) in old.zip(new) {
            if text[a] == ink[b] {
                continue;
            }
            let (i, range) = &positions[a];
            let u = &mut units[*i];
            if u.cell.is_some() || u.flags.iter().any(|f| f.range == *range) {
                continue;
            }
            let before = text[..a]
                .iter()
                .rev()
                .zip(ink[..b].iter().rev())
                .take(2)
                .take_while(|(x, y)| x == y)
                .count();
            let after = text[a + 1..]
                .iter()
                .zip(&ink[b + 1..])
                .take(2)
                .take_while(|(x, y)| x == y)
                .count();
            if before + after < 2 {
                continue;
            }
            let word = &u.original[range.clone()];
            let value = word.trim_end_matches(['.', ',', ';', ':']);
            let number = value.trim_end_matches('°');
            if !number.contains(|c: char| c.is_ascii_digit())
                || !number.chars().all(|c| c.is_ascii_digit() || c == '.')
            {
                continue;
            }
            let printed = ink[b].strip_suffix('.').unwrap_or(&ink[b]);
            let expected = text[a].strip_suffix('.').unwrap_or(&text[a]);
            if printed == expected
                || printed.ends_with('°') != expected.ends_with('°')
                || (number.starts_with("0.") && expected.strip_prefix('x') == Some(printed))
            {
                continue;
            }
            let alt = if op.tag() == DiffTag::Equal {
                "Check the decimal point against the scan"
            } else {
                "Check the number of digits against the scan"
            };
            u.flags.push(Flag {
                range: range.start..range.start + value.len(),
                alt: alt.into(),
                replacement: None,
                scan: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma};

    fn print(line: &str) -> DynamicImage {
        let mut page = GrayImage::from_pixel(line.len() as u32 * 10, 20, Luma([255]));
        for (i, c) in line.chars().enumerate() {
            let x = i as u32 * 10;
            let (rows, width) = match c {
                '.' => (12..15, 3),
                '°' => (0..6, 6),
                ' ' => (0..0, 0),
                _ => (3..15, 8),
            };
            for y in rows {
                for col in x..x + width {
                    page.put_pixel(col, y, Luma([0]));
                }
            }
        }
        page.into()
    }

    #[test]
    fn compares_marks_without_suggesting_a_replacement() {
        for (paper, read) in [(". 7°", "7°"), ("75", "7.5"), ("712", "72"), ("72", "712")] {
            let mut units = [Unit {
                original: format!("Set to {read}."),
                ..Default::default()
            }];
            check(&mut units, &print(&format!("Set to {paper}.")));
            assert_eq!(units[0].flags.len(), 1, "{paper}");
            let f = &units[0].flags[0];
            assert_eq!(&units[0].original[f.range.clone()], read);
            assert!(f.scan && f.replacement.is_none());
        }
    }

    #[test]
    fn needs_context_and_does_not_duplicate_a_disagreement() {
        let mut units = [Unit {
            original: "Set to 7°.".into(),
            ..Default::default()
        }];
        check(&mut units, &print("Set to 7°."));
        check(&mut units, &print("By . 7°."));
        assert!(units[0].flags.is_empty());
        crate::doc::doubts(&mut units, "Set to .7°.");
        check(&mut units, &print("Set to . 7°."));
        assert_eq!(units[0].flags.len(), 1);
        assert!(!units[0].flags[0].scan);
    }

    #[test]
    fn quick_read_saves_warnings_with_the_original_text() -> anyhow::Result<()> {
        use crate::{doc::Doc, import::assemble, layout::Region};
        for kind in ["page", "abstract"] {
            let dir = tempfile::tempdir()?;
            let image = print("Set to . 7°.");
            let crop = (
                Region::rectangular(kind, 0, [0, 0, image.width(), image.height()]),
                image,
            );
            let raw = ["Set to 7°.".into()];
            assemble(
                std::path::Path::new("scan.png"),
                dir.path(),
                &[crop],
                &raw,
                None,
            )?;
            let doc = Doc::load(dir.path())?;
            assert!(doc.quick_read);
            assert_eq!(doc.units[0].text, raw[0]);
            assert_eq!(doc.units[0].flags.len(), 1);
            assert!(doc.units[0].flags[0].scan);
        }
        Ok(())
    }
}
