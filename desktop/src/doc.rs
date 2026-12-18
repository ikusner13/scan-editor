use crate::grid::BoxPx;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use similar::{Algorithm, ChangeTag, TextDiff, capture_diff_slices};
use std::{fs, ops::Range, path::Path};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Flag {
    pub range: Range<usize>,
    pub alt: String,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Note {
    pub range: Range<usize>,
    pub quote: String,
    pub body: String,
}
#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Unit {
    pub original: String,
    pub text: String,
    pub title: bool,
    pub page: usize,
    pub cell: Option<(usize, usize)>,
    pub bbox: Option<BoxPx>,
    pub flags: Vec<Flag>,
    pub notes: Vec<Note>,
}
impl Unit {
    pub fn label(&self, i: usize) -> String {
        let page = self.page + 1;
        if let Some((r, c)) = self.cell {
            format!("Page {page} · Row {} / Col {}", r + 1, c + 1)
        } else {
            format!("Page {page} · Block {}", i + 1)
        }
    }
    pub fn diff(&self) -> Vec<(ChangeTag, String)> {
        TextDiff::from_words(&self.original, &self.text)
            .iter_all_changes()
            .map(|c| (c.tag(), c.value().to_owned()))
            .collect()
    }
    fn replace(&mut self, next: String) {
        let old = &self.text;
        let prefix = old
            .chars()
            .zip(next.chars())
            .take_while(|(x, y)| x == y)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let suffix = old[prefix..]
            .chars()
            .rev()
            .zip(next[prefix..].chars().rev())
            .take_while(|(x, y)| x == y)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let end = old.len() - suffix;
        let new_end = next.len() - suffix;
        let shift = |p: usize| new_end + (p - end);
        self.flags.retain_mut(|f| {
            let r = &mut f.range;
            if r.end <= prefix {
                return r.end < prefix
                    || next[prefix..]
                        .chars()
                        .next()
                        .is_none_or(char::is_whitespace);
            }
            if r.start >= end {
                *r = shift(r.start)..shift(r.end);
                return next[..r.start]
                    .chars()
                    .next_back()
                    .is_none_or(char::is_whitespace);
            }
            false
        });
        for n in &mut self.notes {
            let r = &mut n.range;
            if r.end <= prefix {
                continue;
            }
            r.start = if r.start >= end {
                shift(r.start)
            } else {
                r.start.min(prefix)
            };
            r.end = if r.end >= end { shift(r.end) } else { new_end };
        }
        self.text = next;
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Event {
    pub at: String,
    pub unit: usize,
    pub kind: String,
    pub before: String,
    pub after: String,
}
#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Doc {
    pub name: String,
    pub units: Vec<Unit>,
    pub log: Vec<Event>,
    pub pages: usize,
}
impl Doc {
    pub fn record(&mut self, i: usize, kind: &str, before: String, after: String) {
        self.log.push(Event {
            at: chrono::Local::now().to_rfc3339(),
            unit: i,
            kind: kind.into(),
            before,
            after,
        });
    }
    pub fn edit(&mut self, i: usize, next: String, undo: bool) {
        let u = &mut self.units[i];
        let before = u.text.clone();
        u.replace(next.clone());
        self.record(i, if undo { "Undo" } else { "Edit" }, before, next);
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(dir.join("document.json"))?;
        Ok(())
    }
    pub fn load(dir: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&fs::read(
            dir.join("document.json"),
        )?)?)
    }
}

pub fn doubts(units: &mut [Unit], checker: &str) {
    let mut positions = vec![];
    let mut words = vec![];
    for (i, u) in units.iter().enumerate() {
        for (at, word) in u.original.split_whitespace().scan(0, |p, w| {
            let start = *p + u.original[*p..].find(w)?;
            *p = start + w.len();
            Some((start, w))
        }) {
            positions.push((i, at..at + word.len()));
            words.push(word.trim_matches(['.', ',', ':', ';']));
        }
    }
    let raw = checker.split_whitespace().collect::<Vec<_>>();
    let other = raw
        .iter()
        .map(|w| w.trim_matches(['.', ',', ':', ';']))
        .collect::<Vec<_>>();
    let ops = capture_diff_slices(Algorithm::Myers, &words, &other);
    for op in ops {
        if op.tag() == similar::DiffTag::Equal {
            continue;
        }
        let mut span = op.old_range();
        let alt = raw[op.new_range()].join(" ");
        let description = if span.is_empty() {
            let i = span.start.min(positions.len().saturating_sub(1));
            span = i..i + 1;
            format!("also saw “{alt}” nearby")
        } else if alt.is_empty() {
            "saw nothing here".into()
        } else {
            format!("read “{alt}”")
        };
        for (i, r) in positions.get(span).unwrap_or_default() {
            units[*i].flags.push(Flag {
                range: r.clone(),
                alt: description.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redline() {
        let mut d = Doc::default();
        d.units.push(Unit {
            original: "Due 13".into(),
            text: "Due 13".into(),
            ..Default::default()
        });
        d.edit(0, "Due 14".into(), false);
        assert_eq!(
            d.units[0].diff()[2..],
            [
                (ChangeTag::Delete, "13".into()),
                (ChangeTag::Insert, "14".into())
            ]
        );
        d.edit(0, "Due 13".into(), true);
        assert!(
            d.units[0]
                .diff()
                .iter()
                .all(|(tag, _)| *tag == ChangeTag::Equal)
        );
        assert_eq!(d.log.len(), 2)
    }
    #[test]
    fn digit_added_at_end() {
        let mut u = [Unit {
            original: "Due 45".into(),
            text: "Due 45".into(),
            ..Default::default()
        }];
        doubts(&mut u, "Due 456");
        assert_eq!(u[0].flags.len(), 1);
        u[0].replace("Due 456".into());
        assert!(u[0].flags.is_empty());
    }
    #[test]
    fn missing_digit() {
        let mut u = [Unit {
            original: "fee 45.00".into(),
            text: "fee 45.00".into(),
            ..Default::default()
        }];
        doubts(&mut u, "fee 1 45.00");
        assert!(u[0].flags[0].alt.contains("1"));
        u[0].replace("€ fee 45.00".into());
        assert_eq!(&u[0].text[u[0].flags[0].range.clone()], "45.00");
        u[0].replace("€ fee 46.00".into());
        assert!(u[0].flags.is_empty());
    }
}
