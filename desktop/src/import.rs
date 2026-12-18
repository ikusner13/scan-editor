use crate::{
    doc::{Doc, doubts},
    engine::Engines,
    layout::{Layout, Region},
    parse,
    state::Progress,
};
use anyhow::{Result, ensure};
use image::DynamicImage;
use std::{fs, path::Path};

#[cfg(test)]
pub fn images(path: &Path) -> Result<Vec<DynamicImage>> {
    render_pages(path, &|_, _| Ok(()))
}

fn render_pages(
    path: &Path,
    notify: &dyn Fn(usize, usize) -> Result<()>,
) -> Result<Vec<DynamicImage>> {
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
    {
        let pdf = hayro::hayro_syntax::Pdf::new(fs::read(path)?)?;
        let cache = hayro::RenderCache::new();
        let settings = hayro::PixmapSettings {
            x_scale: 200. / 72.,
            y_scale: 200. / 72.,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        };
        return pdf
            .pages()
            .iter()
            .enumerate()
            .map(|(i, page)| {
                notify(i + 1, pdf.pages().len())?;
                let pixels = hayro::render(
                    page,
                    &cache,
                    &Default::default(),
                    &Default::default(),
                    &settings,
                );
                Ok(image::load_from_memory(&pixels.into_png()?)?)
            })
            .collect();
    }
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut im = DynamicImage::from_decoder(decoder)?;
    im.apply_orientation(orientation);
    Ok(vec![im])
}

pub fn reader_crop(region: &Region, im: &DynamicImage) -> DynamicImage {
    let crop = region.crop(im);
    if region.kind == "header" && crop.height() < 48 {
        return crop.resize_exact(
            crop.width() * 2,
            crop.height() * 2,
            image::imageops::FilterType::CatmullRom,
        );
    }
    crop
}
pub fn prepare(
    path: &Path,
    dir: &Path,
    layout: &mut Layout,
    progress: &dyn Fn(Progress),
    engines: &Engines,
) -> Result<Vec<(Region, DynamicImage)>> {
    fs::create_dir_all(dir)?;
    // Keep the exact PDF we read. The 200 dpi working images are only for OCR.
    let original = dir.join("original.pdf");
    let input = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        fs::copy(path, &original)?;
        &original
    } else {
        path
    };
    let mut crops = vec![];
    let pages = crate::diagnostics::timed("Import decode pages", || {
        render_pages(input, &|page, count| {
            ensure!(
                !engines.cancel.load(std::sync::atomic::Ordering::Relaxed),
                "Cancelled"
            );
            progress(Progress::new(
                "Opening your scan",
                format!("Page {page} of {count}"),
                Some((page, count)),
            ));
            Ok(())
        })
    })?;
    let count = pages.len();
    let single = count == 1;
    for (page, im) in pages.into_iter().enumerate() {
        ensure!(
            !engines.cancel.load(std::sync::atomic::Ordering::Relaxed),
            "Cancelled"
        );
        progress(Progress::new(
            "Reading your scan",
            format!(
                "Step 1 of {} · Finding the layout · page {} of {count}",
                engines.steps(),
                page + 1
            ),
            Some((page + 1, count)),
        ));
        im.save(dir.join(format!("{page}.png")))?;
        let regions = layout.detect(&im, page)?;
        if single && crate::layout::simple(&regions, im.width()) {
            let table = crate::grid::crop(&im);
            if table.is_some() || !regions.iter().any(|r| r.kind == "table") {
                crops.push((
                    Region::rectangular("page", page, [0, 0, im.width(), im.height()]),
                    im,
                ));
                if let Some((bbox, crop)) = table {
                    crops.push((Region::rectangular("table", page, bbox), crop));
                }
                continue;
            }
        }
        for region in regions {
            let crop = reader_crop(&region, &im);
            crops.push((region, crop));
        }
    }
    ensure!(!crops.is_empty(), "No pages in PDF");
    Ok(crops)
}
pub fn assemble(
    path: &Path,
    dir: &Path,
    crops: &[(Region, DynamicImage)],
    primary: &[String],
    checks: Option<&[String]>,
) -> Result<Doc> {
    let mut doc = Doc {
        name: path.file_name().unwrap().to_string_lossy().into(),
        quick_read: checks.is_none(),
        pages: crops.last().unwrap().0.page + 1,
        sources: crops
            .iter()
            .zip(primary)
            .map(|((r, im), raw)| {
                crate::training::Source::new(
                    r,
                    im,
                    raw,
                    crops[0].0.kind == "page" && r.kind == "table",
                )
            })
            .collect(),
        ..Default::default()
    };
    if crops[0].0.kind == "page" {
        let read = |raw: &[String]| {
            parse::context(
                &raw[0],
                raw.get(1).map(String::as_str),
                crops.get(1).map(|c| c.0.bbox()),
                0,
            )
        };
        doc.units = read(primary);
        for u in &mut doc.units {
            u.source = Some(usize::from(u.bbox.is_some()))
        }
        if let Some(checks) = checks {
            let other = read(checks);
            for table in [true, false] {
                let plain = other
                    .iter()
                    .filter(|u| u.bbox.is_some() == table)
                    .map(|u| u.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let ids = doc
                    .units
                    .iter()
                    .enumerate()
                    .filter_map(|(i, u)| (u.bbox.is_some() == table).then_some(i))
                    .collect::<Vec<_>>();
                let mut group = ids
                    .iter()
                    .map(|&i| std::mem::take(&mut doc.units[i]))
                    .collect::<Vec<_>>();
                doubts(&mut group, &plain);
                for (i, u) in ids.into_iter().zip(group) {
                    doc.units[i] = u;
                }
            }
        }
        crate::numbers::check(&mut doc.units, &crops[0].1);
        doc.save(dir)?;
        return Ok(doc);
    }
    let mut furniture = vec![];
    for (i, ((region, image), a)) in crops.iter().zip(primary).enumerate() {
        let read = |s: &str| {
            let mut text = s.to_owned();
            // Readers sometimes omit or shorten blank signature rules. Only
            // restore fields when there is a long run of ink under the labels.
            if region.kind == "text"
                && s.trim().trim_end_matches('_').trim_end().ends_with(':')
                && s.matches(':').count() == 2
            {
                let gray = image.to_luma8();
                if gray
                    .rows()
                    .skip(gray.height() as usize / 2)
                    .any(|row| row.filter(|p| p[0] < 180).count() > gray.width() as usize / 3)
                {
                    let blank = "__________";
                    text = if s.contains('_') {
                        s.split_whitespace()
                            .map(|word| {
                                if word.len() < blank.len() && word.trim_matches('_').is_empty() {
                                    blank
                                } else {
                                    word
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    } else {
                        s.replace(':', &format!(": {blank}"))
                    };
                }
            }
            parse::region(&text, &region.kind, region.page, region.bbox())
        };
        // A line drawing with two callouts can look like a single table row.
        // A figure caption immediately below it disambiguates the layout.
        let captioned = region.kind == "table"
            && a.matches("<nl>").count() == 1
            && primary
                .get(i + 1)
                .is_some_and(|s| s.trim_start().to_lowercase().starts_with("figure "))
            && crops.get(i + 1).is_some_and(|(r, _)| {
                r.page == region.page && r.bbox()[1] >= region.bbox()[1] + region.bbox()[3]
            });
        let decode = |raw: &str| {
            let output = read(raw);
            if !captioned {
                return output;
            }
            let labels = output
                .into_iter()
                .map(|u| u.text)
                .collect::<Vec<_>>()
                .join(" ");
            parse::region(&labels, "callouts", region.page, region.bbox())
        };
        let mut units = decode(a);
        for u in &mut units {
            u.source = Some(i)
        }
        if let Some(checks) = checks {
            let other = decode(&checks[i]);
            doubts(
                &mut units,
                &other
                    .iter()
                    .map(|u| u.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        if !region.figure() && !captioned && region.kind != "table" {
            crate::numbers::check(&mut units, image);
        }
        if region.figure() || captioned {
            let name = format!("figure-{i}.png");
            image.save(dir.join(&name))?;
            let picture = crate::doc::Unit {
                page: region.page,
                kind: if captioned {
                    "image".into()
                } else {
                    region.kind.clone()
                },
                bbox: Some(region.bbox()),
                figure: Some(name),
                ..Default::default()
            };
            if !picture.furniture() {
                units[0].kind = "callouts".into();
            }
            units.insert(0, picture);
        }
        if units[0].furniture() {
            furniture.extend(units)
        } else {
            crate::join::append(&mut doc.units, units)
        }
    }
    doc.units.extend(furniture);
    doc.save(dir)?;
    Ok(doc)
}
pub fn import(
    path: &Path,
    dir: &Path,
    engines: &Engines,
    read: &crate::telemetry::Read,
    progress: &dyn Fn(Progress),
) -> Result<Doc> {
    let crops = read.step("Import layout", || {
        prepare(
            path,
            dir,
            &mut Layout::load(&engines.layout)?,
            progress,
            engines,
        )
    })?;
    read.layout(crops.last().unwrap().0.page + 1, crops.len());
    let primary = read.step("Import primary", || {
        engines.read(false, Some(read), &crops, progress)
    })?;
    let checks = (!engines.quick_read)
        .then(|| {
            read.step("Import checker", || {
                engines.read(true, Some(read), &crops, progress)
            })
        })
        .transpose()?;
    read.step("Import assembly", || {
        assemble(path, dir, &crops, &primary, checks.as_deref())
    })
}
#[test]
#[ignore = "downloads models and runs local OCR"]
fn benchmark() -> Result<()> {
    let root = Path::new("../.runs");
    let mut engines = Engines::setup(&root.join("gguf"), &|s| println!("{}", s.file))?;
    engines.quick_read = std::env::var("SCAN_EDITOR_QUICK_READ").as_deref() != Ok("0");
    let mut layout = Layout::load(&engines.layout)?;
    let picked = std::env::var("SCAN_EDITOR_SAMPLES")
        .unwrap_or_else(|_| "invoice_awful,form_awful,letter_awful,invoice_rough,invoice".into());
    let mut jobs = vec![];
    let mut crops = vec![];
    for file in picked.split(',') {
        let file = if file.contains('.') {
            file.into()
        } else {
            format!("{file}.png")
        };
        let stem = file.rsplit_once('.').unwrap().0;
        let dir = root.join("desktop").join(stem);
        let path = Path::new("../samples").join(&file);
        let start = crops.len();
        crops.extend(prepare(&path, &dir, &mut layout, &|_| {}, &engines)?);
        println!("{stem}: {start}..{}", crops.len());
        jobs.push((path, dir, start..crops.len()));
    }
    let run = |checker: bool| -> Result<Vec<String>> {
        let readings = engines.read(checker, None, &crops, &|s| println!("{s}"))?;
        for (_, dir, range) in &jobs {
            let raw = range
                .clone()
                .map(|i| (&crops[i].0, &readings[i]))
                .collect::<Vec<_>>();
            fs::write(
                dir.join(if checker { "glm.json" } else { "paddle.json" }),
                serde_json::to_vec_pretty(&raw)?,
            )?;
        }
        Ok(readings)
    };
    let primary = run(false)?;
    let checker = (!engines.quick_read).then(|| run(true)).transpose()?;
    for (path, dir, r) in jobs {
        let checks = checker.as_ref().map(|c| &c[r.clone()]);
        if let Some(raw) = checks {
            let check_dir = dir.join("checker");
            fs::create_dir_all(&check_dir)?;
            let check = assemble(&path, &check_dir, &crops[r.clone()], raw, Some(raw))?;
            fs::write(
                dir.join("checker.txt"),
                check
                    .units
                    .iter()
                    .map(|u| u.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            )?;
        }
        assemble(&path, &dir, &crops[r.clone()], &primary[r], checks)?;
    }
    Ok(())
}

#[test]
fn quick_read_keeps_whole_pages_and_regions_without_flags() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for kind in ["page", "text"] {
        let crop = (
            Region::rectangular(kind, 0, [0, 0, 1, 1]),
            DynamicImage::new_rgb8(1, 1),
        );
        let raw = ["Fixture schedule".into()];
        assemble(Path::new("scan.png"), dir.path(), &[crop], &raw, None)?;
        let doc = Doc::load(dir.path())?;
        assert!(doc.quick_read);
        assert_eq!(doc.units[0].text, raw[0]);
        assert!(doc.units[0].flags.is_empty());
        assert_eq!(doc.units[0].source, Some(0));
    }
    Ok(())
}

#[test]
fn short_signature_blanks_need_ink() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let raw = "Signed: ___ Date: ___";
    let read = |color| {
        let image = image::GrayImage::from_pixel(1, 1, image::Luma([color]));
        let crop = (Region::rectangular("text", 0, [0, 0, 1, 1]), image.into());
        assemble(
            Path::new("form.png"),
            dir.path(),
            &[crop],
            &[raw.into()],
            None,
        )
    };
    assert_eq!(read(u8::MAX)?.units[0].text, raw);
    assert_eq!(
        read(0)?.units[0].text,
        "Signed: __________ Date: __________"
    );
    Ok(())
}
