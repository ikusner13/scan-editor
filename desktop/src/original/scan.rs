use super::*;
use crate::native_text::Scan;
use hayro::hayro_interpret::{
    InterpreterSettings,
    kurbo::{Affine, PathEl, Point, Rect, Shape},
};
use hayro_font::{FontCache, FontGlyph, StandardFont};
use image::{Rgb, RgbImage};

// Use the same dark-stroke threshold as position::Ink.
fn ink(pixel: Rgb<u8>) -> bool {
    pixel[1] < 135
}

struct Glyph {
    ch: char,
    x: i32,
    dots: Vec<(i32, i32, Rgb<u8>)>,
}

struct Sample {
    rect: BoxPx,
    glyphs: Vec<Glyph>,
    baseline: i32,
    height: i32,
    slope: f32,
}

// Work in source pixels, including the sub-pixel edges lost at OCR resolution.
fn sample(scan: &Scan, rect: BoxPx, word: &str) -> Option<Sample> {
    let [x, y, w, h] = rect.map(f64::from);
    let inv = scan.transform.inverse();
    let bounds = inv.transform_rect_bbox(Rect::new(x, y, x + w, y + h));
    let im = &scan.pixels;
    let pad = inv.as_coeffs()[0].ceil() as u32;
    let mut left = (bounds.x0.floor() as u32).saturating_sub(pad);
    let mut right = (bounds.x1.ceil() as u32)
        .saturating_add(pad)
        .min(im.width());
    let mut top = (bounds.y0.floor() as u32).saturating_sub(pad);
    let mut bottom = (bounds.y1.ceil() as u32)
        .saturating_add(pad)
        .min(im.height());
    let edge = |u| (top..bottom).any(|v| ink(im[(u, v)]));
    while left > 0 && left < im.width() && edge(left) {
        left -= 1;
    }
    while right < im.width() && right > 0 && edge(right - 1) {
        right += 1;
    }
    let row = |v| (left..right).any(|u| ink(im[(u, v)]));
    while top > 0 && top < im.height() && row(top) {
        top -= 1;
    }
    while bottom < im.height() && bottom > 0 && row(bottom - 1) {
        bottom += 1;
    }
    let mut groups = vec![];
    let mut dots = vec![];
    for u in left..right {
        let count = dots.len();
        for v in top..bottom {
            let p = im[(u, v)];
            if ink(p) {
                dots.push((u as i32, v as i32, p));
            }
        }
        if count == dots.len() && count > 0 {
            groups.push(std::mem::take(&mut dots));
        }
    }
    if !dots.is_empty() {
        groups.push(dots);
    }
    if groups.len() != word.chars().count() || groups.is_empty() {
        return None;
    }
    let mut glyphs = vec![];
    let mut bases = vec![];
    let mut min_y = i32::MAX;
    for (dots, ch) in groups.into_iter().zip(word.chars()) {
        let x = (dots.first()?.0 + dots.last()?.0) / 2;
        let bottom = dots.iter().map(|p| p.1).max()?;
        min_y = min_y.min(dots.iter().map(|p| p.1).min()?);
        if !"gjpqy,;".contains(ch) {
            bases.push(bottom)
        }
        glyphs.push(Glyph { ch, x, dots });
    }
    bases.sort_unstable();
    let baseline = bases
        .get(bases.len() / 2)
        .copied()
        .unwrap_or(glyphs[0].dots.iter().map(|p| p.1).max()?);
    Some(Sample {
        rect,
        glyphs,
        baseline,
        height: baseline - min_y + 1,
        slope: 0.,
    })
}

impl Sample {
    fn center(&self) -> i32 {
        (self.glyphs[0].x + self.glyphs.last().unwrap().x) / 2
    }
    fn same_line(&self, other: &Self) -> bool {
        let [_, y, _, h] = self.rect;
        let [_, v, _, b] = other.rect;
        y < v + b && v < y + h
    }
    fn base(&self, x: i32) -> i32 {
        self.baseline + ((x - self.center()) as f32 * self.slope).round() as i32
    }
}

// Standard Courier supplies only characters missing from the page. Rasterize
// into the same ink as the donors, including binary output for fax scans.
fn fitted(ch: char, pitch: i32, height: i32, color: Rgb<u8>) -> Option<Vec<(i32, i32, Rgb<u8>)>> {
    use ab_glyph_rasterizer::{Rasterizer, point};
    if !ch.is_ascii_graphic() {
        return None;
    }
    let cache = FontCache::new();
    let face = cache.standard_font(
        StandardFont::Courier,
        &InterpreterSettings::default().font_resolver,
    )?;
    let outline = |c| {
        let code = face.read_code(&[c], 0);
        let FontGlyph::Outline(g) = face.glyph(face.map_code(code), code) else {
            return None;
        };
        Some(g.outline())
    };
    let path = outline(ch as u8)?;
    let bounds = path.bounding_box();
    let digit = ch.is_ascii_digit();
    let scale = height as f64
        / if digit {
            bounds.height()
        } else {
            outline(b'H')?.bounding_box().height()
        };
    let sx = scale.min(pitch as f64 / bounds.width());
    let w = (bounds.width() * sx).ceil() as usize;
    let h = (bounds.height() * scale).ceil() as usize;
    if w == 0 || h == 0 {
        return None;
    }
    let mut r = Rasterizer::new(w, h);
    let map = |p: Point| {
        point(
            ((p.x - bounds.x0) * sx) as f32,
            ((bounds.y1 - p.y) * scale) as f32,
        )
    };
    let mut start = point(0., 0.);
    let mut prev = start;
    for &el in path.elements() {
        match el {
            PathEl::MoveTo(p) => {
                start = map(p);
                prev = start;
            }
            PathEl::LineTo(p) => {
                r.draw_line(prev, map(p));
                prev = map(p);
            }
            PathEl::QuadTo(a, p) => {
                r.draw_quad(prev, map(a), map(p));
                prev = map(p);
            }
            PathEl::CurveTo(a, b, p) => {
                r.draw_cubic(prev, map(a), map(b), map(p));
                prev = map(p);
            }
            PathEl::ClosePath => {
                r.draw_line(prev, start);
                prev = start;
            }
        }
    }
    let mut dots = vec![];
    r.for_each_pixel_2d(|x, y, a| {
        if a >= 0.5 {
            dots.push((
                x as i32 - w as i32 / 2,
                y as i32
                    - if digit {
                        height
                    } else {
                        (bounds.y1 * scale).ceil() as i32
                    }
                    + 1,
                color,
            ))
        }
    });
    (!dots.is_empty()).then_some(dots)
}

fn paint(im: &mut RgbImage, samples: &[Sample], change: &Replacement) -> Option<BoxPx> {
    let target = samples.iter().find(|s| s.rect == change.rect)?;
    let mut advances = samples
        .iter()
        .filter(|s| target.same_line(s))
        .flat_map(|s| s.glyphs.windows(2).map(|g| g[1].x - g[0].x))
        .collect::<Vec<_>>();
    advances.sort_unstable();
    let pitch = advances
        .get(advances.len() / 2)
        .copied()
        .unwrap_or(target.height);
    // Only tighten the pitch as far as observed on this line. Never
    // scale down the strokes or close the last gap between two glyphs.
    let count = change.new.chars().count();
    if count > im.width() as usize {
        return None;
    }
    let tightest = if count > target.glyphs.len() {
        advances.first().copied().unwrap_or(pitch)
    } else {
        pitch
    };
    (tightest..=pitch)
        .rev()
        .find_map(|step| try_paint(im, samples, target, change, step))
}

fn try_paint(
    im: &mut RgbImage,
    samples: &[Sample],
    target: &Sample,
    change: &Replacement,
    pitch: i32,
) -> Option<BoxPx> {
    let start = target.glyphs[0].x;
    let color = target.glyphs[0].dots[0].2;
    let mut stamp = vec![];
    let new = &change.new;
    let count = new.chars().count();
    // Replacing a space by punctuation should not move either word.
    let mut glyphs = target.glyphs.iter();
    let slots = change
        .old
        .chars()
        .map(|c| {
            if c.is_whitespace() {
                None
            } else {
                glyphs.next().map(|g| g.x)
            }
        })
        .collect::<Vec<_>>();
    let mut last = None;
    for (i, ch) in new.chars().enumerate() {
        if ch == ' ' {
            continue;
        }
        let x = if count == slots.len() {
            match slots[i] {
                Some(x) => x,
                None => {
                    let left = slots[i.checked_sub(1)?]?;
                    let right = slots.get(i + 1).copied().flatten()?;
                    (left + right) / 2
                }
            }
        } else {
            start + i as i32 * pitch
        };
        let y = target.base(x);
        let from = stamp.len();
        let donor = samples
            .iter()
            .flat_map(|s| {
                s.glyphs
                    .iter()
                    .filter(move |g| g.ch == ch)
                    .map(move |g| (s, g))
            })
            .min_by_key(|(s, g)| {
                (
                    !target.same_line(s),
                    s.baseline.abs_diff(target.baseline),
                    s.height.abs_diff(target.height),
                    g.x.abs_diff(x),
                )
            });
        if let Some((s, g)) = donor {
            stamp.extend(
                g.dots
                    .iter()
                    .map(|&(u, v, p)| (x + u - g.x, y + v - s.base(g.x), p)),
            );
        } else {
            stamp.extend(
                fitted(ch, pitch, target.height, color)?
                    .into_iter()
                    .map(|(u, v, p)| (x + u, y + v, p)),
            );
        }
        let next = &stamp[from..];
        if let Some(end) = last
            && next.iter().any(|p| p.0 <= end)
        {
            return None;
        }
        last = next.iter().map(|p| p.0).max();
    }
    let old = target
        .glyphs
        .iter()
        .flat_map(|g| &g.dots)
        .collect::<Vec<_>>();
    let left = old.iter().map(|p| p.0).min()?;
    let right = old.iter().map(|p| p.0).max()?;
    let top = old.iter().map(|p| p.1).min()?;
    let bottom = old.iter().map(|p| p.1).max()?;
    let x0 = stamp.iter().map(|p| p.0).min().unwrap_or(left).min(left);
    let x1 = stamp.iter().map(|p| p.0).max().unwrap_or(right).max(right);
    let y0 = stamp.iter().map(|p| p.1).min().unwrap_or(top).min(top);
    let y1 = stamp
        .iter()
        .map(|p| p.1)
        .max()
        .unwrap_or(bottom)
        .max(bottom);
    if x0 <= 0 || y0 <= 0 || x1 + 1 >= im.width() as i32 || y1 + 1 >= im.height() as i32 {
        return None;
    }
    // Check the entire extension, not just the new strokes. Keep a clear
    // column on either side rather than squeezing into neighbouring ink.
    for v in y0 - 1..=y1 + 1 {
        for u in x0 - 1..=x1 + 1 {
            if (!(left..=right).contains(&u) || !(top..=bottom).contains(&v))
                && ink(im[(u as u32, v as u32)])
            {
                return None;
            }
        }
    }
    // A mislabeled donor must not turn a replacement into a no-op.
    if stamp.len() == old.len() && stamp.iter().all(|&(x, y, p)| im[(x as u32, y as u32)] == p) {
        return None;
    }
    // Only change old ink pixels. Borrow paper from just above or below
    // the line so the texture between letters survives.
    for &(x, y, _) in old {
        let row = if y - top < bottom - y {
            top - 1
        } else {
            bottom + 1
        };
        im[(x as u32, y as u32)] = im[(x as u32, row as u32)];
    }
    for (x, y, p) in stamp {
        im[(x as u32, y as u32)] = p;
    }
    Some([
        x0 as u32,
        y0 as u32,
        (x1 - x0 + 1) as u32,
        (y1 - y0 + 1) as u32,
    ])
}

pub(super) fn replace(
    pdf: &mut Document,
    page: &mut Page,
    doc: &Doc,
    index: usize,
    scan: Option<Scan>,
    png: &Path,
) -> Result<()> {
    let mut resources = inherited(pdf, page.id, b"Resources")
        .and_then(|r| r.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let Ok(mut objects) = pdf.get_dict_in_dict(&resources, b"XObject").cloned() else {
        return Ok(());
    };
    let mut scan = if let Some(scan) = scan {
        scan
    } else if !png.with_file_name("original.pdf").exists() {
        Scan {
            id: objects.get(b"Scan")?.as_reference()?,
            pixels: {
                let rgba = image::open(png)?.into_rgba8();
                if rgba.pixels().any(|p| p[3] != 255) {
                    return Ok(());
                }
                image::DynamicImage::ImageRgba8(rgba).into_rgb8()
            },
            transform: Affine::IDENTITY,
        }
    } else {
        return Ok(());
    };
    let Some(name) = objects
        .iter()
        .find_map(|(k, o)| (o.as_reference().ok() == Some(scan.id)).then(|| k.clone()))
    else {
        return Ok(());
    };
    let [a, b, c, d, _, _] = scan.transform.as_coeffs();
    if a <= 0. || d <= 0. || b != 0. || c != 0. {
        return Ok(());
    }
    let mut dict = pdf.get_object(scan.id)?.as_stream()?.dict.clone();
    let binary = dict.get(b"BitsPerComponent").and_then(Object::as_i64).ok() == Some(1);
    let gray =
        binary || dict.get(b"ColorSpace").and_then(Object::as_name).ok() == Some(b"DeviceGray");
    if binary
        && !scan
            .pixels
            .pixels()
            .all(|p| p.0 == [0; 3] || p.0 == [255; 3])
    {
        return Ok(());
    }
    if !binary
        && (!gray && dict.get(b"ColorSpace").and_then(Object::as_name).ok() != Some(b"DeviceRGB")
            || dict.has(b"Mask")
            || dict.has(b"SMask"))
    {
        return Ok(());
    }
    let mut samples = vec![];
    for unit in &doc.units {
        let edits = unit.edits();
        for w in unit.words.iter().filter(|w| w.page == index && w.exact) {
            // A reading fix labels the donor ink. A content change never does.
            let word = unit.reading_in(w.range.clone(), &edits);
            if let Some(source) = sample(&scan, w.rect, &word) {
                samples.push(source);
            }
        }
    }
    // Read a phrase as one strip, but only if every source glyph can
    // be separated and there is no other ink between the words.
    for change in &page.changes {
        if change.old.split_whitespace().count() > 1 {
            let letters = change.old.split_whitespace().collect::<String>();
            if let Some(source) = sample(&scan, change.rect, &letters) {
                samples.push(source);
            }
        }
    }
    // Measure skew across the line. A rounded letter can extend a pixel
    // below its neighbour even on perfectly straight type.
    for i in 0..samples.len() {
        let s = &samples[i];
        let line = samples.iter().filter(|other| s.same_line(other));
        if let (Some(l), Some(r)) = (
            line.clone().min_by_key(|v| v.center()),
            line.max_by_key(|v| v.center()),
        ) && r.center() > l.center()
        {
            samples[i].slope = (r.baseline - l.baseline) as f32 / (r.center() - l.center()) as f32;
        }
    }
    for change in &mut page.changes {
        if let Some(r) = paint(&mut scan.pixels, &samples, change) {
            change.applied = true;
            let [x, y, w, h] = r.map(f64::from);
            let area = scan
                .transform
                .transform_rect_bbox(Rect::new(x, y, x + w, y + h));
            let rect = [
                area.x0 as f32,
                area.y0 as f32,
                area.width() as f32,
                area.height() as f32,
            ];
            page.occupied.push(rect);
            if let Some((_, bounds, _)) = page
                .search
                .iter_mut()
                .find(|(old, _, _)| *old == change.rect)
            {
                *bounds = rect;
            }
        }
    }
    if !page.changes.iter().any(|c| c.applied) {
        return Ok(());
    }
    let im = scan.pixels;
    for key in [b"Filter".as_slice(), b"DecodeParms", b"Decode"] {
        dict.remove(key);
    }
    dict.set("ColorSpace", if gray { "DeviceGray" } else { "DeviceRGB" });
    dict.set("BitsPerComponent", if binary { 1 } else { 8 });
    let image = if binary {
        // Hayro has applied K, BlackIs1 and Decode. Write the resulting
        // black and white pixels in G4 with the PDF default polarity.
        let mut encoder = fax::encoder::Encoder::new(fax::VecWriter::new());
        for row in im.rows() {
            let pels = row.map(|p| {
                if ink(*p) {
                    fax::Color::Black
                } else {
                    fax::Color::White
                }
            });
            encoder.encode_line(pels, im.width())?;
        }
        dict.set("Filter", "CCITTFaxDecode");
        dict.set(
            "DecodeParms",
            dictionary! {"Columns"=>im.width(),"Rows"=>im.height(),"K"=>-1},
        );
        pdf.add_object(Stream::new(dict, encoder.finish()?.finish()))
    } else {
        let data = if gray {
            im.pixels().map(|p| p[0]).collect()
        } else {
            im.into_raw()
        };
        stream(pdf, dict, data)
    };
    objects.set(name, image);
    resources.set("XObject", objects);
    pdf.get_dictionary_mut(page.id)?.set("Resources", resources);
    Ok(())
}
