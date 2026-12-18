use crate::{State, diagnostics, state::Scan};
use anyhow::{Context, Result};
use rune::{TextEdit, Tx};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub const CATEGORIES: [&str; 6] = [
    "Text is wrong",
    "Order is wrong",
    "Table or diagram problem",
    "Something confusing",
    "Crash or error",
    "Idea",
];

pub struct Form {
    pub message: TextEdit,
    pub category: usize,
    pub location: String,
    pub page: Option<usize>,
    pub scan: bool,
    pub text: bool,
    pub technical: bool,
    pub summary: String,
    pub telemetry: String,
    pub mail_notice: Option<&'static str>,
    pub details: String,
    pub reading: String,
    pub crop: Option<Scan>,
    pub saved: Option<PathBuf>,
    pub error: Option<&'static str>,
}

fn details(s: &State) -> String {
    let mut out = format!(
        "Scan Editor {}\nCommit {}\n{} {}\n",
        env!("CARGO_PKG_VERSION"),
        env!("SCAN_COMMIT"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    for line in include_str!("../layout.tsv")
        .lines()
        .chain(include_str!("../models.tsv").lines())
        .step_by(2)
    {
        let mut parts = line.rsplit('/');
        let file = parts.next().unwrap();
        let rev = parts.next().unwrap();
        let model = if line.contains("/releases/download/") {
            file
        } else {
            parts.nth(1).unwrap()
        };
        out.push_str(&format!("{model} {rev}\n"));
    }
    let engine = include_str!("../releases.tsv")
        .lines()
        .next()
        .unwrap()
        .rsplit('/')
        .nth(1)
        .unwrap();
    out.push_str(&format!("llama.cpp {engine}\n"));
    if let Some(e) = &s.problem {
        out.push_str(&format!("Error: {}\n", diagnostics::error(&s.job, e)));
    }
    out.push_str("\nRecent activity (UTC)\n");
    out.push_str(&fs::read_to_string(s.root.join("recent.log")).unwrap_or_default());
    out
}

pub fn open(s: &mut State) {
    let active = s.active.filter(|&i| i < s.doc.units.len());
    let mut page = (!s.scans.is_empty()).then_some(s.visible_page);
    let mut location = page.map_or_else(
        || "No document open".into(),
        |i| format!("Page {} · No block selected", i + 1),
    );
    let mut crop = None;
    let mut reading = String::new();
    if let Some(i) = active {
        let u = &s.doc.units[i];
        let (a, b) = s.fields[i].range();
        let join = u
            .joins
            .iter()
            .rev()
            .find(|j| j.offset <= a && u.cell.is_none());
        let index = join.map_or(u.page, |j| j.page);
        page = Some(index);
        location = format!("Page {} · Block {}", index + 1, i + 1);
        if let Some((r, c)) = u.cell {
            location.push_str(&format!(" · Row {} / Col {}", r + 1, c + 1));
        }
        if a < b {
            location.push_str(&format!(" · Selected bytes {a}..{b}"));
            reading.push_str(&format!("Selected: {}\n\n", s.fields[i].selected()));
        }
        if let Some([x, y, w, h]) = join.map(|j| j.bbox).or(u.bbox)
            && let Some(im) = s.scans.get(index)
            && w > 0
            && h > 0
            && x.saturating_add(w) <= im.w as u32
            && y.saturating_add(h) <= im.h as u32
        {
            location.push_str(&format!(" · Region {x},{y} {w}×{h}"));
            crop = im.pixels.with_rgba(|width, _, bytes| {
                let mut data = Vec::new();
                for row in y..y + h {
                    let start = (row as usize * width as usize + x as usize) * 4;
                    data.extend_from_slice(&bytes[start..start + w as usize * 4]);
                }
                Scan {
                    pixels: rune::Pixels::from_rgba(w, h, data),
                    w: w as f32,
                    h: h as f32,
                }
            });
        }
    }
    for i in s.doc.display().into_iter().flatten() {
        let u = &s.doc.units[i];
        if Some(u.page) == page || Some(i) == active {
            reading.push_str(&format!(
                "{}\nRead: {}\nNow: {}\n\n",
                if u.cell.is_some() {
                    format!("Block {} · {}", i + 1, u.label(i))
                } else {
                    u.label(i)
                },
                u.original,
                u.text
            ));
        }
    }
    let (summary, telemetry) = crate::telemetry::snapshot(&s.root);
    s.feedback = Some(Form {
        message: TextEdit::new(""),
        category: if s.problem.is_some() { 4 } else { 3 },
        location,
        page,
        scan: false,
        text: false,
        technical: true,
        summary,
        telemetry,
        mail_notice: None,
        details: details(s),
        reading,
        crop,
        saved: None,
        error: None,
    });
}

impl Form {
    fn write(&self, s: &State, dest: &Path) -> Result<PathBuf> {
        let mut tmp = tempfile::NamedTempFile::new_in(dest)?;
        let mut zip = ZipWriter::new(&mut tmp);
        let options = SimpleFileOptions::default();
        zip.start_file("summary.txt", options)?;
        zip.write_all(self.summary.as_bytes())?;
        zip.start_file("telemetry.jsonl", options)?;
        zip.write_all(self.telemetry.as_bytes())?;
        zip.start_file("feedback.json", options)?;
        serde_json::to_writer_pretty(
            &mut zip,
            &json!({
                "message":self.message.text, "category":CATEGORIES[self.category], "location":self.location
            }),
        )?;
        if self.text {
            zip.start_file("reading.txt", options)?;
            zip.write_all(self.reading.as_bytes())?;
        }
        if self.technical {
            zip.start_file("technical.txt", options)?;
            zip.write_all(self.details.as_bytes())?;
        }
        if self.scan {
            let page = s
                .scans
                .get(self.page.context("No page")?)
                .context("Missing page")?;
            for (name, im) in [("page.png", Some(page)), ("region.png", self.crop.as_ref())] {
                if let Some(im) = im {
                    zip.start_file(
                        name,
                        options.compression_method(zip::CompressionMethod::Stored),
                    )?;
                    im.pixels
                        .with_rgba(|w, h, data| {
                            use image::ImageEncoder;
                            image::codecs::png::PngEncoder::new(&mut zip).write_image(
                                data,
                                w,
                                h,
                                image::ExtendedColorType::Rgba8,
                            )
                        })
                        .context("No pixels")??;
                }
            }
        }
        zip.finish()?;
        let stamp = chrono::Local::now().format("%Y-%m-%d %H%M").to_string();
        for n in 1.. {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!(" ({n})")
            };
            let path = dest.join(format!("Scan Editor feedback {stamp}{suffix}.zip"));
            match tmp.persist_noclobber(&path) {
                Ok(_) => return Ok(path),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => tmp = e.file,
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!()
    }
}

pub fn save(s: &mut State) {
    let dest = if s.fixture {
        Some(s.root.clone())
    } else {
        dirs::desktop_dir()
    };
    let result = dest
        .context("Missing Desktop")
        .and_then(|dir| s.feedback.as_ref().unwrap().write(s, &dir));
    let form = s.feedback.as_mut().unwrap();
    match result {
        Ok(path) => {
            form.error = None;
            form.saved = Some(path)
        }
        Err(_) => {
            diagnostics::log("Could not save feedback to Desktop");
            crate::telemetry::error(&s.root, "Could not save feedback to Desktop");
            form.error = Some(
                "Couldn’t save to Desktop. Check disk space and folder permissions, then try again.",
            );
        }
    }
}

#[cfg(windows)]
fn mail_registered() -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::{
        Win32::{
            Foundation::S_FALSE,
            UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, AssocQueryStringW},
        },
        w,
    };
    let mut size = 0;
    unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_PROGID,
            w!("mailto"),
            null(),
            null_mut(),
            &mut size,
        ) == S_FALSE
            && size > 0
    }
}

pub const COPIED: &str = "No mail app opened, so the summary was copied to the clipboard.";

fn copy_summary(s: &mut State, tx: &mut Tx) {
    let Some(f) = s.feedback.as_ref() else { return };
    tx.copy_then(f.summary.clone(), |s: &mut State, result, _| {
        if let Some(f) = s.feedback.as_mut()
            && f.saved.is_some()
        {
            f.mail_notice = Some(if result.is_ok() {
                COPIED
            } else {
                "Mail and clipboard are unavailable. The summary is in the ZIP."
            });
        }
    });
}

pub fn handoff(s: &mut State, tx: &mut Tx) {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    let Some(f) = s.feedback.as_ref() else { return };
    let Some(path) = &f.saved else { return };
    let _ = tx.reveal_path(path);
    #[cfg(windows)]
    if !s.fixture && !mail_registered() {
        return copy_summary(s, tx);
    }
    let body = f.summary.replace('\n', "\r\n");
    let url = format!(
        "mailto:?subject=Scan%20Editor%20feedback&body={}",
        utf8_percent_encode(&body, NON_ALPHANUMERIC)
    );
    if tx
        .open_url_redacted_then(&url, |s: &mut State, result, tx| {
            if result.is_err() {
                copy_summary(s, tx)
            }
        })
        .is_err()
    {
        copy_summary(s, tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn telemetry_is_always_included_and_document_content_requires_consent() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut s = State::default();
        s.root = tmp.path().into();
        s.active = Some(0);
        s.problem = Some("Permission denied: SECRET-path.pdf".into());
        s.job = crate::state::Job::Save;
        s.doc.name = "SECRET-title".into();
        s.doc.units.push(crate::doc::Unit {
            original: "SECRET-reading".into(),
            text: "SECRET-edit".into(),
            bbox: Some([1, 0, 1, 1]),
            ..Default::default()
        });
        let mut field = TextEdit::new("SECRET-edit");
        field.set_selection(0, 6);
        s.fields.push(field);
        s.scans.push(Scan {
            pixels: rune::Pixels::from_rgba(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]),
            w: 2.,
            h: 1.,
        });
        fs::write(
            tmp.path().join("recent.log"),
            "Previous session did not close cleanly",
        )?;
        crate::telemetry::failure(&s.root, &s.job, s.problem.as_ref().unwrap());
        open(&mut s);
        let mut f = s.feedback.take().unwrap();
        assert!(f.telemetry.contains("Permission denied"));
        assert!(!f.scan && !f.text && f.technical);
        assert!(f.details.contains("Permission denied"));
        assert!(f.details.contains("Previous session"));
        for mask in 0..8 {
            f.scan = mask & 1 != 0;
            f.text = mask & 2 != 0;
            f.technical = mask & 4 != 0;
            let mut zip = ZipArchive::new(fs::File::open(f.write(&s, tmp.path())?)?)?;
            let mut expected = vec!["feedback.json", "summary.txt", "telemetry.jsonl"];
            if f.scan {
                expected.extend(["page.png", "region.png"]);
            }
            if f.text {
                expected.push("reading.txt");
            }
            if f.technical {
                expected.push("technical.txt");
            }
            assert_eq!(zip.len(), expected.len());
            for name in expected {
                let mut bytes = Vec::new();
                zip.by_name(name)?.read_to_end(&mut bytes)?;
                match name {
                    "page.png" => assert_eq!(
                        image::load_from_memory(&bytes)?.to_rgba8().as_raw(),
                        &[1, 2, 3, 255, 4, 5, 6, 255]
                    ),
                    "region.png" => assert_eq!(
                        image::load_from_memory(&bytes)?.to_rgba8().as_raw(),
                        &[4, 5, 6, 255]
                    ),
                    "reading.txt" => {
                        let v = String::from_utf8(bytes)?;
                        assert!(
                            v.contains("SECRET-reading")
                                && v.contains("SECRET-edit")
                                && v.contains("Selected: SECRET")
                        );
                    }
                    _ => {
                        let v = String::from_utf8(bytes)?;
                        assert!(!v.contains("SECRET"));
                        match name {
                            "feedback.json" => assert!(v.contains("Selected bytes 0..6")),
                            "summary.txt" => assert_eq!(v, f.summary),
                            "telemetry.jsonl" => assert_eq!(v, f.telemetry),
                            _ => assert_eq!(v, f.details),
                        }
                    }
                }
            }
        }
        let zips = fs::read_dir(tmp.path())?
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "zip"))
            .count();
        assert_eq!(zips, 8);
        Ok(())
    }
}

#[test]
fn report_from_error_returns_to_same_error() {
    use rune::{Env, Key, KeyEvent, Runtime};
    let tmp = tempfile::tempdir().unwrap();
    let mut state = State::default();
    state.root = tmp.path().into();
    crate::sample::error(&mut state, "Network unreachable");
    let mut rt = Runtime::new(
        state,
        crate::ui::view,
        (1024., 640.),
        Env {
            system_dark: false,
            scale: 1.,
        },
    );
    rt.frame(0.);
    let click = |rt: &mut Runtime<State>, key: &str| {
        rt.click(key);
        rt.frame(0.);
    };
    click(&mut rt, "feedback");
    assert_eq!(rt.state.feedback.as_ref().unwrap().category, 4);
    click(&mut rt, "message");
    rt.key(KeyEvent::from(Key::Text("Setup failed".into())));
    rt.frame(0.);
    click(&mut rt, "include-tech");
    click(&mut rt, "save-report");
    let form = rt.state.feedback.as_ref().unwrap();
    assert_eq!(form.message.text, "Setup failed");
    assert!(!form.technical);
    assert!(form.saved.as_ref().unwrap().exists());
    let saved = form.saved.clone().unwrap();
    let summary = form.summary.clone();
    let urls = rt.take_url_requests();
    assert_eq!(urls.len(), 1);
    assert!(urls[0].starts_with("mailto:?subject=Scan%20Editor%20feedback&body="));
    assert!(!urls[0].contains("Setup%20failed"));
    assert!(urls[0].contains("%0D%0A"));
    assert_eq!(
        rt.take_path_requests(),
        [rune::PathRequest {
            path: saved,
            action: rune::PathAction::Reveal
        }]
    );
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.update(copy_summary);
    rt.frame(0.);
    assert_eq!(clipboard.text().unwrap().to_string(), summary);
    assert_eq!(
        rt.state.feedback.as_ref().unwrap().mail_notice,
        Some(COPIED)
    );
    click(&mut rt, "done");
    assert!(rt.state.feedback.is_none());
    assert_eq!(rt.state.problem.as_deref(), Some("Network unreachable"));
}
