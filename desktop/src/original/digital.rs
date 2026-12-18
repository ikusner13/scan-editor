use super::*;
use crate::native_text::{Letter, Text};
use hayro::hayro_interpret::{
    InterpreterSettings,
    hayro_cmap::BfString,
    hayro_syntax::{object::Name, page::Page as Source},
    kurbo::{Affine, Rect, Shape},
};
use hayro_font::{
    CharCode, FallbackFontQuery, Font as Face, FontCache, FontGlyph, GlyphId, StandardFont,
    UNITS_PER_EM,
};
use lopdf::content::{Content, Operation};

#[derive(Clone, Default)]
struct State {
    font: Vec<u8>,
    size: f32,
    spacing: f32,
    space: f32,
}

struct Run<'a> {
    state: State,
    font: Face<'a>,
    substitute: StandardFont,
    codes: Vec<CharCode>,
    parts: Vec<Object>,
    offsets: Vec<usize>,
}

fn runs<'a>(
    source: &Source<'a>,
    ops: &[Operation],
    text: &Text,
) -> Option<BTreeMap<usize, Run<'a>>> {
    let settings = InterpreterSettings::default();
    let cache = FontCache::new();
    let mut state = State::default();
    let mut stack = vec![];
    let mut runs = BTreeMap::new();
    for (i, op) in ops.iter().enumerate() {
        let args = &op.operands;
        match op.operator.as_str() {
            "q" => stack.push(state.clone()),
            "Q" => state = stack.pop()?,
            "Tf" => {
                state.font = args.first()?.as_name().ok()?.to_vec();
                state.size = args.get(1)?.as_float().ok()?;
            }
            "Tc" => state.spacing = args.first()?.as_float().ok()?,
            "Tw" => state.space = args.first()?.as_float().ok()?,
            "Tj" | "TJ" => {
                let items = match args.first()? {
                    Object::Array(a) => a.as_slice(),
                    s => std::slice::from_ref(s),
                };
                if !items
                    .iter()
                    .any(|s| s.as_str().is_ok_and(|b| !b.is_empty()))
                {
                    continue;
                }
                let dict = source
                    .resources()
                    .get_font(&Name::new_unescaped(&state.font))?;
                let font = cache.font(&dict, &settings.font_resolver, &settings.cmap_resolver)?;
                let name = dict
                    .get::<Name>(b"BaseFont")
                    .map(|n| n.as_str().to_lowercase())
                    .unwrap_or_default();
                let substitute = FallbackFontQuery {
                    is_fixed_pitch: name.contains("courier") || name.contains("mono"),
                    is_serif: name.contains("times")
                        || (name.contains("serif") && !name.contains("sans")),
                    is_bold: name.contains("bold"),
                    is_italic: name.contains("italic") || name.contains("oblique"),
                    ..Default::default()
                }
                .pick_standard_font();
                let mut parts = vec![];
                let mut codes = vec![];
                let mut offsets = vec![];
                for part in items {
                    if let Ok(bytes) = part.as_str() {
                        let mut start = 0;
                        while start < bytes.len() {
                            let c = font.read_code(bytes, start);
                            if c.len == 0 {
                                return None;
                            }
                            let end = start + c.len as usize;
                            offsets.push(parts.len());
                            parts.push(Object::string_literal(bytes.get(start..end)?));
                            codes.push(c);
                            start = end;
                        }
                    } else {
                        parts.push(part.clone())
                    }
                }
                // Never edit by string occurrence alone. Hayro's positioned glyphs
                // and the source operators must agree, including repeated cells.
                let letters = text.runs.get(runs.len())?;
                if !codes
                    .iter()
                    .map(|c| c.value)
                    .eq(letters.iter().map(|l| l.code))
                {
                    return None;
                }
                runs.insert(
                    i,
                    Run {
                        font,
                        substitute,
                        state: state.clone(),
                        codes,
                        parts,
                        offsets,
                    },
                );
            }
            "'" | "\"" => return None,
            _ => {}
        }
    }
    (runs.len() == text.runs.len()).then_some(runs)
}

fn encode(face: &Face<'_>, s: &str, known: &[CharCode]) -> Option<Vec<CharCode>> {
    let simple = known.iter().all(|c| c.len == 1);
    s.chars()
        .map(|ch| {
            known
                .iter()
                .copied()
                .chain(
                    (0..=255)
                        .map(|value| CharCode { value, len: 1 })
                        .filter(|_| simple),
                )
                .find(|&c| {
                    let id = face.map_code(c);
                    if id == GlyphId::NOTDEF {
                        return false;
                    }
                    let FontGlyph::Outline(g) = face.glyph(id, c) else {
                        return false;
                    };
                    matches!(g.as_unicode(), Some(BfString::Char(v)) if v==ch)
                })
        })
        .collect()
}

fn advance(face: &Face<'_>, codes: &[CharCode], s: &State) -> f32 {
    codes
        .iter()
        .map(|&c| {
            let space = if c.len == 1 && c.value == 32 {
                s.space
            } else {
                0.
            };
            face.code_advance(c).x as f32 + (s.spacing + space) * UNITS_PER_EM / s.size
        })
        .sum()
}

fn span(letters: &[Letter], change: &Replacement) -> Option<std::ops::Range<usize>> {
    let [x, y, w, h] = change.rect;
    let inside = |l: &Letter| {
        let p = l.bounds.center();
        !l.bounds.is_zero_area()
            && (x..x + w).contains(&(p.x as u32))
            && (y..y + h).contains(&(p.y as u32))
    };
    let range = letters.iter().position(inside)?..letters.iter().rposition(inside)? + 1;
    let word = letters[range.clone()]
        .iter()
        .map(|l| l.text.as_str())
        .collect::<String>();
    (word.to_lowercase() == change.old.to_lowercase()).then_some(range)
}

// Test the new outlines in page space, including ascenders and descenders.
// The original glyphs are removed, so only extensions can hit other ink.
fn footprint(
    face: &Face<'_>,
    codes: &[CharCode],
    s: &State,
    first: &Letter,
    old: BoxPx,
    pixels: &image::RgbImage,
) -> Option<[f32; 4]> {
    let [x, y, w, h] = old.map(f64::from);
    let mut area = Rect::new(x, y, x + w, y + h);
    let mut pos = first.transform;
    for &code in codes {
        let glyph = face.map_code(code);
        let FontGlyph::Outline(g) = face.glyph(glyph, code) else {
            return None;
        };
        let transform = pos * Affine::scale_non_uniform(face.glyph_stretch(glyph, code), 1.);
        let bounds = (transform * g.outline()).bounding_box();
        if !bounds.is_zero_area() {
            area = area.union(bounds);
        }
        pos *= Affine::translate((advance(face, &[code], s) as f64, 0.));
    }
    if area.x0 < 0.
        || area.y0 < 0.
        || area.x1 > pixels.width() as f64
        || area.y1 > pixels.height() as f64
    {
        return None;
    }
    let [x, y, w, h] = old;
    for v in area.y0 as u32..area.y1.ceil() as u32 {
        for u in area.x0 as u32..area.x1.ceil() as u32 {
            if (!(x..x + w).contains(&u) || !(y..y + h).contains(&v))
                && pixels[(u, v)].0.iter().any(|&c| c < 135)
            {
                return None;
            }
        }
    }
    Some([
        area.x0 as f32,
        area.y0 as f32,
        area.width() as f32,
        area.height() as f32,
    ])
}

fn tj(parts: &[Object]) -> Operation {
    Operation::new("TJ", vec![Object::Array(parts.to_vec())])
}

pub(super) fn replace(
    pdf: &mut Document,
    page: &mut Page,
    source: &Source<'_>,
    text: &Text,
    png: &Path,
) -> Result<()> {
    let content = Content::decode_strict(&pdf.get_page_content(page.id))?;
    let Some(runs) = runs(source, &content.operations, text) else {
        return Ok(());
    };
    let pixels = image::open(png)?.into_rgb8();
    let mut resources = inherited(pdf, page.id, b"Resources")
        .and_then(|r| r.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let mut fonts = pdf.get_dict_in_dict(&resources, b"Font")?.clone();
    let settings = InterpreterSettings::default();
    let cache = FontCache::new();
    let mut ops = content.operations;
    let mut placed: Vec<[f32; 4]> = vec![];
    for ((index, run), letters) in runs.iter().zip(&text.runs).rev() {
        let s = &run.state;
        if s.size <= 0. || !run.font.is_horizontal() {
            continue;
        }
        let mut edits = page
            .changes
            .iter_mut()
            .filter_map(|c| span(letters, c).map(|r| (r, c)))
            .collect::<Vec<_>>();
        edits.sort_by_key(|(r, _)| r.start);
        let mut pos = 0;
        let mut output = vec![];
        for (range, change) in edits {
            let start = run.offsets[range.start];
            let end = run.offsets[range.end - 1] + 1;
            if start < pos {
                continue;
            }
            let original = advance(&run.font, &run.codes[range.clone()], s)
                - run.parts[start..end]
                    .iter()
                    .filter_map(|v| v.as_float().ok())
                    .sum::<f32>();
            let mut known = runs
                .values()
                .filter(|v| v.state.font == s.font)
                .flat_map(|v| v.codes.iter().copied())
                .collect::<Vec<_>>();
            known.sort_unstable_by_key(|c| (c.len, c.value));
            known.dedup();
            let input = encode(&run.font, &change.new, &known);
            let substitute_face;
            let mut fallback = format!("Scan{}", run.substitute.postscript_name());
            let substitute = input.is_none();
            let (codes, face) = if let Some(c) = input {
                (c, &run.font)
            } else {
                substitute_face = cache.standard_font(run.substitute, &settings.font_resolver);
                let Some(face) = &substitute_face else {
                    continue;
                };
                while fonts.has(fallback.as_bytes()) {
                    fallback.push('_');
                }
                let Some(c) = encode(face, &change.new, &[]) else {
                    continue;
                };
                (c, face)
            };
            let width = advance(face, &codes, s);
            if original <= 0. {
                continue;
            }
            let Some(rect) =
                footprint(face, &codes, s, &letters[range.start], change.rect, &pixels)
            else {
                continue;
            };
            let [x, y, w, h] = rect;
            if placed.iter().any(|&[left, top, width, height]| {
                x < left + width && left < x + w && y < top + height && top < y + h
            }) {
                continue;
            }
            placed.push(rect);
            if pos < start {
                output.push(tj(&run.parts[pos..start]));
            }
            let tf = |name: &[u8]| {
                Operation::new("Tf", vec![Object::Name(name.to_vec()), s.size.into()])
            };
            if substitute {
                fonts.set(fallback.as_bytes(),dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>run.substitute.postscript_name()});
                output.push(tf(fallback.as_bytes()));
            }
            let bytes = codes
                .iter()
                .flat_map(|c| c.value.to_be_bytes()[4 - c.len as usize..].to_vec())
                .collect::<Vec<_>>();
            // Restore the original advance so following text stays put.
            output.push(tj(&[
                Object::string_literal(bytes),
                (width - original).into(),
            ]));
            if substitute {
                output.push(tf(&s.font));
            }
            pos = end;
            page.occupied.push(rect);
            change.applied = true;
        }
        if pos > 0 {
            if pos < run.parts.len() {
                output.push(tj(&run.parts[pos..]));
            }
            ops.splice(*index..=*index, output);
        }
    }
    if page.changes.iter().any(|c| c.applied) {
        let data = Content { operations: ops }.encode()?;
        let id = stream(pdf, dictionary! {}, data);
        resources.set("Font", fonts);
        let dict = pdf.get_dictionary_mut(page.id)?;
        dict.set("Resources", resources);
        dict.set("Contents", id);
    }
    Ok(())
}
