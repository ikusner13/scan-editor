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
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<(Region, DynamicImage)>> {
    fs::create_dir_all(dir)?;
    let mut crops = vec![];
    let pages = crate::diagnostics::timed("Import decode pages", || {
        render_pages(path, &|page, count| {
            ensure!(
                !cancel.load(std::sync::atomic::Ordering::Relaxed),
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
            !cancel.load(std::sync::atomic::Ordering::Relaxed),
            "Cancelled"
        );
        progress(Progress::new(
            "Reading your scan",
            format!(
                "Step 1 of 3 · Finding the layout · page {} of {count}",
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
    checks: &[String],
) -> Result<Doc> {
    let mut doc = Doc {
        name: path.file_name().unwrap().to_string_lossy().into(),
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
        doc.save(dir)?;
        return Ok(doc);
    }
    let mut furniture = vec![];
    for (i, (((region, image), a), b)) in crops.iter().zip(primary).zip(checks).enumerate() {
        let read = |s: &str| {
            let mut text = s.to_owned();
            // Readers sometimes omit blank signature rules. Only restore fields
            // when there is a long run of ink under the labels.
            if region.kind == "text"
                && s.trim().ends_with(':')
                && s.matches(':').count() == 2
                && !s.contains('_')
            {
                let gray = image.to_luma8();
                if gray
                    .rows()
                    .skip(gray.height() as usize / 2)
                    .any(|row| row.filter(|p| p[0] < 180).count() > gray.width() as usize / 3)
                {
                    text = s.replace(':', ": __________");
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
        let other = decode(b);
        doubts(
            &mut units,
            &other
                .iter()
                .map(|u| u.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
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
    progress: &dyn Fn(Progress),
) -> Result<Doc> {
    use crate::diagnostics::timed;
    let crops = timed("Import layout", || {
        prepare(
            path,
            dir,
            &mut Layout::load(&engines.layout)?,
            progress,
            &engines.cancel,
        )
    })?;
    let primary = timed("Import primary", || engines.read(false, &crops, progress))?;
    let checks = timed("Import checker", || engines.read(true, &crops, progress))?;
    timed("Import assembly", || {
        assemble(path, dir, &crops, &primary, &checks)
    })
}
#[test]
#[ignore = "downloads models and runs both engines"]
fn benchmark() -> Result<()> {
    let root = Path::new("../.runs");
    let engines = Engines::setup(&root.join("gguf"), &|s| println!("{}", s.file))?;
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
        crops.extend(prepare(&path, &dir, &mut layout, &|_| {}, &engines.cancel)?);
        println!("{stem}: {start}..{}", crops.len());
        jobs.push((path, dir, start..crops.len()));
    }
    let run = |checker: bool| -> Result<Vec<String>> {
        let readings = engines.read(checker, &crops, &|s| println!("{s}"))?;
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
    let checker = run(true)?;
    for (path, dir, r) in jobs {
        let check_dir = dir.join("checker");
        fs::create_dir_all(&check_dir)?;
        let check = assemble(
            &path,
            &check_dir,
            &crops[r.clone()],
            &checker[r.clone()],
            &checker[r.clone()],
        )?;
        fs::write(
            dir.join("checker.txt"),
            check
                .units
                .iter()
                .map(|u| u.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        )?;
        assemble(
            &path,
            &dir,
            &crops[r.clone()],
            &primary[r.clone()],
            &checker[r],
        )?;
    }
    Ok(())
}
