use crate::{
    doc::{Doc, doubts},
    engine::Engines,
    grid, parse,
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

pub fn import(
    path: &Path,
    dir: &Path,
    engines: &Engines,
    progress: &dyn Fn(String),
) -> Result<Doc> {
    fs::create_dir_all(dir)?;
    let mut doc = Doc {
        name: path.file_name().unwrap().to_string_lossy().into(),
        ..Default::default()
    };
    let mut pages = vec![];
    let mut boxes = vec![];
    for (i, im) in images(path)?.into_iter().enumerate() {
        im.save(dir.join(format!("{i}.png")))?;
        let region = grid::crop(&im);
        boxes.push(region.as_ref().map(|r| r.0));
        pages.push((im, region.map(|r| r.1)));
    }
    doc.pages = pages.len();
    ensure!(doc.pages > 0, "No pages in PDF");
    let primary = engines.read(false, &pages, progress)?;
    let checks = engines.read(true, &pages, progress)?;
    for (i, ((page, crop), (check, other))) in primary.iter().zip(checks.iter()).enumerate() {
        let mut units = parse::parse(page, crop.as_deref(), boxes[i], i);
        let checker = parse::parse(check, other.as_deref(), boxes[i], i);
        let plain = checker
            .iter()
            .map(|u| u.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        doubts(&mut units, &plain);
        doc.units.extend(units);
        #[cfg(test)]
        fs::write(
            dir.join(format!("raw-{i}.json")),
            serde_json::to_vec_pretty(&(page, crop, check, other, plain))?,
        )?;
    }
    doc.save(dir)?;
    Ok(doc)
}

#[test]
#[ignore = "requires the local GGUFs and llama-server"]
fn benchmark() {
    let root = Path::new("../.runs");
    let engines = Engines::setup(&root.join("gguf"), &|s| println!("{s}")).unwrap();
    // SCAN_EDITOR_SAMPLES=columns,multipage.pdf picks other files from ../samples (".png" if no extension).
    let picked = std::env::var("SCAN_EDITOR_SAMPLES").unwrap_or_else(|_| {
        "invoice_awful,form_awful,letter_awful,invoice_rough,invoice".into()
    });
    for file in picked.split(',') {
        let file = if file.contains('.') { file.to_string() } else { format!("{file}.png") };
        let stem = file.rsplit_once('.').unwrap().0;
        let dir = root.join("desktop").join(stem);
        let doc = import(
            &Path::new("../samples").join(&file),
            &dir,
            &engines,
            &|s| println!("{stem} {s}"),
        )
        .unwrap();
        println!("{} units", doc.units.len());
    }
}
