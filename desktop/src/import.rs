use crate::{
    doc::{Doc, doubts},
    engine::Engines,
    layout::{Layout, Region},
    parse,
};
use anyhow::{Result, ensure};
use image::DynamicImage;
use std::{fs, path::Path};

pub fn images(path: &Path) -> Result<Vec<DynamicImage>> {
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
            .map(|page| {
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

pub fn prepare(
    path: &Path,
    dir: &Path,
    layout: &mut Layout,
) -> Result<Vec<(Region, DynamicImage)>> {
    fs::create_dir_all(dir)?;
    let mut crops = vec![];
    for (page, im) in images(path)?.into_iter().enumerate() {
        im.save(dir.join(format!("{page}.png")))?;
        for region in layout.detect(&im, page)? {
            let crop = region.crop(&im);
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
        ..Default::default()
    };
    let mut furniture = vec![];
    for (i, (((region, image), a), b)) in crops.iter().zip(primary).zip(checks).enumerate() {
        let read = |s: &str| parse::region(s, &region.kind, region.page, region.bbox());
        let mut units = read(a);
        let other = read(b);
        doubts(
            &mut units,
            &other
                .iter()
                .map(|u| u.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        if region.figure() {
            let name = format!("figure-{i}.png");
            image.save(dir.join(&name))?;
            units[0].figure = Some(name);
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
    progress: &dyn Fn(String),
) -> Result<Doc> {
    let crops = prepare(path, dir, &mut Layout::load(&engines.layout)?)?;
    let primary = engines.read(false, &crops, progress)?;
    let checks = engines.read(true, &crops, progress)?;
    assemble(path, dir, &crops, &primary, &checks)
}
#[test]
#[ignore = "downloads models and runs both engines"]
fn benchmark() -> Result<()> {
    let root = Path::new("../.runs");
    let engines = Engines::setup(&root.join("gguf"), &|s| println!("{s}"))?;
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
        crops.extend(prepare(&path, &dir, &mut layout)?);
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
