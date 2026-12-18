// Use the same page transform as the scan renderer. Only page glyphs count:
// text in an existing note or an old OCR layer is not printed page text.
use crate::{doc::Doc, layout::BoxPx};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, RenderContent, SoftMask, TransformExt,
    font::{Glyph, GlyphRun},
    hayro_cmap::BfString,
    hayro_syntax::Pdf,
    interpret_page,
    kurbo::{Affine, BezPath, Point, Rect, Shape},
};
use std::path::Path;

#[derive(Default)]
struct Text {
    visible: bool,
    words: Vec<(String, Rect)>,
    next: Option<Point>,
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
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, mode: &DrawMode) {
        if matches!(mode, DrawMode::Invisible) {
            return;
        }
        for g in run.glyphs() {
            let text = match g.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => String::from("�"),
            };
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
    }
}

fn contains([x, y, w, h]: BoxPx, r: Rect) -> bool {
    (x..x + w).contains(&(r.center().x as u32)) && (y..y + h).contains(&(r.center().y as u32))
}

impl Text {
    fn apply(&self, doc: &mut Doc, page: usize) {
        // Anchor repeated values to the printed row, never to the nearest
        // estimated grid square. Ambiguous cells are left for a margin note.
        let mut groups = std::collections::BTreeMap::new();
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
            let mut anchored = false;
            if row.is_some() {
                for token in &tokens {
                    let mut hits = candidates.iter().filter(|(s, _)| s == token);
                    if let Some((_, anchor)) = hits.next()
                        && hits.next().is_none()
                    {
                        let y = anchor.center().y;
                        candidates.retain(|(_, r)| r.y0 <= y && y <= r.y1);
                        candidates.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
                        anchored = true;
                        break;
                    }
                }
            }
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

pub fn locate(doc: &mut Doc, dir: &Path) -> anyhow::Result<Vec<bool>> {
    let path = dir.join("original.pdf");
    let mut visible = vec![false; doc.pages];
    if path.exists() {
        let pdf = Pdf::new(std::fs::read(path)?)?;
        let cache = InterpreterCache::new();
        for (i, page) in pdf.pages().iter().take(doc.pages).enumerate() {
            let (width, height) = page.render_dimensions();
            let scale = 200. / 72.;
            let transform = Affine::scale(scale) * page.initial_transform(true).to_kurbo();
            let mut context = Context::new(
                transform,
                Rect::new(0., 0., width as f64 * scale, height as f64 * scale),
                &cache,
                pdf.xref(),
                InterpreterSettings {
                    render_content: RenderContent::PAGE,
                    ..Default::default()
                },
            );
            let mut text = Text::default();
            interpret_page(page, &mut context, &mut text);
            if text.visible {
                for (s, _) in &mut text.words {
                    *s = s.to_lowercase();
                }
                text.apply(doc, i);
                visible[i] = true;
            }
        }
    }
    Ok(visible)
}
