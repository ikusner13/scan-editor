use crate::layout::BoxPx;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use similar::{Algorithm, ChangeTag, TextDiff, capture_diff_slices};
use std::{fs, ops::Range, path::Path};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Flag {
    pub range: Range<usize>,
    pub alt: String,
    #[serde(default)]
    pub scan: bool,
    #[serde(default)]
    pub replacement: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Note {
    pub range: Range<usize>,
    pub quote: String,
    pub body: String,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Unit {
    pub fixes: Vec<Range<usize>>,
    pub words: Vec<crate::position::Word>,
    pub kind: String,
    pub source: Option<usize>,
    pub figure: Option<String>,
    pub joins: Vec<Join>,
    pub original: String,
    pub text: String,
    pub title: bool,
    pub page: usize,
    pub cell: Option<(usize, usize)>,
    pub bbox: Option<BoxPx>,
    pub flags: Vec<Flag>,
    pub notes: Vec<Note>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Join {
    pub page: usize,
    pub bbox: BoxPx,
    pub offset: usize,
    #[serde(default)]
    pub original_offset: usize,
    #[serde(default)]
    pub source: Option<usize>,
}
#[derive(Clone, Debug)]
pub struct Edit {
    pub old: Range<usize>,
    pub new: Range<usize>,
    pub fix: bool,
}

impl Unit {
    pub fn edits(&self) -> Vec<Edit> {
        if self.original == self.text {
            return vec![];
        }
        let (mut a, mut b) = (0, 0);
        let mut out: Vec<Edit> = vec![];
        let mut changed = false;
        for (tag, text) in self.diff() {
            if tag == ChangeTag::Equal {
                changed = false;
            } else if !changed {
                out.push(Edit {
                    old: a..a,
                    new: b..b,
                    fix: false,
                });
                changed = true;
            }
            if tag != ChangeTag::Insert {
                a += text.len()
            }
            if tag != ChangeTag::Delete {
                b += text.len()
            }
            if changed {
                let e = out.last_mut().unwrap();
                e.old.end = a;
                e.new.end = b;
                e.fix = self.fixes.contains(&e.old);
            }
        }
        out
    }
    // A training target must never include an unrelated content change, even
    // in another cell or another part of a joined paragraph.
    pub fn reading(&self, range: Range<usize>) -> String {
        self.reading_in(range, &self.edits())
    }
    pub fn reading_in(&self, range: Range<usize>, edits: &[Edit]) -> String {
        let mut result = String::new();
        let mut pos = range.start;
        for e in edits.iter().filter(|e| e.fix) {
            if e.old.start > range.end
                || (e.old.start == range.end && range.end != self.original.len())
            {
                break;
            }
            if e.old.start >= range.start {
                result.push_str(&self.original[pos..e.old.start]);
                result.push_str(&self.text[e.new.clone()]);
            }
            pos = pos.max(e.old.end.min(range.end));
        }
        result.push_str(&self.original[pos..range.end]);
        result
    }
    pub fn current_range(range: Range<usize>, edits: &[Edit]) -> Range<usize> {
        let mut start = range.start;
        let mut end = range.end;
        for e in edits {
            let delta = e.new.len() as isize - e.old.len() as isize;
            if e.old.is_empty() && e.old.start == range.start {
                end = end.saturating_add_signed(delta);
                continue;
            }
            if e.old.end <= range.start {
                start = start.saturating_add_signed(delta);
            } else if e.old.start < range.start {
                start = e.new.start;
            }
            if e.old.end <= range.end {
                end = end.saturating_add_signed(delta);
            } else if e.old.start < range.end {
                end = e.new.end;
            }
        }
        start..end.max(start)
    }
    pub fn selection(&self, range: Range<usize>) -> Vec<(usize, BoxPx)> {
        if range.is_empty() {
            return self.boxes();
        }
        let edits = self.edits();
        let marks: Vec<_> = self
            .words
            .iter()
            .filter(|word| {
                let r = Self::current_range(word.range.clone(), &edits);
                r.start < range.end && r.end > range.start
            })
            .map(|w| (w.page, w.rect))
            .collect();
        if marks.is_empty() {
            self.boxes()
        } else {
            marks
        }
    }

    pub fn furniture(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "header" | "header_image" | "footer" | "footer_image" | "number"
        )
    }
    pub fn boxes(&self) -> Vec<(usize, BoxPx)> {
        if !self.words.is_empty() {
            let mut parts: Vec<(usize, BoxPx)> = vec![];
            for w in &self.words {
                if let Some((_, b)) = parts.last_mut().filter(|(page, _)| *page == w.page) {
                    *b = crate::position::union(*b, w.rect);
                } else {
                    parts.push((w.page, w.rect))
                }
            }
            return parts;
        }
        self.bbox
            .map(|b| (self.page, b))
            .into_iter()
            .chain(self.joins.iter().map(|j| (j.page, j.bbox)))
            .collect()
    }

    pub fn section(&self, offset: usize) -> usize {
        self.joins
            .partition_point(|j| self.cell.is_none() && j.offset <= offset)
    }
    pub fn label(&self, i: usize) -> String {
        self.label_at(i, 0)
    }
    pub fn label_at(&self, i: usize, offset: usize) -> String {
        let page = self.joins[..self.section(offset)]
            .last()
            .map_or(self.page, |j| j.page)
            + 1;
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
        if self.cell.is_none() {
            for j in &mut self.joins {
                if j.source.is_none() {
                    continue;
                }
                j.offset = if next == self.original {
                    j.original_offset
                } else if j.offset <= prefix {
                    j.offset
                } else if j.offset >= end {
                    shift(j.offset)
                } else {
                    new_end
                };
            }
        }
        self.text = next;
        let edits = self.edits();
        self.fixes.retain(|old| {
            edits
                .iter()
                .any(|e| e.old == *old && (e.new.end <= prefix || e.new.start >= new_end))
        });
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Event {
    pub at: String,
    pub unit: usize,
    pub kind: String,
    pub before: String,
    pub after: String,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Doc {
    pub name: String,
    pub units: Vec<Unit>,
    pub log: Vec<Event>,
    pub pages: usize,
    #[serde(default)]
    pub quick_read: bool,
    #[serde(default)]
    pub sources: Vec<crate::training::Source>,
    #[serde(default)]
    pub order: Vec<usize>,
    #[serde(default)]
    pub moved: Vec<usize>,
}
impl Doc {
    // Unit indices stay fixed so text edits, notes and events survive reordering.
    pub fn baseline(&self) -> Vec<usize> {
        self.units
            .iter()
            .enumerate()
            .filter_map(|(i, u)| {
                (!u.furniture() && u.cell.is_none_or(|cell| cell == (0, 0))).then_some(i)
            })
            .collect()
    }
    pub fn blocks(&self) -> Vec<Range<usize>> {
        let mut ranges = vec![];
        let base = self.baseline();
        let ids = if self.order.is_empty() {
            &base
        } else {
            &self.order
        };
        for &start in ids {
            let mut end = start + 1;
            if self.units[start].cell.is_some() {
                while end < self.units.len() && self.units[end].cell.is_some_and(|p| p != (0, 0)) {
                    end += 1
                }
            }
            ranges.push(start..end);
        }
        ranges
    }
    pub fn display(&self) -> Vec<Range<usize>> {
        let mut blocks = self.blocks();
        blocks.extend(
            self.units
                .iter()
                .enumerate()
                .filter_map(|(i, u)| u.furniture().then_some(i..i + 1)),
        );
        blocks
    }
    pub fn move_block(&mut self, unit: usize, delta: Option<isize>) {
        let Some(block) = self.blocks().into_iter().find(|r| r.contains(&unit)) else {
            return;
        };
        let id = block.start;
        let base = self.baseline();
        if self.order.is_empty() {
            self.order = base.clone()
        }
        let from = self.order.iter().position(|&n| n == id).unwrap();
        let to = match delta {
            None => base.iter().position(|&n| n == id).unwrap(),
            Some(d) => from.saturating_add_signed(d).min(base.len() - 1),
        };
        if to == from {
            return;
        }
        self.order.remove(from);
        self.order.insert(to, id);
        if !self.moved.contains(&id) {
            self.moved.push(id)
        }
        self.moved
            .retain(|n| base.iter().position(|i| i == n) != self.order.iter().position(|i| i == n));
        self.record(
            id,
            if delta.is_some() {
                "Moved"
            } else {
                "Undo move"
            },
            format!("Block {}", from + 1),
            format!("Block {}", to + 1),
        );
    }
    pub fn movement(&self, i: usize) -> Option<String> {
        if !self.moved.contains(&i) {
            return None;
        }
        let a = self.baseline().iter().position(|&j| j == i)? + 1;
        let b = self.order.iter().position(|&j| j == i)? + 1;
        Some(format!("Moved from {a} to {b}"))
    }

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

pub fn words(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    text.split_whitespace().scan(0, |offset, word| {
        let start = *offset + text[*offset..].find(word)?;
        *offset = start + word.len();
        Some((start..*offset, word))
    })
}

fn key(word: &str, next: Option<&str>) -> String {
    static BLANK: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new("_{2,}").unwrap());
    let digit = |c: char| c.is_ascii_digit();
    let before_digit = next.is_some_and(|w| w.starts_with(digit));
    let trimmed = if before_digit
        && word.strip_suffix(['.', ',']).is_some_and(|s| {
            s.is_empty() || s.ends_with(digit) || s.ends_with(['+', '-', '−', '±'])
        }) {
        word
    } else {
        word.trim_end_matches(['.', ',', ':', ';'])
    };
    let mut key = BLANK.replace_all(trimmed, "__").into_owned();
    let sign = key
        .strip_prefix(['+', '-', '−', '±'])
        .map_or(0, |s| key.len() - s.len());
    if key[sign..]
        .strip_prefix("0.")
        .is_some_and(|s| s.starts_with(digit))
    {
        key.remove(sign);
    }
    key
}

// Compare spacing only at word boundaries. Splitting "4ft" is harmless,
// but splitting "42" or moving its decimal point changes the reading.
fn trim_spacing(a: &[String], b: &[String], old: &mut Range<usize>, new: &mut Range<usize>) {
    static PART: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\d+(?:[.,]\d+)*|\p{L}+|.").unwrap());
    fn parts(words: &[String], range: Range<usize>) -> Vec<(usize, regex::Match<'_>)> {
        range
            .flat_map(|i| PART.find_iter(&words[i]).map(move |m| (i, m)))
            .collect()
    }
    let left = parts(a, old.clone());
    let right = parts(b, new.clone());
    for ((i, x), (j, y)) in left.iter().zip(&right) {
        if x.as_str() != y.as_str() {
            break;
        }
        if x.end() == a[*i].len() && y.end() == b[*j].len() {
            old.start = i + 1;
            new.start = j + 1;
        }
    }
    for ((i, x), (j, y)) in left.iter().rev().zip(right.iter().rev()) {
        if *i < old.start || *j < new.start || x.as_str() != y.as_str() {
            break;
        }
        if x.start() == 0 && y.start() == 0 {
            old.end = *i;
            new.end = *j;
        }
    }
}

fn comparison(text: &str) -> impl Iterator<Item = (Range<usize>, String)> {
    let mut iter = words(text).peekable();
    std::iter::from_fn(move || {
        let (range, word) = iter.next()?;
        Some((range, key(word, iter.peek().map(|(_, w)| *w))))
    })
    .filter(|(_, key)| !key.is_empty())
}

fn formula(text: &str) -> String {
    let s = text.trim();
    let s = s
        .strip_prefix("$$")
        .and_then(|t| t.strip_suffix("$$"))
        .unwrap_or(s);
    let mut out = String::new();
    for word in s.split_whitespace() {
        if out.ends_with(char::is_numeric) && word.starts_with(char::is_numeric) {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

pub fn doubts(units: &mut [Unit], checker: &str) {
    if let [u] = units
        && u.kind.ends_with("formula")
        && formula(&u.original) == formula(checker)
    {
        return;
    }
    let (positions, primary): (Vec<_>, Vec<_>) = units
        .iter()
        .enumerate()
        .flat_map(|(i, u)| comparison(&u.original).map(move |(r, k)| ((i, r), k)))
        .unzip();
    let (raw, other): (Vec<_>, Vec<_>) = comparison(checker).map(|(r, k)| (&checker[r], k)).unzip();
    let ops = capture_diff_slices(Algorithm::Myers, &primary, &other);
    for op in ops {
        if op.tag() == similar::DiffTag::Equal {
            continue;
        }
        let mut span = op.old_range();
        let mut new = op.new_range();
        if !span.is_empty() && !new.is_empty() {
            trim_spacing(&primary, &other, &mut span, &mut new);
        }
        if span.is_empty() && new.is_empty() {
            continue;
        }
        if span.is_empty()
            && raw[new.clone()] == ["."]
            && other
                .get(new.end)
                .is_some_and(|k| k.starts_with(char::is_numeric))
        {
            span.end += 1;
            new.end += 1;
        }
        let alt = raw[new.clone()].join(" ");
        let replacement = (span.len() == 1 && new.len() == 1).then(|| alt.clone());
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
                replacement: replacement.clone(),
                scan: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_a_cell_moves_the_table_and_preserves_ids() {
        let mut doc = Doc::default();
        for cell in [None, Some((0, 0)), Some((0, 1)), Some((1, 0)), None] {
            doc.units.push(Unit {
                cell,
                ..Default::default()
            });
        }
        doc.move_block(2, Some(-1));
        assert_eq!(doc.blocks(), [1..4, 0..1, 4..5]);
        assert_eq!(doc.baseline(), [0, 1, 4]);
        assert_eq!(doc.moved, [1]);
        doc.move_block(1, None);
        assert!(doc.moved.is_empty());
        assert_eq!(doc.order, doc.baseline());
    }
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
    fn flags(a: &str, b: &str, kind: &str) -> Vec<Flag> {
        let mut u = [Unit {
            original: a.into(),
            kind: kind.into(),
            ..Default::default()
        }];
        doubts(&mut u, b);
        std::mem::take(&mut u[0].flags)
    }

    #[test]
    fn equivalent_typography() {
        for (a, b) in [
            ("Signed: ________ [ ]", "Signed ____ []"),
            ("± 0.25 ft, 1 / 2", "±.25ft 1/2"),
            ("5 ° F .", "5°F."),
            ("0.8°", ". 8°"),
        ] {
            assert!(flags(a, b, "text").is_empty(), "{a}");
            assert!(flags(b, a, "text").is_empty(), "{b}");
        }
        assert!(flags("Y=AB²⁄³", "$$ Y = A B ²⁄³ $$", "display_formula").is_empty());
    }

    #[test]
    fn significant_changes_survive_spacing() {
        for (a, b) in [
            ("8°", ".8°"),
            ("8°", ". 8°"),
            ("8°", "8"),
            ("-. 8", "- 8"),
            ("58. 2", "58 2"),
            ("8°", "9°"),
            ("+0.8", "-.8"),
            ("08", "8"),
            ("8.1", "81"),
            ("1 2", "12"),
            ("4 ft", "4in"),
            ("4 ms", "4 m s"),
            ("[ ]", "[x]"),
            ("1 / 2", "1/3"),
        ] {
            assert!(!flags(a, b, "text").is_empty(), "{a} vs {b}");
            assert!(!flags(b, a, "text").is_empty(), "{b} vs {a}");
        }
        assert!(!flags("Y=AB²⁄³", "$$ Y = A B ²⁄⁴ $$", "display_formula").is_empty());
        assert!(!flags("Y=12", "Y = 1 2", "display_formula").is_empty());
        let f = flags("At 8°", "At . 8°", "text");
        assert_eq!(f[0].alt, "read “. 8°”");
        assert!(f[0].replacement.is_none());
        let s = "Ø 4 ft 15 6 in";
        let f = flags(s, "Ø 4ft 16 6in", "text");
        assert_eq!(f.len(), 1);
        assert_eq!(&s[f[0].range.clone()], "15");
        assert_eq!(f[0].replacement.as_deref(), Some("16"));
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

#[test]
fn only_fixes_change_the_reading_and_coordinates_survive_edits() {
    let mut u = Unit {
        original: "Cost £40 and day four".into(),
        text: "Cost £40 and day four".into(),
        ..Default::default()
    };
    u.replace("Cost £45 and day four".into());
    let fix = u.edits()[0].old.clone();
    u.fixes.push(fix);
    u.replace("Cost £45 and day six".into());
    assert_eq!(u.reading(0..u.original.len()), "Cost £45 and day four");
    assert_eq!(
        u.edits().iter().map(|e| e.fix).collect::<Vec<_>>(),
        [true, false]
    );
    let mut u = Unit {
        original: "One two".into(),
        text: "One more two".into(),
        ..Default::default()
    };
    u.fixes.push(u.edits()[0].old.clone());
    let parts = u.reading(0..4) + &u.reading(4..7);
    assert_eq!(parts, u.text);
}
