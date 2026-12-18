// Coordinates always refer to the original scan, even after the text changes.
use crate::{doc::Doc, layout::BoxPx};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Word {
    pub range: Range<usize>,
    pub page: usize,
    pub rect: BoxPx,
    pub exact: bool,
}

fn words(text: &str) -> Vec<Range<usize>> {
    crate::doc::words(text).map(|(r, _)| r).collect()
}

pub fn union([x, y, w, h]: BoxPx, [a, b, c, d]: BoxPx) -> BoxPx {
    [
        x.min(a),
        y.min(b),
        (x + w).max(a + c) - x.min(a),
        (y + h).max(b + d) - y.min(b),
    ]
}

struct Ink {
    dots: Vec<(i32, i32)>,
    slope: f32,
    w: i32,
    h: i32,
}

fn runs(counts: &[usize], min: usize) -> Vec<Range<usize>> {
    let mut spans = vec![];
    let mut left = None;
    for (i, &n) in counts.iter().chain([0].iter()).enumerate() {
        if n >= min {
            left.get_or_insert(i);
        } else if let Some(a) = left.take() {
            spans.push(a..i)
        }
    }
    spans
}

impl Ink {
    fn new(w: u32, h: u32, pixels: &[u8]) -> Self {
        let w = w as i32;
        let h = h as i32;
        let mut dots = vec![];
        // Dark strokes relative to the surrounding paper, including faded scans.
        let radius = (w / 80).max(1);
        let gray = |x: i32, y: i32| pixels[((y * w + x) as usize) * 4 + 1] as i32;
        for y in 0..h {
            for x in 0..w {
                let v = gray(x, y);
                if v < 135
                    && gray((x - radius).max(0), y)
                        .max(gray((x + radius).min(w - 1), y))
                        .max(gray(x, (y - radius).max(0)))
                        .max(gray(x, (y + radius).min(h - 1)))
                        - v
                        > 82
                {
                    dots.push((x, y));
                }
            }
        }
        // Same +/- 4 degree search as grid::crop. Maximize the contrast of
        // horizontal projections before splitting lines or looking for spaces.
        let mut slope = 0.;
        let mut best = 0;
        let mut counts = vec![0u32; (h + w + 2) as usize];
        for step in -70..=70 {
            let s = step as f32 / 1000.;
            counts.fill(0);
            for &(x, y) in dots.iter().step_by(4) {
                counts[(y + (s * x as f32).round() as i32 + w / 2) as usize] += 1;
            }
            let score = counts.iter().map(|&v| u64::from(v).pow(2)).sum();
            if score > best {
                best = score;
                slope = s
            }
        }
        Self { dots, slope, w, h }
    }
    fn lines(&self, [x, y, w, h]: BoxPx, table: bool, whole: bool) -> Vec<Line> {
        let s = self.slope;
        let mut points = vec![];
        let mut rows = vec![0; h as usize + w as usize + 2];
        let mut cols = vec![0; w as usize + h as usize + 2];
        for &(a, b) in &self.dots {
            let dx = a - x as i32;
            let dy = b - y as i32;
            if dx < 0 || dy < 0 || dx >= w as i32 || dy >= h as i32 {
                continue;
            }
            let i = (dx - (s * dy as f32).round() as i32 + h as i32 / 2) as usize;
            let j = (dy + (s * dx as f32).round() as i32 + w as i32 / 2) as usize;
            rows[j] += 1;
            cols[i] += 1;
            points.push((i, j));
        }
        let mut bands = vec![vec![]; rows.len()];
        for (i, j) in points {
            if table
                && (rows[j] * 2 > w as usize
                    || cols[i.saturating_sub(3)..(i + 4).min(cols.len())]
                        .iter()
                        .any(|n| n * 3 > h as usize))
            {
                continue;
            }
            bands[j].push(i)
        }
        let counts: Vec<_> = bands.iter().map(Vec::len).collect();
        let mut lines = vec![];
        for band in runs(&counts, (w as usize / if whole { 185 } else { 105 }).max(2)) {
            if band.len() < (self.w as usize / 200).max(4) {
                continue;
            }
            cols.fill(0);
            for &i in bands[band.clone()].iter().flatten() {
                cols[i] += 1
            }
            let mut spans = runs(&cols, (band.len() / 6).max(if whole { 2 } else { 1 }));
            if table {
                let orig = spans.clone();
                spans.retain(|r| {
                    r.len() > 1
                        || orig.iter().any(|n| {
                            n != r
                                && n.start.abs_diff(r.end).min(n.end.abs_diff(r.start)) < band.len()
                        })
                });
            }
            if spans.is_empty() {
                continue;
            }
            let rect = |a: usize, b: usize| {
                let dx = a as f32 - h as f32 / 2.;
                let dy = band.start as f32 - w as f32 / 2.;
                let left = (x as f32 + (dx + s * dy) / (1. + s * s)).round() as i32;
                let top = (y as f32 + (dy - s * dx) / (1. + s * s)).round() as i32;
                let end = top - (s * (b - a) as f32).round() as i32;
                let xx = left.clamp(0, self.w - 1);
                let yy = top.min(end).clamp(0, self.h - 1);
                [
                    xx as u32,
                    yy as u32,
                    ((b - a) as i32).min(self.w - xx) as u32,
                    (top.max(end) + band.len() as i32 - yy).clamp(1, self.h - yy) as u32,
                ]
            };
            let parts: Vec<_> = spans.iter().map(|r| rect(r.start, r.end)).collect();
            lines.push(Line {
                height: band.len() as f32,
                spans,
                parts,
            });
        }
        lines
    }
}

struct Line {
    height: f32,
    spans: Vec<Range<usize>>,
    parts: Vec<BoxPx>,
}
impl Line {
    fn rect(&self) -> BoxPx {
        self.parts.iter().copied().reduce(union).unwrap()
    }
    fn width(&self) -> f32 {
        (self.spans.last().unwrap().end - self.spans[0].start) as f32
    }
    fn gap(&self, i: usize) -> f32 {
        (self.spans[i].start - self.spans[i - 1].end) as f32
    }
}

// Align recognized words to gaps in the ink. Prefer splits at wide spaces,
// using glyph advances to distinguish a space from a gap between letters.
fn align(lines: &[Line], tokens: &[&str]) -> Vec<(BoxPx, bool)> {
    if lines.is_empty() || tokens.is_empty() {
        return vec![];
    }
    let face = ttf_parser::Face::parse(
        rune_text_fonts::fonts::default_fonts::native_inter_bytes(0),
        0,
    )
    .unwrap();
    let widths: Vec<_> = tokens
        .iter()
        .map(|t| {
            t.chars()
                .map(|c| {
                    face.glyph_index(c)
                        .and_then(|g| face.glyph_hor_advance(g))
                        .unwrap_or(face.units_per_em()) as f32
                        / face.units_per_em() as f32
                })
                .sum::<f32>()
        })
        .collect();
    let n = tokens.len();
    let mut sites = vec![];
    let mut length = 0.;
    for (j, l) in lines.iter().enumerate() {
        for i in 0..l.spans.len() {
            sites.push((j, i));
            if i > 0 {
                length += l.gap(i).min(l.height * 0.32) / l.height;
            }
            length += l.spans[i].len() as f32 / l.height;
        }
    }
    let scale = (length - (n as f32 - lines.len() as f32) * 0.32) / widths.iter().sum::<f32>();
    let m = sites.len();
    if n > m || n < lines.len() || scale <= 0. {
        return vec![];
    }
    let mut prev = vec![f32::INFINITY; m + 1];
    prev[0] = 0.;
    let mut back = vec![];
    for (k, &width) in widths.iter().enumerate() {
        let mut cost = vec![f32::INFINITY; m + 1];
        let mut parent = vec![0; m + 1];
        for a in k..=m - (n - k) {
            if !prev[a].is_finite() {
                continue;
            }
            let (j, i) = sites[a];
            let line = &lines[j];
            let h = line.height;
            let mut extra = 0.;
            let expected = width * scale;
            for b in i..line.spans.len() {
                let end = a + b - i + 1;
                if b > i {
                    extra += (line.gap(b) / h - 0.18).max(0.) * 2.;
                }
                let len = (line.spans[b].end - line.spans[i].start) as f32 / h;
                let split = if b + 1 < line.spans.len() {
                    (0.34 - line.gap(b + 1) / h).max(0.) * 3.
                } else {
                    0.
                };
                let v = prev[a] + (len / expected).ln().powi(2) + split + extra;
                if v < cost[end] {
                    cost[end] = v;
                    parent[end] = a;
                }
                if len > expected * 2. + 1. {
                    break;
                }
            }
        }
        back.push(parent);
        prev = cost;
    }
    if !prev[m].is_finite() {
        return vec![];
    }
    let mut end = m;
    let mut result = vec![];
    for k in (0..n).rev() {
        let a = back[k][end];
        let (j, i) = sites[a];
        let line = &lines[j];
        let last = sites[end - 1].1;
        let rect = line.parts[i..=last].iter().copied().reduce(union).unwrap();
        let ratio = rect[2] as f32 / (widths[k] * scale * line.height);
        let good = !(lines.len() > 1 && tokens[k].chars().count() == 1)
            && (0.5..1.7).contains(&ratio)
            && (0.55..2.4).contains(&scale)
            && (i..last).all(|k| line.gap(k + 1) < line.height * 0.75)
            && (i == 0 || line.gap(i) > line.height * 0.12)
            && (last + 1 == line.spans.len() || line.gap(last + 1) > line.height * 0.12);
        result.push((if good { rect } else { line.rect() }, good));
        end = a;
    }
    result.reverse();
    result
}

// Whole-page recognition keeps paragraph breaks but may join printed lines.
// Use the full sequence so a short final line cannot shift the following units.
fn line_breaks(lines: &[Line], lengths: &[f32]) -> Vec<usize> {
    let scale = lines.iter().map(Line::width).sum::<f32>() / lengths.iter().sum::<f32>();
    let spare = lines.len() - lengths.len();
    if spare == 0 {
        return (1..=lines.len()).collect();
    }
    let mut prev = vec![f32::INFINITY; spare + 1];
    prev[0] = 0.;
    let mut parents = vec![];
    for (i, &n) in lengths.iter().enumerate() {
        let mut cost = vec![f32::INFINITY; spare + 1];
        let mut back = vec![0; spare + 1];
        for (j, &prior) in prev.iter().enumerate() {
            let mut sum = 0.;
            for k in j..=spare {
                sum += lines[i + k].width();
                let error = prior + (sum / (n * scale)).ln().powi(2);
                if error < cost[k] {
                    cost[k] = error;
                    back[k] = j
                }
                if sum > n * scale * 2. && k > j {
                    break;
                }
            }
        }
        parents.push(back);
        prev = cost;
    }
    let mut k = spare;
    let mut out = vec![];
    for (i, parents) in parents.iter().enumerate().rev() {
        out.push(i + 1 + k);
        k = parents[k];
    }
    out.reverse();
    out
}

type Part = (usize, Range<usize>);

impl Doc {
    pub fn locate(&mut self, page: usize, w: u32, h: u32, pixels: &[u8]) {
        let ink = Ink::new(w, h, pixels);
        let mut groups: Vec<(Option<BoxPx>, Vec<Part>)> = vec![];
        for (i, u) in self.units.iter_mut().enumerate() {
            u.words.retain(|b| b.page != page);
            if u.figure.is_some() {
                continue;
            }
            let mut parts = vec![(u.page, u.bbox, 0)];
            if u.cell.is_none() {
                parts.extend(
                    u.joins
                        .iter()
                        .map(|j| (j.page, Some(j.bbox), j.original_offset)),
                );
            }
            for (k, &(p, b, start)) in parts.iter().enumerate() {
                if p != page {
                    continue;
                }
                let end = parts.get(k + 1).map_or(u.original.len(), |v| v.2);
                let g = if let Some(g) = groups.iter_mut().find(|g| g.0 == b) {
                    g
                } else {
                    groups.push((b, vec![]));
                    groups.last_mut().unwrap()
                };
                g.1.push((i, start..end));
            }
        }
        let all: Vec<_> = groups.iter().filter_map(|g| g.0).collect();
        let tables: Vec<_> = groups
            .iter()
            .filter(|(_, v)| self.units[v[0].0].cell.is_some())
            .filter_map(|g| g.0)
            .collect();
        for (bbox, units) in groups {
            let region = bbox.unwrap_or([0, 0, w, h]);
            let table = units.iter().all(|(i, _)| self.units[*i].cell.is_some());
            let mut lines = ink.lines(region, table || bbox.is_none(), bbox.is_none());
            if table {
                self.locate_table(page, region, &units, lines);
                continue;
            }
            if bbox.is_some() {
                lines.retain(|line| {
                    let [x, y, w, h] = line.rect();
                    !all.iter().any(|&b| {
                        b != region
                            && (b[0]..b[0] + b[2]).contains(&(x + w / 2))
                            && (b[1]..b[1] + b[3]).contains(&(y + h / 2))
                            && (y + h / 2).abs_diff(b[1] + b[3] / 2)
                                < (y + h / 2).abs_diff(region[1] + region[3] / 2)
                    })
                });
            }
            if bbox.is_none() {
                lines.retain(|l| {
                    let [x, y, a, b] = l.rect();
                    !tables.iter().any(|&[i, j, w, h]| {
                        (i..i + w).contains(&(x + a / 2))
                            && (j + h / 8..j + h - h / 8).contains(&(y + b / 2))
                    })
                });
            }
            let mut refs = vec![];
            for (i, range) in &units {
                for r in words(&self.units[*i].original[range.clone()]) {
                    refs.push((*i, r.start + range.start..r.end + range.start));
                }
            }
            let tokens: Vec<_> = refs
                .iter()
                .map(|(i, r)| &self.units[*i].original[r.clone()])
                .collect();
            let positions = if bbox.is_none() && lines.len() >= units.len() {
                let lengths: Vec<_> = units
                    .iter()
                    .map(|(i, _)| self.units[*i].original.chars().count().max(1) as f32)
                    .collect();
                let breaks = line_breaks(&lines, &lengths);
                let mut last = 0;
                let mut n = 0;
                let mut all = vec![];
                for ((i, _), end) in units.iter().zip(breaks) {
                    let ls = &lines[last..end];
                    last = end;
                    let m = words(&self.units[*i].original).len();
                    let pos = align(ls, &tokens[n..n + m]);
                    if pos.is_empty()
                        || ls.iter().any(|l| l.height <= 11.)
                            && (pos.iter().any(|p| !p.1)
                                || ls.iter().any(|l| {
                                    l.spans
                                        .windows(2)
                                        .any(|a| (a[1].start - a[0].end) as f32 > l.height)
                                }))
                    {
                        all.extend(vec![
                            (
                                ls.iter().map(Line::rect).reduce(union).unwrap(),
                                false
                            );
                            m
                        ])
                    } else {
                        all.extend(pos)
                    }
                    n += m;
                }
                all
            } else if self.units[units[0].0].kind == "callouts"
                || tokens.iter().any(|t| t.contains("___"))
            {
                vec![]
            } else {
                align(&lines, &tokens)
            };
            for (i, range) in &units {
                if range.is_empty() {
                    self.units[*i].words.push(Word {
                        range: range.clone(),
                        page,
                        rect: region,
                        exact: false,
                    });
                }
            }
            for (k, (i, range)) in refs.into_iter().enumerate() {
                let (rect, exact) = positions.get(k).copied().unwrap_or((region, false));
                self.units[i].words.push(Word {
                    range,
                    page,
                    rect,
                    exact,
                });
            }
        }
    }

    // A continuation repeats the header in the scan even though the editor
    // displays it once. Include it before matching physical rows and columns.
    fn locate_table(&mut self, page: usize, region: BoxPx, units: &[Part], mut lines: Vec<Line>) {
        let mut rows: Vec<Vec<usize>> = vec![];
        for (i, _) in units {
            if self.units[*i].cell.unwrap().1 == 0 || rows.is_empty() {
                rows.push(vec![])
            }
            rows.last_mut().unwrap().push(*i);
        }

        if self.units[units[0].0].cell.unwrap().0 != 0
            && let Some(header) = self.units.iter().position(|u| {
                u.cell == Some((0, 0)) && u.joins.iter().any(|j| j.page == page && j.bbox == region)
            })
        {
            let repeated = (header..self.units.len())
                .take_while(|&i| self.units[i].cell.is_some_and(|(r, _)| r == 0))
                .collect();
            rows.insert(0, repeated);
        }
        lines.retain(|l| l.width() > region[2] as f32 / 3.);
        // The crop can also contain a narrow caption above the grid.
        if lines.len() > rows.len() {
            lines.retain(|l| l.width() > region[2] as f32 / 2.);
        }
        let columns = rows[0].len();
        let full = |indices: &Vec<usize>| {
            indices.len() == columns
                && indices
                    .iter()
                    .all(|&i| !self.units[i].original.trim().is_empty())
        };
        let headers = rows.iter().take_while(|indices| !full(indices)).count();
        let missing = rows.len().saturating_sub(lines.len());
        // A merged header can occupy fewer physical lines than logical rows.
        // Never slide a complete row over a missing or extra body line.
        let skip = if missing > 0 && missing < headers {
            headers
        } else {
            0
        };
        let matched = lines.len() == rows.len() || skip > 0;
        let mut boundaries = vec![0..usize::MAX; columns - 1];
        let mut supported = false;
        if matched {
            for (row, l) in rows.iter().skip(missing).zip(&lines) {
                if !full(row) {
                    continue;
                }
                let mut gaps: Vec<_> = (1..l.spans.len())
                    .filter(|&i| l.gap(i) > l.height)
                    .collect();
                if gaps.len() < boundaries.len() {
                    continue;
                }
                gaps.sort_by_key(|&i| std::cmp::Reverse(l.gap(i) as u32));
                gaps.truncate(boundaries.len());
                gaps.sort_unstable();
                for (b, i) in boundaries.iter_mut().zip(gaps) {
                    b.start = b.start.max(l.spans[i - 1].end);
                    b.end = b.end.min(l.spans[i].start);
                }
                supported = true;
            }
        }
        // Use a shared gap between columns, not an equal-width estimate. A
        // missing cell must not shift every following value to the left.
        let reliable = supported && boundaries.iter().all(|b| !b.is_empty());
        let cuts = boundaries
            .iter()
            .map(|b| b.start.midpoint(b.end))
            .collect::<Vec<_>>();
        for (r, indices) in rows.iter().enumerate() {
            let mut cells = vec![];
            if reliable && r >= skip && indices.len() == columns {
                let l = &lines[r - missing];
                let mut a = 0;
                for (&i, b) in indices.iter().zip(cuts.iter().copied().chain([usize::MAX])) {
                    let end = l.spans.partition_point(|span| span.end <= b);
                    if (end == a) != self.units[i].original.trim().is_empty()
                        || l.spans.get(end).is_some_and(|span| span.start < b)
                    {
                        cells.clear();
                        break;
                    }
                    if end > a {
                        cells.push(Line {
                            height: l.height,
                            spans: l.spans[a..end].to_vec(),
                            parts: l.parts[a..end].to_vec(),
                        });
                    }
                    a = end;
                }
            }
            let mut cells = cells.into_iter();
            for (col, &i) in indices.iter().enumerate() {
                let u = &mut self.units[i];
                let mut rect = region;
                rect[0] += region[2] * col as u32 / indices.len() as u32;
                rect[1] += region[3] * r as u32 / rows.len() as u32;
                rect[2] = (region[2] / indices.len() as u32).max(1);
                rect[3] = (region[3] / rows.len() as u32).max(1);
                let ranges = words(&u.original);
                if ranges.is_empty() {
                    u.words.push(Word {
                        range: 0..0,
                        page,
                        rect,
                        exact: false,
                    });
                    continue;
                }
                let mut pos = vec![];
                if let Some(cell) = cells.next() {
                    rect = cell.rect();
                    pos = align(
                        &[cell],
                        &ranges
                            .iter()
                            .map(|r| &u.original[r.clone()])
                            .collect::<Vec<_>>(),
                    );
                }
                for (j, range) in ranges.into_iter().enumerate() {
                    let (rect, exact) = if rect[3] < 18 && pos.iter().any(|p| !p.1) {
                        (rect, false)
                    } else {
                        pos.get(j).copied().unwrap_or((rect, false))
                    };
                    u.words.push(Word {
                        range,
                        page,
                        rect,
                        exact,
                    });
                }
            }
        }
    }
}

#[test]
#[ignore = "uses local benchmark results"]
fn measure() -> anyhow::Result<()> {
    use std::path::Path;
    let root = Path::new("../.runs");
    let out = root.join("placed");
    std::fs::create_dir_all(&out)?;
    for entry in std::fs::read_dir(root.join("desktop"))? {
        let dir = entry?.path();
        if !dir.join("document.json").exists() {
            continue;
        }
        let mut doc = Doc::load(&dir)?;
        for i in 0..doc.pages {
            let im = image::open(dir.join(format!("{i}.png")))?.into_rgba8();
            let start = std::time::Instant::now();
            doc.locate(i, im.width(), im.height(), im.as_raw());
            println!("TIME {} {i} {:?}", doc.name, start.elapsed());
        }
        crate::native_text::locate(&mut doc, &dir)?;
        let words = doc
            .units
            .iter()
            .flat_map(|u| &u.words)
            .filter(|w| !w.range.is_empty())
            .collect::<Vec<_>>();
        println!(
            "Placed {}/{} words",
            words.iter().filter(|w| w.exact).count(),
            words.len()
        );
        let base = out.join(dir.file_name().unwrap());
        std::fs::write(base.with_extension("json"), serde_json::to_vec(&doc)?)?;
        if std::env::var_os("SCAN_EDITOR_EXPORT_SAMPLES").is_none() {
            continue;
        }
        crate::original::export(&doc, &dir, &base.with_extension("before.pdf"))?;
        for page in 0..doc.pages {
            let mut targets = vec![];
            for (i, u) in doc.units.iter().enumerate() {
                if u.furniture() {
                    continue;
                }
                if let Some(w) = u
                    .words
                    .iter()
                    .find(|w| w.page == page && w.exact && w.range.start > 0 && w.range.len() >= 4)
                {
                    targets.push((i, w.range.clone()));
                }
            }
            if targets.len() < 4 {
                for (i, u) in doc.units.iter().enumerate() {
                    for w in u
                        .words
                        .iter()
                        .rev()
                        .filter(|w| w.page == page && w.exact && w.range.len() >= 4)
                    {
                        if !targets.contains(&(i, w.range.clone())) {
                            targets.push((i, w.range.clone()));
                        }
                    }
                }
            }
            let mut targets = targets.into_iter().take(4).enumerate().collect::<Vec<_>>();
            targets.sort_by_key(|(_, (i, r))| (*i, std::cmp::Reverse(r.start)));
            for (k, (i, r)) in targets {
                let u = &mut doc.units[i];
                if k < 2 {
                    let mut text = u.text.clone();
                    text.replace_range(r.clone(), if k == 0 { "Revised" } else { "Verified" });
                    doc.edit(i, text, false);
                    if k == 1 {
                        let e = doc.units[i].edits();
                        doc.units[i].fixes = e
                            .iter()
                            .filter(|e| e.old == r)
                            .map(|e| e.old.clone())
                            .collect();
                    }
                } else {
                    u.notes.push(crate::doc::Note {
                        quote: u.text[r.clone()].into(),
                        range: r,
                        body: if k == 2 {
                            "Review this".into()
                        } else {
                            String::new()
                        },
                    });
                }
            }
        }
        crate::original::export(&doc, &dir, &base.with_extension("pdf"))?;
    }
    Ok(())
}
