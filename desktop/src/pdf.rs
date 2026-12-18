use crate::doc::{Doc, Unit};
use anyhow::{Result, anyhow};
use krilla::{
    Document,
    color::rgb,
    geom::{PathBuilder, Point, Rect, Size},
    image::Image,
    page::PageSettings,
    paint::Fill,
    text::{Font, TextDirection},
};
use similar::ChangeTag::{self, *};
use std::{fs, path::Path};

type Runs = Vec<(ChangeTag, String, bool)>;
const WIDTH: f32 = 612.;
const HEIGHT: f32 = 792.;
const LEFT: f32 = 42.;
const BODY: f32 = WIDTH - 2. * LEFT;
const LINE: f32 = 16.;
struct Word {
    x: f32,
    w: f32,
    tag: ChangeTag,
    marked: bool,
    text: String,
}
struct Line {
    picture: Option<(Image, Size)>,
    words: Vec<Word>,
    edges: Vec<f32>,
    heading: bool,
}
struct Layout {
    face: ttf_parser::Face<'static>,
    lines: Vec<Line>,
}

impl Layout {
    fn row(&mut self, cells: Vec<(f32, Runs)>, heading: bool) {
        let mut left = LEFT;
        let mut edges = vec![LEFT];
        let mut words = vec![vec![]];
        let size = if heading { 13. } else { 10. };
        for (width, runs) in cells {
            let mut index = 0;
            let mut x = left + 5.;
            for (tag, run, marked) in runs {
                for token in run.split_inclusive(char::is_whitespace) {
                    let mut word = String::new();
                    let mut w = 0.;
                    for c in token.chars() {
                        let advance = self
                            .face
                            .glyph_index(c)
                            .and_then(|id| self.face.glyph_hor_advance(id))
                            .unwrap_or(self.face.units_per_em())
                            as f32
                            * size
                            / self.face.units_per_em() as f32;
                        if w + advance > width - 10. && !word.is_empty() {
                            if x > left + 5. {
                                index += 1;
                                if words.len() <= index {
                                    words.push(vec![])
                                }
                            }
                            words[index].push(Word {
                                x: left + 5.,
                                w,
                                tag,
                                marked,
                                text: std::mem::take(&mut word),
                            });
                            index += 1;
                            if words.len() <= index {
                                words.push(vec![])
                            }
                            x = left + 5.;
                            w = 0.;
                        }
                        w += advance;
                        word.push(c);
                    }
                    if x + w > left + width - 5. && x > left + 5. {
                        index += 1;
                        if words.len() <= index {
                            words.push(vec![])
                        }
                        x = left + 5.;
                    }
                    words[index].push(Word {
                        x,
                        w,
                        tag,
                        marked,
                        text: word,
                    });
                    x += w;
                }
            }
            left += width;
            edges.push(left);
        }
        if edges.len() == 2 {
            edges.clear()
        }
        for line in words {
            self.lines.push(Line {
                picture: None,
                words: line,
                edges: edges.clone(),
                heading,
            })
        }
    }
    fn label(&mut self, s: impl Into<String>, heading: bool) {
        self.row(vec![(BODY, vec![(Equal, s.into(), false)])], heading)
    }
    fn page(&mut self, pdf: &mut Document, font: &Font) {
        let mut remaining = self.lines.as_slice();
        while !remaining.is_empty() {
            let mut space = HEIGHT - 2. * LEFT;
            let n = remaining
                .iter()
                .take_while(|line| {
                    space -= line
                        .picture
                        .as_ref()
                        .map_or(LINE, |(_, size)| size.height());
                    space >= 0.
                })
                .count()
                .max(1);
            let lines = &remaining[..n];
            remaining = &remaining[n..];
            let mut page = pdf.start_page_with(PageSettings::from_wh(WIDTH, HEIGHT).unwrap());
            let mut surface = page.surface();
            let mut y = LEFT;
            for line in lines {
                if let Some((image, size)) = &line.picture {
                    surface.push_transform(&krilla::geom::Transform::from_translate(LEFT, y));
                    surface.draw_image(image.clone(), *size);
                    surface.pop();
                    y += size.height();
                    continue;
                }
                let mut rect = |x, y, w, h, color: rgb::Color| {
                    let mut path = PathBuilder::new();
                    if let Some(r) = Rect::from_xywh(x, y, w, h) {
                        path.push_rect(r);
                        surface.set_fill(Some(Fill {
                            paint: color.into(),
                            ..Default::default()
                        }));
                        surface.draw_path(&path.finish().unwrap());
                    }
                };
                if line.heading {
                    rect(LEFT, y, BODY, LINE, rgb::Color::new(224, 239, 235));
                }
                if !line.edges.is_empty() {
                    let gray = rgb::Color::new(195, 207, 209);
                    for &x in &line.edges {
                        rect(x, y, 0.6, LINE, gray)
                    }
                    rect(LEFT, y + LINE - 0.5, BODY, 0.5, gray);
                }
                for word in &line.words {
                    if word.marked {
                        rect(
                            word.x,
                            y + 1.,
                            word.w,
                            LINE - 2.,
                            rgb::Color::new(255, 230, 145),
                        );
                    }
                    let color = ink(word.tag);
                    if word.tag != Equal {
                        rect(
                            word.x,
                            y + if word.tag == Delete { 8. } else { 14. },
                            word.w,
                            0.8,
                            color,
                        )
                    }
                }
                for word in &line.words {
                    surface.set_fill(Some(Fill {
                        paint: ink(word.tag).into(),
                        ..Default::default()
                    }));
                    surface.draw_text(
                        Point::from_xy(word.x, y + 12.),
                        font.clone(),
                        if line.heading { 13. } else { 10. },
                        word.text.trim_end(),
                        false,
                        TextDirection::Auto,
                    );
                }
                y += LINE;
            }
        }
        self.lines.clear();
    }
}
fn ink(tag: ChangeTag) -> rgb::Color {
    match tag {
        Equal => rgb::Color::new(26, 45, 55),
        Delete => rgb::Color::new(178, 38, 57),
        Insert => rgb::Color::new(0, 113, 85),
    }
}
fn runs(u: &Unit, red: bool, note_base: Option<usize>) -> Runs {
    let source = if red {
        u.diff()
    } else {
        vec![(Equal, u.text.clone())]
    };
    let mut result = vec![];
    let mut pos = 0;
    let mut deleted = false;
    for (tag, value) in source {
        if tag == Delete {
            result.push((tag, value, false));
            deleted = true;
            continue;
        }
        if deleted && tag == Insert {
            result.push((Equal, " ".into(), false))
        }
        deleted = false;
        let end = pos + value.len();
        let mut cuts = vec![end];
        if note_base.is_some() {
            for note in &u.notes {
                cuts.extend(
                    [note.range.start, note.range.end]
                        .into_iter()
                        .filter(|&p| p > pos && p < end),
                );
            }
            cuts.sort_unstable();
            cuts.dedup();
        }
        for cut in cuts {
            let marked = note_base.is_some() && u.notes.iter().any(|n| n.range.contains(&pos));
            result.push((tag, u.text[pos..cut].into(), marked));
            if let Some(base) = note_base {
                for (j, _) in u
                    .notes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.range.end == cut && !n.range.is_empty())
                {
                    result.push((Equal, format!("[{}]", base + j + 1), false));
                }
            }
            pos = cut;
        }
    }
    result
}
#[derive(Clone, Copy, PartialEq)]
pub enum Copy {
    Original,
    OriginalRed,
    Clean,
    Marked,
}
impl Copy {
    pub fn name(self) -> &'static str {
        match self {
            Self::Original => "scan.pdf",
            Self::OriginalRed => "scan-marked.pdf",
            Self::Clean => "clean.pdf",
            Self::Marked => "redline.pdf",
        }
    }
}
pub fn export(doc: &Doc, dir: &Path, dest: &Path, kind: Copy) -> Result<()> {
    if kind == Copy::Original {
        return crate::original::export(doc, dir, dest);
    }
    if kind == Copy::OriginalRed {
        return crate::original::export_red(doc, dir, dest);
    }
    let red = kind == Copy::Marked;
    let bytes = rune_text_fonts::fonts::default_fonts::native_inter_bytes(0);
    let font = Font::new(bytes.to_vec().into(), 0).unwrap();
    let mut pdf = Document::new();
    let mut layout = Layout {
        face: ttf_parser::Face::parse(bytes, 0).unwrap(),
        lines: vec![],
    };
    let mut notes = vec![];
    let slots = doc.baseline();
    let blocks = doc.blocks();
    for page in 0..doc.pages {
        if red {
            layout.label("REDLINE   /   Changes from the scanned original", true);
            layout.label(
                "Struck through = removed     •     Underlined = added",
                false,
            );
        }
        let mut cells = vec![];
        let furniture = |top: bool| {
            doc.units.iter().enumerate().filter_map(move |(i, u)| {
                (u.page == page && u.furniture() && u.kind.starts_with("header") == top)
                    .then_some(i)
            })
        };
        let body = slots
            .iter()
            .zip(&blocks)
            .filter(|(slot, _)| doc.units[**slot].page == page)
            .flat_map(|(_, r)| r.clone());
        for i in furniture(true).chain(body).chain(furniture(false)) {
            let u = &doc.units[i];
            if !cells.is_empty() && u.cell.is_none_or(|(_, c)| c == 0) {
                let w = BODY / cells.len() as f32;
                layout.row(cells.drain(..).map(|v| (w, v)).collect(), false);
            }
            if red && let Some(msg) = doc.movement(i) {
                layout.label(msg, true)
            }
            if let Some(name) = &u.figure {
                let path = dir.join(name);
                let (w, h) = image::image_dimensions(&path)?;
                let scale = (BODY / w as f32).min((HEIGHT - 2. * LEFT) / h as f32);
                let image =
                    Image::from_png(fs::read(path)?.into(), true).map_err(|e| anyhow!(e))?;
                let size = Size::from_wh(w as f32 * scale, h as f32 * scale).unwrap();
                layout.lines.push(Line {
                    picture: Some((image, size)),
                    words: vec![],
                    edges: vec![],
                    heading: false,
                });
                continue;
            }
            let body = runs(u, red, red.then_some(notes.len()));
            for n in &u.notes {
                notes.push(format!("[{}] “{}”  {}", notes.len() + 1, n.quote, n.body));
            }
            if u.cell.is_some() {
                cells.push(body)
            } else {
                layout.row(vec![(BODY, body)], u.title)
            }
        }
        if !cells.is_empty() {
            let w = BODY / cells.len() as f32;
            layout.row(cells.into_iter().map(|v| (w, v)).collect(), false);
        }
        if page + 1 < doc.pages {
            layout.page(&mut pdf, &font)
        }
    }
    if red && !notes.is_empty() {
        layout.label("Notes and highlights", true);
        for n in notes {
            layout.label(n, false)
        }
    }
    if red {
        layout.label("Summary of changes", true);
        layout.row(
            vec![
                (150., vec![(Equal, "Location".into(), false)]),
                (BODY - 150., vec![(Equal, "Change".into(), false)]),
            ],
            false,
        );
        for (i, u) in doc
            .units
            .iter()
            .enumerate()
            .filter(|(_, u)| u.text != u.original)
        {
            layout.row(
                vec![
                    (150., vec![(Equal, u.label(i), false)]),
                    (BODY - 150., runs(u, true, None)),
                ],
                false,
            );
        }
    }
    layout.page(&mut pdf, &font);
    fs::write(dest, pdf.finish().map_err(|e| anyhow!("{e:?}"))?)?;
    Ok(())
}

#[test]
fn figure_moves_with_its_image_in_both_exports() -> Result<()> {
    let dir = tempfile::tempdir()?;
    image::RgbImage::from_pixel(50, 10, image::Rgb([220, 0, 0]))
        .save(dir.path().join("figure.png"))?;
    let mut d = Doc {
        pages: 1,
        units: vec![
            Unit {
                text: "Title".into(),
                ..Default::default()
            },
            Unit {
                figure: Some("figure.png".into()),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    for red in [false, true] {
        let mut top = vec![];
        for delta in [None, Some(-1)] {
            d.move_block(1, delta);
            let path = dir.path().join("out.pdf");
            export(
                &d,
                dir.path(),
                &path,
                if red { Copy::Marked } else { Copy::Clean },
            )?;
            let page = crate::import::images(&path)?.remove(0).to_rgb8();
            top.push(
                (0..page.height())
                    .find(|&y| page.get_pixel(300, y)[1] < 50)
                    .unwrap(),
            );
        }
        if !red {
            assert!(top[1] < top[0])
        }
    }
    Ok(())
}
