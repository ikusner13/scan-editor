// Keep recognition provenance with the document. Materialize the exact reader
// input only for a correction, and verify the pixels before pairing it.
use crate::{
    doc::{Doc, Unit},
    layout::Region,
};
use anyhow::{Context, Result, ensure};
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};
use tempfile::NamedTempFile;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    region: Region,
    grid: bool,
    digest: String,
    prompt: String,
    raw: String,
    engine: String,
    revision: String,
}
fn digest(im: &DynamicImage) -> String {
    let mut h = Sha256::new();
    h.update(im.width().to_le_bytes());
    h.update(im.height().to_le_bytes());
    h.update(im.to_rgba8().as_raw());
    format!("{:x}", h.finalize())
}
impl Source {
    pub fn new(region: &Region, im: &DynamicImage, raw: &str, grid: bool) -> Self {
        let revision = include_str!("../models.tsv")
            .lines()
            .nth(1)
            .unwrap()
            .rsplit('/')
            .nth(1)
            .unwrap();
        let engine = include_str!("../releases.tsv")
            .lines()
            .next()
            .unwrap()
            .rsplit('/')
            .nth(1)
            .unwrap();
        Self {
            region: region.clone(),
            grid,
            digest: digest(im),
            prompt: crate::engine::instruction(&region.kind, false).into(),
            raw: raw.into(),
            engine: format!("llama.cpp {engine}"),
            revision: revision.into(),
        }
    }
    fn image(&self, dir: &Path) -> Result<DynamicImage> {
        let page = image::open(dir.join(format!("{}.png", self.region.page)))?;
        let im = if self.grid {
            crate::grid::crop(&page)
                .context("Table crop unavailable")?
                .1
        } else if self.region.kind == "page" {
            page
        } else {
            crate::import::reader_crop(&self.region, &page)
        };
        ensure!(digest(&im) == self.digest, "The source pixels changed");
        Ok(im)
    }
}

fn otsl(cells: &[&Unit], raw: &str) -> String {
    let tags = regex::Regex::new(r"<[fexul]cel>").unwrap();
    let mut original = tags.find_iter(raw);
    let mut out = String::new();
    for (i, u) in cells.iter().enumerate() {
        if i > 0 && u.cell.is_some_and(|(_, c)| c == 0) {
            out.push_str("<nl>")
        }
        let tag = original.next().map(|m| m.as_str());
        let reading = u.reading(0..u.original.len());
        if !reading.is_empty() {
            out.push_str("<fcel>");
            out.push_str(&reading)
        } else if let Some(t @ ("<lcel>" | "<ucel>" | "<xcel>")) = tag {
            out.push_str(t)
        } else {
            out.push_str("<ecel>")
        }
    }
    out.push_str("<nl>");
    out
}

fn target(doc: &Doc, source: usize, unit: usize) -> (String, bool) {
    let src = &doc.sources[source];
    let u = &doc.units[unit];
    if src.region.kind == "table" {
        let mut cells = vec![];
        // The repeated header is visible once in the editor, but appears in
        // each source image, so put it back into the continuation's target.
        if let Some(header) = doc
            .units
            .iter()
            .find(|v| v.cell == Some((0, 0)) && v.joins.iter().any(|j| j.source == Some(source)))
        {
            cells.extend(
                doc.units
                    .iter()
                    .filter(|v| v.source == header.source && v.cell.is_some_and(|(r, _)| r == 0)),
            );
        }
        cells.extend(doc.units.iter().filter(|v| v.source == Some(source)));
        return (
            otsl(&cells, &src.raw),
            cells.iter().any(|v| !v.fixes.is_empty()),
        );
    }
    if src.region.kind == "page" {
        let mut body = String::new();
        for v in &doc.units {
            if !body.is_empty() {
                body.push(if v.cell.is_some_and(|(_, c)| c > 0) {
                    ' '
                } else {
                    '\n'
                })
            }
            body.push_str(&v.reading(0..v.original.len()))
        }
        return (
            body,
            doc.units
                .iter()
                .any(|v| v.source == Some(source) && !v.fixes.is_empty()),
        );
    }
    let mut b = 0;
    for j in &u.joins {
        if j.source.is_some_and(|n| n <= source) {
            b = j.original_offset
        } else {
            break;
        }
    }
    let next = u
        .joins
        .iter()
        .find(|j| j.source.is_some_and(|n| n > source));
    let fixed = u.reading(b..next.map_or(u.original.len(), |j| j.original_offset));
    let text = fixed.trim();
    let old = u.original[b..next.map_or(u.original.len(), |j| j.original_offset)].trim();
    (text.to_owned(), text != old)
}
fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => Ok(r?),
    }
}
pub fn update(
    root: &Path,
    dir: &Path,
    doc: &Doc,
    unit: usize,
    confirmed_at: Option<usize>,
) -> Result<()> {
    if root.join("corrections-off").exists() {
        return Ok(());
    }
    let u = &doc.units[unit];
    let Some(first) = u.source else { return Ok(()) };
    let id = dir
        .file_name()
        .context("Missing document identifier")?
        .to_string_lossy();
    let training = root.join("training");
    let mut ids = vec![first];
    if u.cell.is_none() {
        ids.extend(u.joins.iter().filter_map(|j| j.source));
    } else if u.cell.is_some_and(|(r, _)| r == 0)
        && let Some(header) = doc
            .units
            .iter()
            .find(|v| v.source == Some(first) && v.cell == Some((0, 0)))
    {
        ids.extend(header.joins.iter().filter_map(|j| j.source))
    }
    if let Some(at) = confirmed_at {
        let chosen = if u.cell.is_some() {
            first
        } else {
            u.joins
                .iter()
                .rev()
                .find(|j| j.offset <= at)
                .and_then(|j| j.source)
                .unwrap_or(first)
        };
        ids.retain(|&n| n == chosen)
    }
    for source in ids {
        let src = &doc.sources[source];
        let key = format!("{id}-{source}");
        let file = training.join(format!("{key}.jsonl"));
        let image = format!("{key}.png");
        let path = training.join(&image);
        let (text, changed) = target(doc, source, unit);
        if !changed && confirmed_at.is_none() {
            remove(&file)?;
            remove(&path)?;
            continue;
        }
        fs::create_dir_all(&training)?;
        if !path.exists() {
            let im = src.image(dir)?;
            let mut png = NamedTempFile::new_in(&training)?;
            im.write_to(&mut png, image::ImageFormat::Png)?;
            png.persist(&path)?;
        }
        let record = json!({"images":[image],"messages":[{"role":"user","content":src.prompt},{"role":"assistant","content":text}],
            "region_type":src.region.kind,"prompt":src.prompt,"original":src.raw,"target":text,
            "engine":src.engine,"model":"PaddleOCR-VL-1.8","model_revision":src.revision,
            "document_id":id,"unit_id":unit,"region_id":source,"page":src.region.page,
            "time":doc.log.last().map(|e|&e.at),"confirmed":confirmed_at.is_some()});
        let mut tmp = NamedTempFile::new_in(&training)?;
        serde_json::to_writer(&mut tmp, &record)?;
        tmp.write_all(b"\n")?;
        tmp.persist(file)?;
    }
    Ok(())
}
pub fn clear(root: &Path) -> Result<()> {
    match fs::remove_dir_all(root.join("training")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => Ok(r?),
    }
}
pub fn export(root: &Path, dest: &Path) -> Result<()> {
    let dir = root.join("training");
    let mut tmp = NamedTempFile::new_in(dest.parent().context("Choose a folder")?)?;
    let mut zip = zip::ZipWriter::new(&mut tmp);
    let options = zip::write::SimpleFileOptions::default();
    let mut records = vec![];
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if !path.extension().is_some_and(|s| s == "jsonl") {
            continue;
        }
        let png = path.with_extension("png");
        zip.start_file(png.file_name().unwrap().to_string_lossy(), options)?;
        std::io::copy(&mut fs::File::open(png)?, &mut zip)?;
        records.extend(fs::read(path)?);
    }
    ensure!(!records.is_empty(), "No saved corrections");
    zip.start_file("train.jsonl", options)?;
    zip.write_all(&records)?;
    zip.finish()?;
    tmp.persist(dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::State;
    use serde_json::Value;
    use std::io::Read;
    const RAW: &str = "<fcel>Item<fcel>Price<nl><fcel>Part<fcel>63<nl>";
    fn fixture(root: &Path) -> State {
        let dir = root.join("documents/test");
        fs::create_dir_all(&dir).unwrap();
        let page = DynamicImage::ImageRgb8(image::RgbImage::from_fn(60, 40, |x, y| {
            image::Rgb([x as u8, 20, y as u8])
        }));
        page.save(dir.join("0.png")).unwrap();
        let mut r = Region::rectangular("table", 0, [2, 2, 40, 30]);
        r.quad[1][1] += 2.;
        let crop = r.crop(&page);
        crate::import::assemble(
            Path::new("test.png"),
            &dir,
            &[(r, crop)],
            &[RAW.into()],
            Some(&[RAW.replace("63", "65")]),
        )
        .unwrap();
        let mut s = State::default();
        s.root = root.into();
        s.fixture = true;
        s.open(dir);
        s
    }
    fn change(s: &mut State, text: &str) {
        s.fields[3].replace_text(text);
        s.fix(3, 0..s.doc.units[3].text.len());
        assert!(s.problem.is_none(), "{:?}", s.problem);
    }
    fn read(root: &Path) -> Value {
        serde_json::from_slice(&fs::read(root.join("training/test-0.jsonl")).unwrap()).unwrap()
    }
    #[test]
    fn edit_replaces_one_complete_table_and_undo_removes_the_pair() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut s = fixture(root);
        change(&mut s, "64");
        change(&mut s, "65");
        assert_eq!(fs::read_dir(root.join("training"))?.count(), 2);
        let j = read(root);
        assert_eq!(j["target"], RAW.replace("63", "65"));
        assert_eq!(j["original"], RAW);
        assert_eq!(j["prompt"], "Table Recognition:");
        assert_eq!(j["messages"][1]["content"], j["target"]);
        assert_eq!(j["confirmed"], false);
        assert_eq!(j["time"], s.doc.log.last().unwrap().at);
        assert_eq!(
            digest(&image::open(root.join("training/test-0.png"))?),
            s.doc.sources[0].digest
        );
        let path = root.join("copy.zip");
        export(root, &path)?;
        let mut archive = zip::ZipArchive::new(fs::File::open(path)?)?;
        assert_eq!(archive.len(), 2);
        let mut line = String::new();
        archive.by_name("train.jsonl")?.read_to_string(&mut line)?;
        assert_eq!(serde_json::from_str::<Value>(&line)?, j);
        assert!(archive.by_name("test-0.png").is_ok());
        s.undo(3);
        assert_eq!(fs::read_dir(root.join("training"))?.count(), 0);
        Ok(())
    }
    #[test]
    fn typing_a_number_fix_keeps_the_unselected_punctuation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut s = fixture(temp.path());
        let unit = &mut s.doc.units[3];
        unit.original = "63,".into();
        unit.text = unit.original.clone();
        s.fields[3].replace_text("65,");
        s.fix(3, 0..2);
        assert_eq!(s.doc.units[3].reading(0..3), "65,");
        Ok(())
    }
    #[test]
    fn content_changes_never_enter_a_table_target() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut s = fixture(root);
        s.fields[2].replace_text("New item");
        s.edit(2);
        assert!(!root.join("training").exists());
        s.fixing = Some((3, 0..2));
        for digit in ["6", "65"] {
            s.fields[3].replace_text(digit);
            s.edit(3);
        }
        assert_eq!(read(root)["target"], RAW.replace("63", "65"));
        let doc = Doc::load(&s.dir)?;
        assert_eq!(doc.units[3].fixes, [0..2]);
        s.classify(3, 0..2);
        assert!(!root.join("training/test-0.jsonl").exists());
        s.classify(3, 0..2);
        assert_eq!(read(root)["target"], RAW.replace("63", "65"));
        Ok(())
    }
    #[test]
    fn setting_off_stops_edits_and_confirmations() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut s = fixture(root);
        s.toggle_collection();
        s.check(3, 0);
        change(&mut s, "65");
        assert!(!root.join("training").exists());
        assert!(root.join("corrections-off").exists());
        assert_eq!(Doc::load(&s.dir)?.units[3].text, "65");
        Ok(())
    }
    #[test]
    fn checking_saves_and_deletion_requires_confirmation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut s = fixture(root);
        s.check(3, 0);
        let j = read(root);
        assert_eq!(j["confirmed"], true);
        assert_eq!(j["target"], RAW);
        s.delete_corrections();
        assert!(root.join("training").exists());
        s.confirm_delete = true;
        s.delete_corrections();
        assert!(!root.join("training").exists());
        assert!(s.dir.join("document.json").exists());
        Ok(())
    }
    #[test]
    fn joined_regions_keep_local_targets_and_repeated_headers() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let mut crops = vec![];
        for (kind, page) in [("table", 0), ("table", 1), ("text", 1), ("text", 2)] {
            let r = Region::rectangular(kind, page, [0, 0, 20, 20]);
            let im = DynamicImage::new_rgb8(20, 20);
            im.save(dir.join(format!("{page}.png")))?;
            crops.push((r.clone(), r.crop(&im)))
        }
        let raw = [
            RAW.into(),
            RAW.replace("Part", "More"),
            "Starts".into(),
            "here.".into(),
        ];
        let mut doc =
            crate::import::assemble(Path::new("test.pdf"), dir, &crops, &raw, Some(&raw))?;
        doc.edit(5, "77".into(), false);
        assert_eq!(target(&doc, 1, 5).0, raw[1]);
        doc.units[5].fixes.push(0..2);
        assert_eq!(target(&doc, 1, 5).0, raw[1].replace("63", "77"));
        doc.edit(6, "Débuts here.".into(), false);
        doc.units[6].fixes.push(0..6);
        assert_eq!(target(&doc, 2, 6), ("Débuts".into(), true));
        assert_eq!(target(&doc, 3, 6), ("here.".into(), false));
        Ok(())
    }
}

#[test]
#[ignore = "requires saved two-reader benchmark documents"]
fn reproduce_saved_crops() -> Result<()> {
    let mut count = 0;
    for entry in fs::read_dir("../.runs/desktop")? {
        let dir = entry?.path();
        if !dir.join("document.json").is_file() {
            continue;
        }
        let doc = Doc::load(&dir)?;
        for (i, source) in doc.sources.iter().enumerate() {
            source
                .image(&dir)
                .with_context(|| format!("{} region {i}", doc.name))?;
            count += 1;
        }
    }
    ensure!(count > 0, "No stored regions");
    println!("Verified {count} exact reader crops");
    Ok(())
}
