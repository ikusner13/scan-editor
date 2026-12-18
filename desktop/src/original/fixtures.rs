use super::*;
use crate::{
    doc::Note,
    pdf::Copy::{Original, OriginalRed},
};
use lopdf::content::Content;

// Exercise actual PDF streams, including state crossing a stream boundary.
fn source(dir: &Path, content: &[&str]) -> Result<(Document, ObjectId)> {
    image::RgbImage::from_pixel(2800, 400, image::Rgb([255; 3])).save(dir.join("0.png"))?;
    let mut pdf = background(
        &Doc {
            pages: 1,
            ..Default::default()
        },
        dir,
    )?;
    let id = pdf.get_pages()[&1];
    let font=pdf.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    pdf.get_dictionary_mut(id)?
        .get_mut(b"Resources")?
        .as_dict_mut()?
        .set("Font", dictionary! {"F"=>font});
    for s in content {
        pdf.add_page_contents(id, format!("\n{s}\n").into_bytes())?;
    }
    Ok((pdf, id))
}

fn run(
    dir: &Path,
    mut pdf: Document,
    doc: &Doc,
    name: &str,
    kind: crate::pdf::Copy,
) -> Result<Document> {
    let src = dir.join("original.pdf");
    let out = dir.join("out.pdf");
    pdf.save(&src)?;
    crate::pdf::export(doc, dir, &out, kind)?;
    if let Some(path) = std::env::var_os("SCAN_EDITOR_PDF_FIXTURES") {
        let dest = Path::new(&path).join(name);
        std::fs::create_dir_all(&dest)?;
        std::fs::copy(src, dest.join("in.pdf"))?;
        std::fs::copy(&out, dest.join("out.pdf"))?;
    }
    Ok(Document::load(out)?)
}

#[test]
fn replace_old_ocr_only() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let (mut scan, _) = source(
        dir,
        &[r"BT /F 14 Tf 30 80 Td (maneuvering 10\260 down) Tj ET"],
    )?;
    let print = dir.join("paper.pdf");
    scan.save(&print)?;
    crate::import::images(&print)?
        .remove(0)
        .save(dir.join("0.png"))?;
    let mut doc = Doc {
        pages: 1,
        units: vec![Unit {
            original: "maneuvering 100 down".into(),
            text: "maneuvering 10° down".into(),
            fixes: vec![12..15],
            ..Default::default()
        }],
        ..Default::default()
    };
    let im = image::open(dir.join("0.png"))?.into_rgba8();
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let mut pdf = background(&doc, dir)?;
    let id = pdf.get_pages()[&1];
    pdf.get_dictionary_mut(id)?.get_mut(b"Resources")?.as_dict_mut()?.set("Font",dictionary!{"F"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"}});
    pdf.add_page_contents(id, b"\nq BT /F 14 Tf 30 80 Td 3 Tr\n".to_vec())?;
    pdf.add_page_contents(id, b"[(maneuvering ) 0 (100 down)] TJ ET Q\n".to_vec())?;
    let out = run(dir, pdf, &doc, "ocr", Original)?;
    let text = out.extract_text(&[1])?;
    assert_eq!(text.matches("maneuvering").count(), 1, "{text}");
    assert!(text.contains("10°") && !text.contains("100"), "{text}");
    Ok(())
}

#[test]
fn digital_table_repeated_value_and_blank_cells() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut s = String::new();
    let mut doc = Doc {
        pages: 1,
        ..Default::default()
    };
    for (r, key) in ["Alloy", "C10100", "C10200"].into_iter().enumerate() {
        for c in 0..28 {
            let value = match (r, c) {
                (_, 0) => key.to_owned(),
                (0, 1) => "Ag Min".into(),
                (0, 2) => "Ag Max".into(),
                (_, 1) => String::new(),
                (_, 2) => "0.0025".into(),
                _ => format!("V{c}"),
            };
            writeln!(
                s,
                "BT /F 8 Tf {} {} Td ({value}) Tj ET",
                10 + c * 35,
                110 - r * 30
            )?;
            doc.units.push(Unit {
                cell: Some((r, c)),
                bbox: Some([0, 0, 2800, 400]),
                original: value.clone(),
                text: value,
                ..Default::default()
            });
        }
    }
    let (pdf, _) = source(tmp.path(), &[&s])?;

    let path = tmp.path().join("table.pdf");
    pdf.clone().save(&path)?;
    let im = crate::import::images(&path)?.remove(0).into_rgba8();
    im.save(tmp.path().join("0.png"))?;
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let plain = run(tmp.path(), pdf.clone(), &doc, "digital", Original)?;
    let count = |doc: &Doc| {
        doc.units
            .iter()
            .flat_map(|u| &u.words)
            .filter(|w| w.exact)
            .count()
    };
    let before = count(&doc);
    crate::native_text::locate(&mut doc, tmp.path())?;
    println!(
        "28-column table: {before} exact from ink, {} from PDF glyphs",
        count(&doc)
    );
    assert_eq!(count(&doc), 84);
    doc.units[30].text = "0.0030".into();
    let out = run(tmp.path(), pdf, &doc, "table", OriginalRed)?;
    let content = out.get_page_content(out.get_pages()[&1]);
    let ops = lopdf::content::Content::decode_strict(&content)?.operations;
    assert!(
        !plain
            .get_page_content(plain.get_pages()[&1])
            .windows(4)
            .any(|v| v == b"3 Tr")
    );
    let line = ops
        .windows(2)
        .find(|ops| ops[0].operator == "m" && ops[1].operator == "l")
        .context("No strike")?;
    let x = line[0].operands[0].as_float()? * 72. / 200.;
    let y = 144. - line[0].operands[1].as_float()? * 72. / 200.;
    assert!(
        (80.0..84.0).contains(&x) && (80.0..87.0).contains(&y),
        "{x} {y}"
    );
    Ok(())
}

#[test]
fn append_to_direct_and_indirect_annotations() -> Result<()> {
    for indirect in [false, true] {
        let tmp = tempfile::tempdir()?;
        let (mut pdf, id) = source(tmp.path(), &[])?;
        let existing=pdf.add_object(dictionary!{"Type"=>"Annot","Subtype"=>"Text","Rect"=>vec![5.into(),5.into(),20.into(),20.into()],"Contents"=>text_string("Keep me")});
        let array = Object::Array(vec![existing.into()]);
        let array_id = indirect.then(|| pdf.add_object(array.clone()));
        pdf.get_dictionary_mut(id)?
            .set("Annots", array_id.map_or(array, Object::from));
        let mut doc = super::tests::fixture();
        doc.units[0].notes.push(Note {
            range: 5..7,
            quote: "65".into(),
            body: "Added".into(),
        });
        let out = run(
            tmp.path(),
            pdf,
            &doc,
            if indirect { "indirect" } else { "direct" },
            Original,
        )?;
        let (ref_id, obj) = out.dereference(out.get_dictionary(id)?.get(b"Annots")?)?;
        let a = obj.as_array()?;
        assert_eq!(a.len(), 3);
        assert_eq!(a[0].as_reference()?, existing);
        assert_eq!(ref_id, array_id);
    }
    Ok(())
}

#[test]
fn scanned_table_does_not_shift_a_value_across_a_blank_cell() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut doc = Doc {
        pages: 1,
        ..Default::default()
    };
    let mut s = String::new();
    for (r, row) in [
        ["Alloy", "Min", "Max"],
        ["C10100", "", "0.0025"],
        ["C10200", "0.001", "0.005"],
    ]
    .iter()
    .enumerate()
    {
        for (c, value) in row.iter().enumerate() {
            writeln!(
                s,
                "BT /F 12 Tf {} {} Td ({value}) Tj ET",
                30 + c * 100,
                110 - r * 30
            )?;
            doc.units.push(Unit {
                cell: Some((r, c)),
                bbox: Some([50, 30, 770, 300]),
                original: value.to_string(),
                text: value.to_string(),
                ..Default::default()
            });
        }
    }
    let path = tmp.path().join("print.pdf");
    source(tmp.path(), &[&s])?.0.save(&path)?;
    let im = crate::import::images(&path)?.remove(0).into_rgba8();
    im.save(tmp.path().join("0.png"))?;
    let scan = background(&doc, tmp.path())?;
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let word = &doc.units[5].words[0];
    assert!(word.exact && word.rect[0] > 600, "{word:?}");
    doc.units[5].text = "0.0030".into();
    run(tmp.path(), scan.clone(), &doc, "scanned-cell", OriginalRed)?;
    doc.units[4].original = "999".into();
    doc.units[4].text = "999".into();
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let out = run(tmp.path(), scan, &doc, "margin", OriginalRed)?;
    let id = out.get_pages()[&1];
    let notes = out.get_page_annotations(id)?;
    assert_eq!(notes.len(), 1);
    let label = lopdf::decode_text_string(notes[0].get(b"Contents")?)?;
    assert!(
        label.contains("C10100 · Max") && label.contains("0.0030"),
        "{label}"
    );
    let content = Content::decode_strict(&out.get_page_content(id))?;
    assert!(
        !content
            .operations
            .iter()
            .any(|op| matches!(op.operator.as_str(), "re" | "S"))
    );
    Ok(())
}

#[test]
fn hidden_and_visible_uses_of_a_shared_form() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let (mut pdf, id) = source(
        tmp.path(),
        &["q 3 Tr /Label Do Q q 1 0 0 1 0 40 cm /Label Do Q"],
    )?;
    let mut resources = pdf
        .get_dict_in_dict(pdf.get_dictionary(id)?, b"Resources")?
        .clone();
    let form = stream(
        &mut pdf,
        dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>vec![0.into(),0.into(),300.into(),100.into()],"Resources"=>resources.clone()},
        b"BT /F 12 Tf 30 40 Td (Visible) Tj ET".to_vec(),
    );
    resources
        .get_mut(b"XObject")?
        .as_dict_mut()?
        .set("Label", form);
    pdf.get_dictionary_mut(id)?.set("Resources", resources);
    let out = run(tmp.path(), pdf, &super::tests::fixture(), "form", Original)?;
    let objects = out.get_dict_in_dict(
        out.get_dict_in_dict(out.get_dictionary(id)?, b"Resources")?,
        b"XObject",
    )?;
    let data = |name: &[u8]| -> Result<String> {
        Ok(String::from_utf8(
            objects
                .get_deref(name, &out)?
                .as_stream()?
                .get_plain_content()?,
        )?)
    };
    assert!(data(b"Label")?.contains("Visible"));
    assert!(!data(b"Label_")?.contains("Visible"));
    Ok(())
}

// The synthetic PDFium sheet uses 7 pt standard Helvetica with no ToUnicode.
// Its row label spans two lines and both decimals also occur on other rows.
#[test]
fn pdfium_datasheet() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let path = dir.join("original.pdf");
    std::fs::write(&path, include_bytes!("../../tests/datasheet.pdf"))?;
    let pdf = Document::load(&path)?;
    let im = crate::import::images(&path)?.remove(0).into_rgba8();
    im.save(dir.join("0.png"))?;
    let mut doc = Doc {
        pages: 1,
        units: crate::parse::region(
            include_str!("../../tests/datasheet.otsl"),
            "table",
            0,
            [40, 740, 2100, 660],
        ),
        ..Default::default()
    };
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let stats = |doc: &Doc| {
        let words = doc
            .units
            .iter()
            .flat_map(|u| &u.words)
            .filter(|w| !w.range.is_empty())
            .collect::<Vec<_>>();
        (words.iter().filter(|w| w.exact).count(), words.len())
    };
    let ink = stats(&doc);
    crate::native_text::locate(&mut doc, dir)?;
    println!("Ink {ink:?}, PDF {:?}", stats(&doc));
    let (placed, total) = stats(&doc);
    // The vertically merged “Other” header sits on a separate baseline.
    assert!(placed >= total - 1);
    if let Some(root) = std::env::var_os("SCAN_EDITOR_PDF_FIXTURES") {
        std::fs::create_dir_all(&root)?;
        std::fs::write(
            Path::new(&root).join("datasheet.json"),
            serde_json::to_vec(&doc)?,
        )?;
    }
    let targets = [
        (14, "0.0025", "0.0030", 437.6),
        (22, "0.0004", "0.0009", 623.),
    ];
    for (col, old, new, _) in targets {
        let u = doc
            .units
            .iter_mut()
            .find(|v| v.cell == Some((2, col)))
            .unwrap();
        assert_eq!(u.original, old);
        u.text = new.to_string();
    }
    let mut shaded = pdf.clone();
    let id = shaded.get_pages()[&1];
    let shade = stream(
        &mut shaded,
        dictionary! {},
        b"q 0.85 g 430 305 170 10 re f Q\n".to_vec(),
    );
    let mut contents = vec![Object::from(shade)];
    contents.extend(shaded.get_page_contents(id).into_iter().map(Object::from));
    shaded.get_dictionary_mut(id)?.set("Contents", contents);
    let clean = run(dir, shaded, &doc, "seamless-table", Original)?;
    assert!(
        clean
            .get_page_annotations(clean.get_pages()[&1])?
            .is_empty()
    );
    let clean_text = clean.extract_text(&[1])?;
    for (_, _, new, _) in targets {
        assert!(clean_text.contains(new));
    }
    let marked = run(dir, pdf.clone(), &doc, "datasheet", OriginalRed)?;
    let id = marked.get_pages()[&1];
    let ops = Content::decode_strict(&marked.get_page_content(id))?.operations;
    let strikes = ops
        .windows(2)
        .filter(|v| v[0].operator == "m" && v[1].operator == "l")
        .collect::<Vec<_>>();
    assert_eq!(strikes.len(), 2);
    for (line, (_, _, _, left)) in strikes.iter().zip(targets) {
        let x =
            (line[0].operands[0].as_float()? + line[1].operands[0].as_float()?) / 2. * 72. / 200.;
        let y = line[0].operands[1].as_float()? * 72. / 200.;
        assert!(
            (left..left + 21.4).contains(&x) && (299.9..306.4).contains(&y),
            "{x} {y}"
        );
    }
    assert!(marked.get_page_annotations(id)?.is_empty());

    // Simulate a crop missing the printed data. The fallback must keep
    // the row identifier and both header levels, with both notes together.
    for u in &mut doc.units {
        u.bbox = Some([40, 740, 2100, 60]);
    }
    let fallback = run(dir, pdf, &doc, "datasheet-margin", OriginalRed)?;
    let notes = fallback.get_page_annotations(id)?;
    assert_eq!(notes.len(), 2);
    let mut last = None;
    for (note, heading) in notes.iter().zip(["C10100 · Ag Max%", "C10100 · Sb Max%"]) {
        let label = lopdf::decode_text_string(note.get(b"Contents")?)?;
        assert!(label.starts_with(heading), "{label}");
        let rect = note.get(b"Rect")?.as_array()?;
        if let Some(y) = last {
            assert_eq!(rect[3].as_float()?, y);
        }
        last = Some(rect[1].as_float()?);
    }
    Ok(())
}

#[test]
fn note_avoids_image_above_heading() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let (mut pdf, id) = source(
        dir,
        &[
            "q 160 0 0 20 40 86 cm /Logo Do Q",
            "BT /F 14 Tf 40 74 Td (Standard Designation) Tj ET",
        ],
    )?;
    let logo = stream(
        &mut pdf,
        dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>1,"Height"=>1,
        "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},
        vec![0, 240, 215],
    );
    pdf.get_dictionary_mut(id)?
        .get_mut(b"Resources")?
        .as_dict_mut()?
        .get_mut(b"XObject")?
        .as_dict_mut()?
        .set("Logo", logo);
    let path = dir.join("heading.pdf");
    pdf.save(&path)?;
    let im = crate::import::images(&path)?.remove(0).into_rgba8();
    im.save(dir.join("0.png"))?;
    let heading = "Standard Designation";
    let mut doc = Doc {
        pages: 1,
        units: vec![Unit {
            original: heading.into(),
            text: heading.into(),
            notes: vec![Note {
                range: 0..heading.len(),
                quote: heading.into(),
                body: "Dad note here".into(),
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let out = run(dir, pdf, &doc, "logo-note", Original)?;
    let annots = out.get_page_annotations(id)?;
    let rect = |kind: &[u8]| -> Result<Vec<f32>> {
        let a = annots
            .iter()
            .find(|a| a.get(b"Subtype").and_then(Object::as_name).ok() == Some(kind))
            .context("Missing annotation")?;
        Ok(a.get(b"Rect")?
            .as_array()?
            .iter()
            .map(Object::as_float)
            .collect::<lopdf::Result<_>>()?)
    };
    let highlight = rect(b"Highlight")?;
    let label = rect(b"FreeText")?;
    // PDF coordinates are bottom-up. The closest clear space is just below the heading.
    assert!(
        label[3] <= highlight[1] && highlight[1] - label[3] < label[3] - label[1],
        "{highlight:?} {label:?}"
    );
    assert!(label[0] >= highlight[0] && label[2] <= highlight[2]);
    Ok(())
}

#[test]
fn typewriter_edits() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let src = dir.join("original.pdf");
    std::fs::write(&src, include_bytes!("../../tests/typewriter.pdf"))?;
    let im = crate::import::images(&src)?.remove(0).into_rgba8();
    im.save(dir.join("0.png"))?;
    let lines = [
        ("160 460 800 500 650 060 950 780 300", "500", "600"),
        ("hold wall tall mill hall ball fill will", "mill", "halt"),
        ("read held test red    road tool reed line", "red", "reed"),
    ];
    let mut doc = Doc {
        pages: 1,
        ..Default::default()
    };
    for (i, (line, old, new)) in lines.into_iter().enumerate() {
        doc.units.push(Unit {
            original: line.into(),
            text: line.replace(old, new),
            bbox: Some([0, i as u32 * 90, 1200, 90]),
            ..Default::default()
        });
    }
    doc.locate(0, im.width(), im.height(), im.as_raw());

    let out = run(dir, Document::load(&src)?, &doc, "seamless-scan", Original)?;
    let id = out.get_pages()[&1];
    assert!(out.get_page_annotations(id)?.is_empty());
    let text = out.extract_text(&[1])?;
    for (_, old, new) in lines {
        assert!(
            text.contains(new) && !text.split_whitespace().any(|s| s == old),
            "{text}"
        );
    }
    let objects = out.get_dict_in_dict(
        out.get_dict_in_dict(out.get_dictionary(id)?, b"Resources")?,
        b"XObject",
    )?;
    let paper = objects.get_deref(b"Paper", &out)?.as_stream()?;
    assert_eq!(paper.dict.get(b"BitsPerComponent")?.as_i64()?, 1);
    assert_eq!(paper.dict.get(b"Width")?.as_i64()?, 2400);
    for u in &mut doc.units {
        u.text = u.original.clone();
    }
    doc.units[0].text = doc.units[0].original.replace("500", "600");
    doc.units[0].fixes.push(12..15);
    let fixed = run(dir, Document::load(&src)?, &doc, "seamless-fix", Original)?;
    assert!(fixed.extract_text(&[1])?.contains("600"));
    assert_eq!(
        crate::import::images(&dir.join("out.pdf"))?
            .remove(0)
            .into_rgba8(),
        im
    );
    doc.units[0].fixes.clear();
    doc.units[0].text = doc.units[0].original.replace("500", "600000000");
    let crowded = run(
        dir,
        Document::load(&src)?,
        &doc,
        "seamless-crowded",
        Original,
    )?;
    let notes = crowded.get_page_annotations(crowded.get_pages()[&1])?;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].get(b"Subtype")?.as_name()?, b"FreeText");
    assert!(lopdf::decode_text_string(notes[0].get(b"Contents")?)?.contains("600000000"));
    assert!(crowded.extract_text(&[1])?.contains("600000000"));
    doc.units[0].text = doc.units[0].original.replace("500", "200");
    let missing = run(
        dir,
        Document::load(&src)?,
        &doc,
        "seamless-missing",
        Original,
    )?;
    assert!(
        missing
            .get_page_annotations(missing.get_pages()[&1])?
            .is_empty()
    );
    Ok(())
}

#[test]
fn digital_word_inside_a_line_keeps_its_neighbours() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let (mut pdf, id) = source(
        dir,
        &["q 0.2 0.1 0.3 rg BT /F 14 Tf 30 80 Td [(Left 45) 0 (0      Right)] TJ ET Q"],
    )?;
    let path = dir.join("line.pdf");
    pdf.save(&path)?;
    let im = crate::import::images(&path)?.remove(0).into_rgba8();
    im.save(dir.join("0.png"))?;
    let mut doc = Doc {
        pages: 1,
        units: vec![Unit {
            original: "Left 450 Right".into(),
            text: "Left 1200 Right".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let out = run(dir, pdf.clone(), &doc, "seamless-line", Original)?;
    assert!(out.get_page_annotations(id)?.is_empty());
    let content = out.extract_text(&[1])?;
    assert!(
        content.contains("1200") && !content.contains("450"),
        "{content}"
    );
    let after = crate::import::images(&dir.join("out.pdf"))?
        .remove(0)
        .into_rgba8();
    let mut changed = false;
    for (x, y, p) in im.enumerate_pixels() {
        if *p != after[(x, y)] {
            changed = true;
            assert!((155..250).contains(&x), "{x} {y}");
        }
    }
    assert!(changed);
    doc.units[0].text = "Left 1200000000 Right".into();
    let tight = run(dir, pdf, &doc, "seamless-tight-line", Original)?;
    assert_eq!(tight.get_page_annotations(id)?.len(), 1);
    assert!(tight.extract_text(&[1])?.contains("1200000000"));
    Ok(())
}

#[test]
fn unavailable_subset_glyph_uses_a_searchable_fallback() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let (mut pdf, id) = source(dir, &[])?;
    let mut page = Page::new(&pdf, id, 2800., 400.)?;
    let mut font = Font::new(&mut pdf);
    font.text(&mut page.content, "450", [100., 120., 120., 60.], false)?;
    page.finish(&mut pdf, &font)?;
    font.embed(&mut pdf)?;
    let path = dir.join("subset.pdf");
    pdf.save(&path)?;
    let im = crate::import::images(&path)?.remove(0).into_rgba8();
    im.save(dir.join("0.png"))?;
    let mut doc = Doc {
        pages: 1,
        units: vec![Unit {
            original: "450".into(),
            text: "461".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let out = run(dir, pdf, &doc, "seamless-subset", Original)?;
    assert!(out.get_page_annotations(id)?.is_empty());
    assert!(out.extract_text(&[1])?.contains("461"));
    assert!(String::from_utf8_lossy(&out.get_page_content(id)).contains("/ScanHelvetica"));
    Ok(())
}

// Full-resolution G4 image, no Rows or BlackIs1, and PDFium-style hidden TJ runs.
#[test]
fn ccitt_report() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let src = dir.join("original.pdf");
    std::fs::write(&src, include_bytes!("../../tests/report.pdf"))?;
    let im = crate::import::images(&src)?.remove(0).into_rgba8();
    im.save(dir.join("0.png"))?;
    let original =
        "Speed 500 ft/sec at  sixty feet Height 150 nm above the base Test mock up models at 60 ft";
    let mut doc = Doc {
        pages: 1,
        units: vec![Unit {
            original: original.into(),
            text: original.into(),
            bbox: Some([120, 180, 1420, 1120]),
            ..Default::default()
        }],
        ..Default::default()
    };
    doc.locate(0, im.width(), im.height(), im.as_raw());
    for (old, new) in [("500", "600"), ("150", "160"), ("mock up", "mock-up")] {
        doc.edit(0, doc.units[0].text.replace(old, new), false);
    }
    doc.save(dir)?;
    let doc = Doc::load(dir)?;
    let out = run(dir, Document::load(&src)?, &doc, "ccitt-report", Original)?;
    let page = out.get_pages()[&1];
    let text = out.extract_text(&[1])?;
    assert!(!text.contains("500") && !text.contains("150"), "{text}");
    for word in ["600", "160", "mock-up"] {
        assert_eq!(text.matches(word).count(), 1, "{text}");
    }
    assert!(out.get_page_annotations(page)?.is_empty());
    let after = crate::import::images(&dir.join("out.pdf"))?
        .remove(0)
        .into_rgba8();
    let boxes = [
        (290..350, 208..251),
        (310..370, 1077..1121),
        (350..370, 1208..1255),
    ];
    let mut changed = [false; 3];
    for (x, y, p) in im.enumerate_pixels() {
        if *p != after[(x, y)] {
            let at = boxes
                .iter()
                .position(|(xs, ys)| xs.contains(&x) && ys.contains(&y));
            assert!(at.is_some(), "Unexpected change at {x} {y}");
            changed[at.unwrap()] = true;
        }
    }
    assert!(changed.into_iter().all(|v| v));
    assert_g4(&out)?;
    Ok(())
}

fn assert_g4(out: &Document) -> Result<()> {
    let page = out.get_dictionary(out.get_pages()[&1])?;
    let resources = out.get_dict_in_dict(page, b"Resources")?;
    let objects = out.get_dict_in_dict(resources, b"XObject")?;
    let image = &objects.get_deref(b"FXX1", out)?.as_stream()?.dict;
    assert_eq!(image.get(b"BitsPerComponent")?.as_i64()?, 1);
    assert_eq!(image.get(b"Filter")?.as_name()?, b"CCITTFaxDecode");
    assert_eq!(
        image.get(b"DecodeParms")?.as_dict()?.get(b"K")?.as_i64()?,
        -1
    );
    Ok(())
}

#[test]
fn ccitt_group_three() -> Result<()> {
    for (name, data) in [
        ("g3", include_bytes!("../../tests/g3.pdf").as_slice()),
        (
            "g3-mixed",
            include_bytes!("../../tests/g3-mixed.pdf").as_slice(),
        ),
    ] {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let src = dir.join("original.pdf");
        std::fs::write(&src, data)?;
        let im = crate::import::images(&src)?.remove(0).into_rgba8();
        im.save(dir.join("0.png"))?;
        let mut doc = Doc {
            pages: 1,
            units: vec![Unit {
                original: "Run 500 at 60".into(),
                text: "Run 600 at 60".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        doc.locate(0, im.width(), im.height(), im.as_raw());
        let out = run(dir, Document::load(&src)?, &doc, name, Original)?;
        let page = out.get_pages()[&1];
        assert_g4(&out)?;
        let after = crate::import::images(&dir.join("out.pdf"))?
            .remove(0)
            .into_rgba8();
        let mut changed = false;
        for (x, y, p) in im.enumerate_pixels() {
            if *p != after[(x, y)] {
                assert!(
                    (150..210).contains(&x) && (42..90).contains(&y),
                    "{name}: {x} {y}"
                );
                changed = true;
            }
        }
        assert!(changed, "{name}");
        assert!(out.get_page_annotations(page)?.is_empty(), "{name}");
        assert!(out.extract_text(&[1])?.contains("600"));
    }
    Ok(())
}

#[test]
fn ccitt_unavailable_bitmap_and_missing_positions_are_counted() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let src = dir.join("original.pdf");
    let mut pdf = Document::load_mem(include_bytes!("../../tests/g3.pdf"))?;
    let page = pdf.get_pages()[&1];
    // A second use of the same image makes changing the underlying bitmap unsafe.
    pdf.add_page_contents(page, b"\nq 20 0 0 5 0 0 cm /FXX1 Do Q\n".to_vec())?;
    pdf.save(&src)?;
    let im = crate::import::images(&src)?.remove(0).into_rgba8();
    im.save(dir.join("0.png"))?;
    let mut doc = Doc {
        pages: 1,
        units: vec![Unit {
            original: "Run 500 at 60".into(),
            text: "Run 600 at 60".into(),
            bbox: Some([55, 35, 290, 60]),
            ..Default::default()
        }],
        ..Default::default()
    };
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let w = doc.units[0]
        .words
        .iter()
        .find(|w| w.range == (4..7))
        .unwrap();
    assert!(w.exact);
    let [x, y, w, h] = w.rect.map(|v| v as f32 * 72. / 200.);
    let out = run(dir, pdf, &doc, "ccitt-fallback", Original)?;
    let notes = out.get_page_annotations(out.get_pages()[&1])?;
    assert_eq!(notes.len(), 1);
    assert!(lopdf::decode_text_string(notes[0].get(b"Contents")?)?.contains("600"));
    let rect = notes[0].get(b"Rect")?.as_array()?;
    let page_h = im.height() as f32 * 72. / 200.;
    assert!(rect[0].as_float()? < x + w && rect[2].as_float()? > x);
    assert!(rect[1].as_float()? <= page_h - y + h && rect[3].as_float()? >= page_h - y - h - h);
    // Leave a hole at the edit, then remove all coordinates. The old
    // exporter skipped the edit entirely when only that word was missing.
    let all = doc.units[0].words.clone();
    let mut gap = all.clone();
    gap.retain(|w| w.range != (4..7));
    for positions in [all, gap, vec![]] {
        doc.units[0].words = positions;
        let dest = dir.join("test.pdf");
        assert_eq!(
            save(&doc, dir, &dest, true)?,
            Counts {
                applied: 0,
                notes: 1
            }
        );
        let out = Document::load(dest)?;
        assert_eq!(out.get_page_annotations(out.get_pages()[&1])?.len(), 1);
        assert!(out.extract_text(&[1])?.contains("600"));
    }
    Ok(())
}
