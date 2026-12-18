use super::*;
use crate::doc::Note;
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

fn run(dir: &Path, mut pdf: Document, doc: &Doc, name: &str) -> Result<Document> {
    let src = dir.join("original.pdf");
    let out = dir.join("out.pdf");
    pdf.save(&src)?;
    export(doc, dir, &out)?;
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
    let out = run(dir, pdf, &doc, "ocr")?;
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
    let plain = run(tmp.path(), pdf.clone(), &doc, "digital")?;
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
    let out = run(tmp.path(), pdf, &doc, "table")?;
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
    run(tmp.path(), scan.clone(), &doc, "scanned-cell")?;
    doc.units[4].original = "999".into();
    doc.units[4].text = "999".into();
    doc.locate(0, im.width(), im.height(), im.as_raw());
    let out = run(tmp.path(), scan, &doc, "margin")?;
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
    let out = run(tmp.path(), pdf, &super::tests::fixture(), "form")?;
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
    let marked = run(dir, pdf.clone(), &doc, "datasheet")?;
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
    let fallback = run(dir, pdf, &doc, "datasheet-margin")?;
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
    let out = run(dir, pdf, &doc, "logo-note")?;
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
