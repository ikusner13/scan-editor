// PDF user space is bottom-up. Keep placement in scan pixels until the last
// transform, including the crop origin and rotation of an imported PDF.
use crate::{
    doc::{Doc, Unit},
    layout::BoxPx,
    position::{Word, union},
};
use anyhow::{Context, Result, ensure};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary, text_string};
use std::{collections::BTreeMap, fmt::Write, path::Path};

struct Font {
    face: ttf_parser::Face<'static>,
    chars: BTreeMap<char, u16>,
    id: ObjectId,
}
impl Font {
    fn new(pdf: &mut Document) -> Self {
        let data = rune_text_fonts::fonts::default_fonts::native_inter_bytes(0);
        Self {
            face: ttf_parser::Face::parse(data, 0).unwrap(),
            chars: BTreeMap::new(),
            id: pdf.new_object_id(),
        }
    }
    fn advance(&self, c: char) -> f32 {
        self.face
            .glyph_index(c)
            .and_then(|g| self.face.glyph_hor_advance(g))
            .unwrap_or(self.face.units_per_em()) as f32
            / self.face.units_per_em() as f32
    }
    fn width(&self, text: &str) -> f32 {
        text.chars().map(|c| self.advance(c)).sum()
    }
    fn text(
        &mut self,
        content: &mut String,
        text: &str,
        [x, y, w, h]: [f32; 4],
        hidden: bool,
    ) -> Result<()> {
        if text.is_empty() || w <= 0. || h <= 0. {
            return Ok(());
        }
        let mut codes = String::new();
        for c in text.chars() {
            let next = u16::try_from(self.chars.len() + 1)?;
            let cid = self.chars.entry(c).or_insert(next);
            write!(codes, "{cid:04X}")?;
        }
        let sx = w / self.width(text).max(0.1);
        let mode = if hidden { 3 } else { 0 };
        let base = y + h * 0.86;
        writeln!(
            content,
            "BT /ScanInter 1 Tf {mode} Tr {sx:.5} 0 0 -{h:.5} {x:.4} {base:.4} Tm <{codes}> Tj ET"
        )?;
        Ok(())
    }
    fn embed(self, pdf: &mut Document) -> Result<()> {
        let data = rune_text_fonts::fonts::default_fonts::native_inter_bytes(0);
        let file = stream(
            pdf,
            dictionary! {"Length1"=>data.len() as i64},
            data.to_vec(),
        );
        let units = |n: i16| (1000. * n as f32 / self.face.units_per_em() as f32).round() as i64;
        let b = self.face.global_bounding_box();
        let desc=pdf.add_object(dictionary!{"Type"=>"FontDescriptor","FontName"=>"Inter-Regular",
            "FontBBox"=>vec![units(b.x_min).into(),units(b.y_min).into(),units(b.x_max).into(),units(b.y_max).into()],
            "Ascent"=>units(self.face.ascender()),"Descent"=>units(self.face.descender()),
            "CapHeight"=>units(self.face.capital_height().unwrap_or(self.face.ascender())),
            "Flags"=>4,"StemV"=>80,"ItalicAngle"=>0,"FontFile2"=>file});
        let mut cmap = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /ScanUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let mut glyphs = vec![0u8; 2 * (self.chars.len() + 1)];
        let mut widths = vec![Object::Integer(0); self.chars.len()];
        let chars: Vec<_> = self.chars.iter().collect();
        for group in chars.chunks(100) {
            writeln!(cmap, "{} beginbfchar", group.len())?;
            for &(&c, &id) in group {
                let g = self.face.glyph_index(c).unwrap_or(ttf_parser::GlyphId(0));
                let i = id as usize;
                glyphs[i * 2..i * 2 + 2].copy_from_slice(&g.0.to_be_bytes());
                widths[i - 1] = ((self.advance(c) * 1000.).round() as i64).into();
                write!(cmap, "<{id:04X}> <")?;
                for n in c.encode_utf16(&mut [0; 2]) {
                    write!(cmap, "{n:04X}")?
                }
                writeln!(cmap, ">")?;
            }
            writeln!(cmap, "endbfchar")?;
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend end");
        let map = stream(pdf, dictionary! {}, cmap.into_bytes());
        let gids = stream(pdf, dictionary! {}, glyphs);
        let cid=pdf.add_object(dictionary!{"Type"=>"Font","Subtype"=>"CIDFontType2","BaseFont"=>"Inter-Regular",
            "CIDSystemInfo"=>dictionary!{"Registry"=>text_string("Adobe"),"Ordering"=>text_string("Identity"),"Supplement"=>0},
            "FontDescriptor"=>desc,"CIDToGIDMap"=>gids,"W"=>vec![1.into(),Object::Array(widths)]});
        pdf.set_object(
            self.id,
            dictionary! {"Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"Inter-Regular",
            "Encoding"=>"Identity-H","DescendantFonts"=>vec![cid.into()],"ToUnicode"=>map},
        );
        Ok(())
    }
}

fn stream(pdf: &mut Document, dict: Dictionary, data: Vec<u8>) -> ObjectId {
    let mut obj = Stream::new(dict, data);
    let _ = obj.compress();
    pdf.add_object(obj)
}

fn background(doc: &Doc, dir: &Path) -> Result<Document> {
    let original = dir.join("original.pdf");
    if original.exists() {
        let pdf = Document::load(original)?;
        ensure!(pdf.get_pages().len() == doc.pages, "Page count changed");
        return Ok(pdf);
    }
    let mut pdf = Document::with_version("1.7");
    let pages = pdf.new_object_id();
    let mut ids = vec![];
    for i in 0..doc.pages {
        let im = image::open(dir.join(format!("{i}.png")))?.into_rgba8();
        let (w, h) = im.dimensions();
        let mut rgb = Vec::with_capacity(im.len() / 4 * 3);
        for pixel in im.pixels() {
            let a = u16::from(pixel[3]);
            for c in &pixel.0[..3] {
                rgb.push((255 - ((255 - u16::from(*c)) * a + 127) / 255) as u8)
            }
        }
        let image = stream(
            &mut pdf,
            dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>w,"Height"=>h,
            "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},
            rgb,
        );
        let (width, height) = (w as f32 * 72. / 200., h as f32 * 72. / 200.);
        let content = stream(
            &mut pdf,
            dictionary! {},
            format!("q {width} 0 0 {height} 0 0 cm /Scan Do Q\n").into_bytes(),
        );
        ids.push(pdf.add_object(dictionary!{"Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),width.into(),height.into()],
            "Contents"=>content,"Resources"=>dictionary!{"XObject"=>dictionary!{"Scan"=>image}}}).into());
    }
    pdf.set_object(
        pages,
        dictionary! {"Type"=>"Pages","Count"=>doc.pages as i64,"Kids"=>ids},
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    pdf.trailer.set("Root", root);
    Ok(pdf)
}

fn inherited<'a>(pdf: &'a Document, mut id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut seen = std::collections::HashSet::new();
    while seen.insert(id) {
        let dict = pdf.get_dictionary(id).ok()?;
        if let Ok(v) = dict.get_deref(key, pdf) {
            return Some(v);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}
mod digital;
mod layers;
mod notes;
mod scan;

enum Mark {
    Note,
    Red,
    Replacement { index: Option<String> },
}

struct Replacement {
    rect: BoxPx,
    old: String,
    new: String,
    note: String,
    applied: bool,
}

struct Page {
    id: ObjectId,
    w: f32,
    h: f32,
    matrix: [f32; 6],
    content: String,
    annots: Vec<Object>,
    digital: bool,
    blend: bool,
    changes: Vec<Replacement>,
    fallbacks: usize,
    search: Vec<(BoxPx, [f32; 4], String)>,
    occupied: Vec<[f32; 4]>,
    labels: Vec<(BoxPx, String, Mark)>,
    margin_notes: Vec<(String, Mark)>,
}
impl Page {
    fn new(pdf: &Document, id: ObjectId, w: f32, h: f32) -> Result<Self> {
        let bounds = |key: &[u8]| -> Option<[f32; 4]> {
            inherited(pdf, id, key)?
                .as_array()
                .ok()?
                .iter()
                .map(|o| o.as_float().ok())
                .collect::<Option<Vec<_>>>()?
                .try_into()
                .ok()
        };
        let [l, b, r, t] = bounds(b"MediaBox").context("No page dimensions")?;
        let [x, y, u, v] = bounds(b"CropBox").unwrap_or([l, b, r, t]);
        let (l, b, r, t) = (l.max(x), b.max(y), r.min(u), t.min(v));
        ensure!(r > l && t > b, "Invalid page size");
        let rotation = inherited(pdf, id, b"Rotate")
            .and_then(|v| v.as_i64().ok())
            .unwrap_or(0)
            .rem_euclid(360);
        let matrix = match rotation {
            90 => [0., (t - b) / w, (r - l) / h, 0., l, b],
            180 => [-(r - l) / w, 0., 0., (t - b) / h, r, b],
            270 => [0., -(t - b) / w, -(r - l) / h, 0., r, t],
            _ => [(r - l) / w, 0., 0., -(t - b) / h, l, t],
        };
        Ok(Self {
            id,
            w,
            h,
            matrix,
            content: String::new(),
            annots: vec![],
            digital: false,
            blend: false,
            changes: vec![],
            fallbacks: 0,
            search: vec![],
            occupied: vec![],
            labels: vec![],
            margin_notes: vec![],
        })
    }
    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, e, f] = self.matrix;
        [a * x + c * y + e, b * x + d * y + f]
    }
    fn transform(&self) -> String {
        let [a, b, c, d, e, f] = self.matrix;
        format!("{a:.8} {b:.8} {c:.8} {d:.8} {e:.5} {f:.5} cm\n")
    }
    fn annotate(
        &mut self,
        pdf: &mut Document,
        font: &mut Font,
        rect: [f32; 4],
        body: &str,
        mark: Mark,
    ) -> Result<()> {
        let replacement = matches!(mark, Mark::Replacement { .. });
        let [x, y, w, h] = rect;
        let [a, b] = self.point(x, y);
        let [c, d] = self.point(x + w, y + h);
        let bbox = vec![
            a.min(c).into(),
            b.min(d).into(),
            a.max(c).into(),
            b.max(d).into(),
        ];
        let mut ap = self.transform();
        let mut obj = dictionary! {"Type"=>"Annot","Rect"=>bbox.clone(),"P"=>self.id,"F"=>4,
        "Contents"=>text_string(body),"T"=>text_string("Scan Editor")};
        let mut resources = dictionary! {"Font"=>dictionary!{"ScanInter"=>font.id}};
        if body.is_empty() {
            let pts = [
                self.point(x, y),
                self.point(x + w, y),
                self.point(x, y + h),
                self.point(x + w, y + h),
            ];
            obj.set("Subtype", "Highlight");
            obj.set(
                "QuadPoints",
                pts.into_iter()
                    .flatten()
                    .map(Object::from)
                    .collect::<Vec<_>>(),
            );
            obj.set("C", vec![1.into(), 0.87.into(), 0.2.into()]);
            resources.set(
                "ExtGState",
                dictionary! {"Marker"=>dictionary!{"BM"=>"Multiply","ca"=>0.65}},
            );
            writeln!(ap, "/Marker gs 1 0.87 0.2 rg {x} {y} {w} {h} re f")?;
        } else {
            obj.set("Subtype", "FreeText");
            if matches!(mark, Mark::Red) {
                obj.set(
                    "DA",
                    Object::string_literal("/Helv 10 Tf 0.82 0.04 0.10 rg"),
                );
                obj.set("Border", vec![0.into(), 0.into(), 0.into()]);
                writeln!(ap, "0.82 0.04 0.10 rg")?;
            } else {
                obj.set("DA", Object::string_literal("/Helv 10 Tf 0 g"));
                obj.set("C", vec![1.into(), 0.96.into(), 0.7.into()]);
                writeln!(ap, "1 0.96 0.7 rg {x} {y} {w} {h} re f 0.14 0.12 0.05 rg")?;
            }
            // PDFium does not index FreeText. Index the new wording here
            // when there is no searchable scan word to carry it.
            if let Mark::Replacement { index: Some(value) } = mark
                && !value.is_empty()
                && let Some(start) = body.rfind(&value)
            {
                let scale = (w - h * 0.4) / font.width(body);
                let left = x + h * 0.2 + font.width(&body[..start]) * scale;
                font.text(
                    &mut self.content,
                    &value,
                    [left, y + h * 0.1, font.width(&value) * scale, h * 0.8],
                    true,
                )?;
            }
            font.text(
                &mut ap,
                body,
                [x + h * 0.2, y + h * 0.1, w - h * 0.4, h * 0.8],
                false,
            )?;
        }
        let appearance = stream(
            pdf,
            dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>bbox,"Resources"=>resources},
            ap.into_bytes(),
        );
        obj.set("AP", dictionary! {"N"=>appearance});
        self.annots.push(pdf.add_object(obj).into());
        self.fallbacks += usize::from(replacement);
        Ok(())
    }
    fn finish(self, pdf: &mut Document, font: &Font) -> Result<()> {
        if self.content.is_empty() && self.annots.is_empty() {
            return Ok(());
        }
        let mut resources = inherited(pdf, self.id, b"Resources")
            .and_then(|v| v.as_dict().ok())
            .cloned()
            .unwrap_or_default();
        let mut fonts = resources
            .get_deref(b"Font", pdf)
            .and_then(Object::as_dict)
            .cloned()
            .unwrap_or_default();
        let mut name = String::from("ScanInter");
        while fonts.has(name.as_bytes()) {
            name.push('_')
        }
        fonts.set(name.as_bytes(), font.id);
        resources.set("Font", fonts);
        let mut streams = vec![stream(pdf, dictionary! {}, b"q\n".to_vec()).into()];
        streams.extend(pdf.get_page_contents(self.id).into_iter().map(Object::from));
        let commands = format!(
            "\nQ q\n{}{}\nQ\n",
            self.transform(),
            self.content.replace("/ScanInter ", &format!("/{name} "))
        );
        streams.push(stream(pdf, dictionary! {}, commands.into_bytes()).into());
        let page = pdf.get_dictionary_mut(self.id)?;
        page.set("Resources", resources);
        page.set("Contents", streams);
        if !self.annots.is_empty() {
            match page.get_mut(b"Annots") {
                Ok(Object::Reference(id)) => {
                    let id = *id;
                    pdf.get_object_mut(id)?.as_array_mut()?.extend(self.annots);
                }
                Ok(Object::Array(a)) => a.extend(self.annots),
                Err(_) | Ok(Object::Null) => page.set("Annots", self.annots),
                _ => anyhow::bail!("Invalid PDF annotation array"),
            }
        }
        Ok(())
    }
}

fn touches(a: &std::ops::Range<usize>, b: &std::ops::Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

fn cell_name(doc: &Doc, u: &Unit, row: usize, col: usize) -> String {
    let cell = |r, c| {
        doc.units
            .iter()
            .find(|v| v.page == u.page && v.bbox == u.bbox && v.cell == Some((r, c)))
            .map(|v| v.original.trim())
            .unwrap_or_default()
    };
    let id = cell(row, 0).split('*').next().unwrap_or_default().trim();
    let name = if id.is_empty() {
        format!("Row {}", row + 1)
    } else {
        id.to_owned()
    };
    // Merged group headings occupy the first column of their span. The
    // following header row supplies the individual column names.
    let mut titles = vec![];
    let mut first_data = 1;
    while first_data < row
        && (cell(first_data, 0).is_empty() || cell(first_data - 1, col).is_empty())
        && !cell(first_data, col).is_empty()
        && cell(first_data, col).parse::<f64>().is_err()
    {
        first_data += 1;
    }
    for r in 0..first_data {
        let mut title = cell(r, col);
        if title.is_empty() && r + 1 < first_data {
            title = (1..col)
                .rev()
                .map(|c| cell(r, c))
                .find(|s| !s.is_empty())
                .unwrap_or_default();
        }
        if !title.is_empty() && !titles.contains(&title) {
            titles.push(title);
        }
    }
    let header = if titles.is_empty() {
        format!("column {}", col + 1)
    } else {
        titles.join(" ")
    };
    format!("{name} · {header}")
}

impl Page {
    fn write_margin_notes(&mut self, pdf: &mut Document, font: &mut Font) -> Result<()> {
        // Reserve space for the whole group before placing individual notes.
        let mut notes = std::mem::take(&mut self.margin_notes).into_iter();
        let height = (10.0f32 * 200. / 72.).min(self.h);
        while !notes.as_slice().is_empty() {
            let width = notes
                .as_slice()
                .iter()
                .map(|(text, _)| ((font.width(text) + 0.5) * height).min(self.w))
                .fold(0., f32::max);
            let mut best = (0., 0);
            for i in 0..(self.h / height).floor() as usize {
                let top = i as f32 * height;
                let bottom = self
                    .occupied
                    .iter()
                    .filter(|[x, y, _, h]| *x < width && y + h > top)
                    .map(|r| r[1])
                    .fold(self.h, f32::min);
                let count = ((bottom - top) / height).floor() as usize;
                if count > best.1 {
                    best = (top, count);
                }
                if count >= notes.len() {
                    break;
                }
            }
            let (mut y, count) = best;
            for (text, change) in notes.by_ref().take(count.max(1)) {
                let w = ((font.width(&text) + 0.5) * height).min(self.w);
                let rect = [0., y, w, height];
                self.annotate(pdf, font, rect, &text, change)?;
                self.occupied.push(rect);
                y += height;
            }
        }
        Ok(())
    }

    fn cell_label(&mut self, at: BoxPx) -> Option<[f32; 4]> {
        let [x, y, w, h] = at.map(|v| v as f32);
        let mut above = y.min(h);
        let mut below = (self.h - y - h).min(h);
        for &[a, b, width, height] in &self.occupied {
            if a >= x + w || a + width <= x {
                continue;
            }
            if b + height <= y {
                above = above.min(y - b - height);
            }
            if b >= y + h {
                below = below.min(b - y - h);
            }
        }
        // Keep the replacement in this column and adjacent to its source.
        let size = above.max(below);
        if size < h / 2. {
            return None;
        }
        let rect = [x, if above >= below { y - size } else { y + h }, w, size];
        self.occupied.push(rect);
        Some(rect)
    }

    fn label_size(&self, font: &Font, h: f32, text: &str) -> (f32, f32) {
        let size = if self.digital {
            h
        } else {
            h.clamp(self.w / 100., self.w / 50.)
        };
        let width = ((font.width(text) + 0.5) * size).min(self.w);
        (width, size)
    }

    fn label(&mut self, font: &Font, at: BoxPx, text: &str) -> [f32; 4] {
        let [x, y, w, h] = at.map(|n| n as f32);
        let (width, size) = self.label_size(font, h, text);
        let left = x.min(self.w - width);
        let mut candidates = vec![(left, y - size), (x + w, y), (left, y + h), (x - width, y)];
        for i in 2..=(self.h / size).ceil() as i32 {
            candidates.push((left, y - size * i as f32));
            candidates.push((left, y + h + size * (i - 1) as f32));
        }
        let (a, b) = candidates
            .into_iter()
            .find(|&(a, b)| {
                a >= 0.
                    && b >= 0.
                    && a + width <= self.w
                    && b + size <= self.h
                    && !self.occupied.iter().any(|&[xx, yy, ww, hh]| {
                        a < xx + ww && xx < a + width && b < yy + hh && yy < b + size
                    })
            })
            .unwrap_or((left, (y - size).max(0.)));
        let rect = [a, b, width, size];
        self.occupied.push(rect);
        rect
    }
    // Assign each change to one page, even when the locator returned
    // no words or a joined paragraph continues on the following page.
    fn plan_changes(&mut self, doc: &Doc, u: &Unit, page: usize, edits: &[crate::doc::Edit]) {
        for e in edits.iter().filter(|e| !e.fix) {
            let marked = u
                .words
                .iter()
                .filter(|w| touches(&w.range, &e.old))
                .collect::<Vec<_>>();
            let nearest = marked.first().copied().or_else(|| {
                u.words.iter().min_by_key(|w| {
                    e.old
                        .start
                        .abs_diff(w.range.start)
                        .min(e.old.start.abs_diff(w.range.end))
                })
            });
            if nearest.map_or(u.page, |w| w.page) != page {
                continue;
            }
            let value = u.text[e.new.clone()].trim();
            let old = u.original[e.old.clone()].trim();
            let description = if old.is_empty() {
                format!("Insert “{value}”")
            } else if value.is_empty() {
                format!("Delete “{old}”")
            } else {
                format!("“{old}” → “{value}”")
            };
            let note = match u.cell {
                Some((row, col)) => format!("{} — {description}", cell_name(doc, u, row, col)),
                None => description,
            };
            let anchor = nearest.map(|w| w.rect).or(u.bbox);
            if let (Some(first), Some(last)) = (marked.first(), marked.last()) {
                let [_, y, _, h] = first.rect;
                let one_line = marked.iter().all(|w| {
                    w.page == page && w.exact && w.rect[1] < y + h && y < w.rect[1] + w.rect[3]
                }) && marked
                    .windows(2)
                    .all(|pair| pair[0].rect[0] < pair[1].rect[0]);
                let range = first.range.start..last.range.end;
                if one_line && range.start <= e.old.start && e.old.end <= range.end {
                    let rect = union(first.rect, last.rect);
                    let replacement = u.text[Unit::current_range(range.clone(), edits)].trim();
                    let original = &u.original[range];
                    if original != replacement && !self.changes.iter().any(|c| c.rect == rect) {
                        self.changes.push(Replacement {
                            rect,
                            old: original.into(),
                            new: replacement.into(),
                            note,
                            applied: false,
                        });
                        continue;
                    }
                }
            }
            let indexed = !self.digital
                && u.words
                    .iter()
                    .any(|w| w.page == page && w.range.start <= e.old.start);
            let mark = Mark::Replacement {
                index: (!indexed).then(|| value.to_owned()),
            };
            if let Some(rect) = anchor {
                self.labels.push((rect, note, mark));
            } else {
                self.margin_notes.push((note, mark));
            }
        }
    }

    fn unit(
        &mut self,
        pdf: &mut Document,
        font: &mut Font,
        doc: &Doc,
        u: &Unit,
        page: usize,
    ) -> Result<()> {
        let edits = u.edits();
        if self.blend {
            self.plan_changes(doc, u, page, &edits);
        }
        let words: Vec<_> = u.words.iter().filter(|w| w.page == page).collect();
        if words.is_empty() {
            return Ok(());
        }
        if !self.digital {
            let mut search = edits.clone();
            if self.blend {
                for e in &mut search {
                    e.fix = true;
                }
            }
            let edits = &search;
            // Include the corrected reading exactly once, even for a multiword fix.
            let mut runs: Vec<(BoxPx, String)> = vec![];
            for (i, w) in words.iter().enumerate() {
                let end = words.get(i + 1).map_or_else(
                    || {
                        u.joins
                            .iter()
                            .find(|j| u.cell.is_none() && j.original_offset > w.range.start)
                            .map_or(u.original.len(), |j| j.original_offset)
                    },
                    |next| next.range.start,
                );
                let range = w.range.start..end;
                let value = u.reading_in(range, edits).trim().to_owned();
                let mut rect = w.rect;
                if let Some(e) = edits
                    .iter()
                    .find(|e| e.fix && w.range.contains(&e.old.start) && e.old.end > end)
                {
                    for next in words
                        .iter()
                        .skip(i + 1)
                        .take_while(|n| n.range.start < e.old.end)
                    {
                        rect = union(rect, next.rect)
                    }
                }
                if value.is_empty() {
                    continue;
                }
                if let Some((_, s)) = runs.last_mut().filter(|(r, _)| *r == rect) {
                    s.push(' ');
                    s.push_str(&value);
                } else {
                    runs.push((rect, value))
                }
            }
            for (r, text) in runs {
                self.search.push((r, r.map(|n| n as f32), text));
            }
        }
        let red = !self.blend;
        for e in edits.iter().filter(|e| red && !e.fix) {
            let mut marked: Vec<_> = words
                .iter()
                .copied()
                .filter(|w| touches(&w.range, &e.old))
                .collect();
            let insertion = e.old.is_empty();
            if insertion {
                let nearest = u.words.iter().min_by_key(|w| {
                    e.old
                        .start
                        .abs_diff(w.range.start)
                        .min(e.old.start.abs_diff(w.range.end))
                });
                if let Some(w) = nearest.filter(|w| w.page == page) {
                    marked.push(w)
                }
            }
            if marked.is_empty() {
                continue;
            }
            let mut value = u.text[e.new.clone()].trim().to_owned();
            let old = u.original[e.old.clone()].trim();
            let exact = marked.iter().all(|w| w.exact);
            let anchor = marked[0].rect;
            writeln!(self.content, "0.82 0.04 0.10 RG 0.82 0.04 0.10 rg")?;
            let cell_label = if u.cell.is_some() && exact && !value.is_empty() {
                self.cell_label(anchor)
            } else {
                None
            };
            if let Some((row, col)) = u.cell
                && (!exact || (!value.is_empty() && cell_label.is_none()))
            {
                let text = format!("{} — “{old}” → “{value}”", cell_name(doc, u, row, col));
                self.margin_notes.push((text, Mark::Red));
                if !exact {
                    continue;
                }
                // A crowded row can force the replacement into the margin.
                // Keep the strike at the known position in the table.
                value.clear();
            }
            if !exact {
                value = if insertion {
                    format!("Insert nearby: {value}")
                } else if value.is_empty() {
                    format!("Delete “{old}”")
                } else {
                    format!("Replace “{old}” with “{value}”")
                };
                let [x, y, w, h] = anchor;
                writeln!(self.content, "1 w {x} {y} {w} {h} re S")?;
            } else if !insertion {
                for w in marked {
                    let [x, y, width, h] = w.rect.map(|v| v as f32);
                    let mid = y + h / 2.;
                    writeln!(
                        self.content,
                        "{} w {x} {mid} m {} {mid} l S",
                        (h / 10.).max(1.),
                        x + width
                    )?;
                }
            }
            if !value.is_empty() {
                let label = cell_label.unwrap_or_else(|| self.label(font, anchor, &value));
                font.text(&mut self.content, &value, label, false)?;
            }
        }
        for n in &u.notes {
            let selected: Vec<&Word> = words
                .iter()
                .copied()
                .filter(|w| touches(&Unit::current_range(w.range.clone(), &edits), &n.range))
                .collect();
            if selected.is_empty() {
                continue;
            }
            if let Some((row, col)) = u.cell
                && selected.iter().any(|w| !w.exact)
            {
                let text = format!("{} · {} {}", cell_name(doc, u, row, col), n.quote, n.body);
                self.margin_notes.push((text, Mark::Note));
                continue;
            }
            let mut rects: Vec<BoxPx> = vec![];
            for word in &selected {
                if let Some(r) = rects
                    .last_mut()
                    .filter(|r| r[1].abs_diff(word.rect[1]) < r[3] / 2)
                {
                    *r = union(*r, word.rect);
                } else {
                    rects.push(word.rect)
                }
            }
            if !n.body.is_empty() {
                self.labels.push((rects[0], n.body.clone(), Mark::Note));
            }
            for r in rects {
                let rect = r.map(|v| v as f32);
                self.annotate(pdf, font, rect, "", Mark::Note)?;
                self.occupied.push(rect);
            }
        }
        Ok(())
    }
}

pub fn export(doc: &Doc, dir: &Path, dest: &Path) -> Result<()> {
    save(doc, dir, dest, true).map(|_| ())
}

pub fn export_red(doc: &Doc, dir: &Path, dest: &Path) -> Result<()> {
    save(doc, dir, dest, false).map(|_| ())
}

#[derive(Debug, Default, PartialEq)]
struct Counts {
    applied: usize,
    notes: usize,
}

fn save(doc: &Doc, dir: &Path, dest: &Path, blend: bool) -> Result<Counts> {
    let mut counts = Counts::default();
    let mut expected = 0;
    let mut fixes = 0;
    if blend {
        for edit in doc.units.iter().flat_map(Unit::edits) {
            if edit.fix {
                fixes += 1;
            } else {
                expected += 1;
            }
        }
    }
    let mut pdf = background(doc, dir)?;
    let mut updated = doc.clone();
    let path = dir.join("original.pdf");
    let source = if path.exists() {
        Some(hayro::hayro_syntax::Pdf::new(std::fs::read(path)?)?)
    } else {
        None
    };
    let cache = hayro::hayro_interpret::InterpreterCache::new();
    let mut font = Font::new(&mut pdf);
    for (i, id) in pdf.get_pages().into_values().enumerate() {
        let png = dir.join(format!("{i}.png"));
        let (w, h) = image::image_dimensions(&png)?;
        let mut page = Page::new(&pdf, id, w as f32, h as f32)?;
        page.blend = blend;
        let native = source.as_ref().and_then(|p| p.pages().get(i));
        let capture = blend
            && doc
                .units
                .iter()
                .any(|u| u.words.iter().any(|w| w.page == i) && u.edits().iter().any(|e| !e.fix));
        let mut text = native
            .map(|p| crate::native_text::inspect(p, &cache, capture))
            .unwrap_or_default();
        let digital = text.locate(&mut updated, i);
        let doc = &updated;
        page.digital = layers::strip_ocr(&mut pdf, id)? || digital.is_some();
        // Estimated blank cells must not crowd a replacement off the page.
        page.occupied = digital.unwrap_or_else(|| {
            doc.units
                .iter()
                .flat_map(|u| &u.words)
                .filter(|w| w.page == i)
                .map(|w| w.rect.map(|x| x as f32))
                .collect()
        });
        let printed = page.occupied.len();
        for u in &doc.units {
            if u.figure.is_none() || blend && u.text != u.original {
                page.unit(&mut pdf, &mut font, doc, u, i)?;
            }
        }
        if !page.changes.is_empty() {
            if let Some(native) = native.filter(|_| page.digital) {
                digital::replace(&mut pdf, &mut page, native, &text, &png)?;
            } else {
                scan::replace(&mut pdf, &mut page, doc, i, text.scan.take(), &png)?;
            }
            for c in page.changes.drain(..) {
                if c.applied {
                    counts.applied += 1;
                } else {
                    page.labels.push((
                        c.rect,
                        c.note,
                        Mark::Replacement {
                            index: page.digital.then_some(c.new),
                        },
                    ));
                }
            }
        }
        for (_, [x, y, w, h], value) in page.search.drain(..) {
            font.text(
                &mut page.content,
                &value,
                [x, y, w, h.min(page.w / 24.)],
                true,
            )?;
        }
        page.write_labels(&mut pdf, &mut font, &png, printed)?;
        page.write_margin_notes(&mut pdf, &mut font)?;
        counts.notes += page.fallbacks;
        page.finish(&mut pdf, &font)?;
    }
    if blend {
        let message = format!(
            "PDF export: changes={expected}, applied={}, fallback_notes={}, reading_fixes={fixes}",
            counts.applied, counts.notes
        );
        crate::diagnostics::log(&message);
        #[cfg(test)]
        eprintln!("{message}");
        ensure!(
            counts.applied + counts.notes == expected,
            "A change could not be placed. No PDF was saved."
        );
    }
    font.embed(&mut pdf)?;
    pdf.prune_objects();
    let mut tmp = tempfile::NamedTempFile::new_in(dest.parent().context("Choose a folder")?)?;
    pdf.save_to(&mut tmp)?;
    tmp.persist(dest)?;
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Note;

    pub(super) fn fixture() -> Doc {
        let mut u = Unit {
            original: "Cost 63 today".into(),
            text: "Cost 65 today".into(),
            ..Default::default()
        };
        u.fixes.push(5..7);
        for (range, rect) in [
            (0..4, [10, 20, 40, 14]),
            (5..7, [60, 20, 20, 14]),
            (8..13, [90, 20, 50, 14]),
        ] {
            u.words.push(Word {
                range,
                rect,
                page: 0,
                exact: true,
            });
        }
        Doc {
            pages: 1,
            units: vec![u],
            ..Default::default()
        }
    }

    #[test]
    fn fixes_only_affect_search_and_annotations_have_printable_appearances() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let mut doc = fixture();
        let path = dir.join("scan.pdf");
        image::RgbImage::from_pixel(180, 80, image::Rgb([243, 242, 241]))
            .save(dir.join("0.png"))?;
        export_red(&doc, dir, &path)?;
        let pdf = Document::load(&path)?;
        let text = pdf.extract_text(&[1])?;
        assert!(text.contains("65") && !text.contains("63"), "{text}");
        let contents = String::from_utf8(pdf.get_page_content(pdf.get_pages()[&1]))?;
        assert!(contents.contains("3 Tr") && !contents.contains("0 Tr"));
        let unmarked = crate::import::images(&path)?;
        std::fs::rename(&path, dir.join("original.pdf"))?;
        doc.units[0].notes.push(Note {
            range: 5..7,
            quote: "65".into(),
            body: "Check amount".into(),
        });
        doc.edit(0, "Cost 65 tomorrow".into(), false);
        export_red(&doc, dir, &path)?;
        let marked = Document::load(&path)?;
        let page = marked.get_pages()[&1];
        let annotations = marked.get_page_annotations(page)?;
        assert_eq!(annotations.len(), 2);
        for (a, kind) in annotations.iter().zip(["Highlight", "FreeText"]) {
            assert_eq!(a.get(b"Subtype")?.as_name()?, kind.as_bytes());
            assert_eq!(a.get(b"F")?.as_i64()? & 4, 4);
            let ap = a
                .get(b"AP")?
                .as_dict()?
                .get_deref(b"N", &marked)?
                .as_stream()?;
            assert!(!ap.content.is_empty());
        }
        assert!(marked.extract_text(&[1])?.contains("tomorrow"));
        assert_ne!(unmarked, crate::import::images(&path)?);
        Ok(())
    }

    #[test]
    fn uncertain_change_outlines_the_region_instead_of_striking_a_guess() -> Result<()> {
        let mut doc = fixture();
        doc.units[0].fixes.clear();
        doc.units[0].words[1].exact = false;
        let mut pdf = Document::new();
        let id = pdf.add_object(
            dictionary! {"MediaBox"=>vec![10.into(),20.into(),90.into(),200.into()],"Rotate"=>90},
        );
        let mut page = Page::new(&pdf, id, 180., 80.)?;
        assert_eq!(page.point(0., 0.), [10., 20.]);
        assert_eq!(page.point(180., 80.), [90., 200.]);
        let mut font = Font::new(&mut pdf);
        page.unit(&mut pdf, &mut font, &doc, &doc.units[0], 0)?;
        assert!(page.content.contains("60 20 20 14 re S"));
        assert!(!page.content.contains(" l S"));
        Ok(())
    }
}

#[cfg(test)]
mod fixtures;
