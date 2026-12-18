// Use the same page transform as the scan renderer. Only page glyphs count:
// text in an existing note or an old OCR layer is not printed page text.
use crate::{doc::Doc, layout::BoxPx};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageData, ImageDrawProps,
    InterpreterCache, InterpreterSettings, RenderContent, SoftMask, TransformExt,
    font::{Glyph, GlyphRun},
    hayro_cmap::BfString,
    hayro_syntax::{Pdf, page::Page},
    interpret_page,
    kurbo::{Affine, BezPath, Point, Rect, Shape},
};
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
pub struct Text {
    capture: bool,
    pub runs: Vec<Vec<Letter>>,
    pub scan: Option<Scan>,
    images: usize,
    visible: bool,
    words: Vec<(String, Rect)>,
    next: Option<Point>,
}

pub struct Letter {
    pub code: u32,
    pub transform: Affine,
    pub bounds: Rect,
    pub text: String,
}

pub struct Scan {
    pub id: (u32, u16),
    pub pixels: image::RgbImage,
    pub transform: Affine,
}

impl Device<'_> for Text {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
    fn draw_image(&mut self, image: Image<'_, '_>, props: ImageDrawProps<'_>) {
        if !self.capture {
            return;
        }
        self.images += 1;
        if self.images > 1 {
            self.scan = None;
            return;
        }
        let Image::Raster(raster) = image else { return };
        let id = raster.stream().obj_id();
        raster.with_rgba(
            |data, alpha| {
                if alpha.is_some() {
                    return;
                }
                let pixels = match data {
                    ImageData::Rgb(d) => image::RgbImage::from_raw(d.width, d.height, d.data),
                    ImageData::Luma(d) => image::GrayImage::from_raw(d.width, d.height, d.data)
                        .map(|im| image::DynamicImage::ImageLuma8(im).into_rgb8()),
                };
                self.scan = pixels.map(|pixels| Scan {
                    id: (id.obj_number, id.gen_number as u16),
                    pixels,
                    transform: props.transform,
                });
            },
            None,
        );
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, mode: &DrawMode) {
        if matches!(mode, DrawMode::Invisible) {
            return;
        }
        let mut letters = vec![];
        for g in run.glyphs() {
            let text = match g.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => String::from("�"),
            };
            if self.capture {
                letters.push(Letter {
                    code: g.char_code(),
                    transform: props.transform * g.transform(),
                    bounds: Rect::ZERO,
                    text: text.clone(),
                });
            }
            if text.trim().is_empty() {
                self.next = None;
                continue;
            }
            self.visible = true;
            let Glyph::Outline(outline) = &**g else {
                self.next = None;
                continue;
            };
            let transform = props.transform * g.transform();
            let origin = transform * Point::ZERO;
            let bounds = (transform * outline.outline()).bounding_box();
            if let Some(l) = letters.last_mut() {
                l.bounds = bounds;
            }
            if bounds.is_zero_area() {
                self.next = None;
                continue;
            }
            if let Some(next) = self.next
                && let Some((word, prev)) = self.words.last_mut()
                && origin.distance(next) < prev.height().max(bounds.height()) * 0.12
            {
                word.push_str(&text);
                *prev = prev.union(bounds);
            } else {
                self.words.push((text, bounds));
            }
            self.next = Some(
                outline
                    .advance_width()
                    .map(|a| transform * Point::new(a as f64, 0.))
                    .unwrap_or(Point::new(bounds.x1, origin.y)),
            );
        }
        if !letters.is_empty() {
            self.runs.push(letters)
        }
    }
}

fn contains([x, y, w, h]: BoxPx, r: Rect) -> bool {
    (x..x + w).contains(&(r.center().x as u32)) && (y..y + h).contains(&(r.center().y as u32))
}

// A row label can span several lines, with the values vertically centered
// alongside it. Use the median printed position of the matching cells, not
// the baseline of the first unique word (often a superscripted identifier).
fn select_row(
    candidates: &mut Vec<&(String, Rect)>,
    tokens: &[String],
    refs: &[(usize, usize)],
) -> bool {
    candidates.retain(|(s, _)| tokens.contains(s));
    // Each cell gets one vote, even if its name contains many words.
    let mut cells = BTreeMap::new();
    for (token, &(cell, _)) in tokens.iter().zip(refs) {
        let mut hits = candidates.iter().filter(|(s, _)| s == token);
        if let Some((_, r)) = hits.next()
            && hits.next().is_none()
        {
            cells
                .entry(cell)
                .and_modify(|b: &mut Rect| *b = b.union(*r))
                .or_insert(*r);
        }
    }
    let mut anchors = cells.into_values().collect::<Vec<_>>();
    if anchors.is_empty() {
        // Repeated headings such as Min% and Max% can still identify a
        // single physical line. Never choose between two identical rows.
        if let Some((_, first)) = candidates.first()
            && candidates.iter().all(|(_, r)| overlaps(*r, *first))
        {
            candidates.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
            return true;
        }
        candidates.clear();
        return false;
    }
    anchors.sort_by(|a, b| a.center().y.total_cmp(&b.center().y));
    let band = anchors[anchors.len() / 2];
    if anchors.iter().filter(|&&r| overlaps(r, band)).count() <= anchors.len() / 2 {
        candidates.clear();
        return false;
    }
    candidates.retain(|(_, r)| overlaps(*r, band));
    candidates.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
    true
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.y0 < b.y1 && b.y0 < a.y1
}

impl Text {
    fn apply(&self, doc: &mut Doc, page: usize) {
        let mut groups = BTreeMap::new();
        for (i, u) in doc.units.iter().enumerate() {
            for (j, _) in u.words.iter().enumerate().filter(|(_, w)| w.page == page) {
                let region = if u.page == page {
                    u.bbox
                } else {
                    u.joins.iter().find(|v| v.page == page).map(|j| j.bbox)
                };
                let row = u.cell.map(|c| c.0);
                groups
                    .entry((region, row))
                    .or_insert_with(Vec::new)
                    .push((i, j));
            }
        }
        for ((region, row), refs) in groups {
            let tokens = refs
                .iter()
                .map(|&(i, j)| {
                    let u = &doc.units[i];
                    u.original[u.words[j].range.clone()].to_lowercase()
                })
                .collect::<Vec<_>>();
            let mut candidates = self
                .words
                .iter()
                .filter(|(_, r)| region.is_none_or(|b| contains(b, *r)))
                .collect::<Vec<_>>();
            let anchored = row.is_some() && select_row(&mut candidates, &tokens, &refs);
            for (k, (i, j)) in refs.into_iter().enumerate() {
                let w = &mut doc.units[i].words[j];
                w.exact = false;
                let token = &tokens[k];
                if token.is_empty() {
                    continue;
                }
                let hits = candidates
                    .iter()
                    .filter(|(s, _)| s == token)
                    .collect::<Vec<_>>();
                if hits.is_empty()
                    || (hits.len() > 1 && !anchored)
                    || hits.len() != tokens.iter().filter(|s| *s == token).count()
                {
                    continue;
                }
                let rank = tokens[..k].iter().filter(|s| *s == token).count();
                let rect = hits[rank].1;
                let x = rect.x0.floor() as u32;
                let y = rect.y0.floor() as u32;
                w.rect = [
                    x,
                    y,
                    (rect.x1.ceil() as u32).saturating_sub(x).max(1),
                    (rect.y1.ceil() as u32).saturating_sub(y).max(1),
                ];
                w.exact = true;
            }
        }
    }
}

pub fn inspect<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>, capture: bool) -> Text {
    let (width, height) = page.render_dimensions();
    let scale = 200. / 72.;
    let transform = Affine::scale(scale) * page.initial_transform(true).to_kurbo();
    let mut context = Context::new(
        transform,
        Rect::new(0., 0., width as f64 * scale, height as f64 * scale),
        cache,
        page.xref(),
        InterpreterSettings {
            render_content: RenderContent::PAGE,
            ..Default::default()
        },
    );
    let mut text = Text {
        capture,
        ..Default::default()
    };
    interpret_page(page, &mut context, &mut text);
    for (s, _) in &mut text.words {
        *s = s.to_lowercase();
    }
    text
}

impl Text {
    pub fn locate(&self, doc: &mut Doc, i: usize) -> Option<Vec<[f32; 4]>> {
        if !self.visible {
            return None;
        }
        self.apply(doc, i);
        Some(
            self.words
                .iter()
                .map(|(_, r)| {
                    [
                        r.x0 as f32,
                        r.y0 as f32,
                        r.width() as f32,
                        r.height() as f32,
                    ]
                })
                .collect(),
        )
    }
}

pub fn locate(doc: &mut Doc, dir: &Path) -> anyhow::Result<()> {
    let path = dir.join("original.pdf");
    if path.exists() {
        let pdf = Pdf::new(std::fs::read(path)?)?;
        let cache = InterpreterCache::new();
        for (i, page) in pdf.pages().iter().take(doc.pages).enumerate() {
            inspect(page, &cache, false).locate(doc, i);
        }
    }
    Ok(())
}
