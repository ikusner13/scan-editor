use crate::{
    doc::{Doc, Note},
    engine::Engines,
    import, pdf,
};
use anyhow::Result;
use rune::{Pixels, TextEdit, Tx, Waker};
use std::{fs, ops::Range, path::PathBuf, sync::mpsc};
use uuid::Uuid;

enum Update {
    Status(String),
    Ready(Engines),
    Open(PathBuf),
    Error(String),
}
pub struct Scan {
    pub pixels: Pixels,
    pub w: f32,
    pub h: f32,
}
#[derive(Default)]
pub struct State {
    pub root: PathBuf,
    pub recent: Vec<(PathBuf, String)>,
    pub doc: Doc,
    pub dir: PathBuf,
    pub fields: Vec<TextEdit>,
    pub scans: Vec<Scan>,
    pub figures: std::collections::HashMap<usize, Scan>,
    pub tab: usize,
    pub red: bool,
    pub attach: bool,
    pub hover: Option<usize>,
    pub active: Option<usize>,
    pub pending: Option<(usize, Range<usize>)>,
    pub note: TextEdit,
    pub status: String,
    pub busy: bool,
    pub fixture: bool,
    engines: Option<Engines>,
    wake: Option<Waker>,
    rx: Option<mpsc::Receiver<Update>>,
}
impl State {
    pub fn init() -> Self {
        let mut s = Self {
            root: dirs::data_local_dir()
                .expect("Local data directory")
                .join("Scan Editor"),
            ..Default::default()
        };
        s.home();
        s
    }
    pub fn setup(&mut self, wake: Waker) {
        self.wake = Some(wake);
        if !self.fixture {
            self.prepare()
        }
    }
    pub fn prepare(&mut self) {
        let root = self.root.join("engines");
        self.work(move |progress| Ok(Update::Ready(Engines::setup(&root, progress)?)));
    }
    fn work(&mut self, job: impl FnOnce(&dyn Fn(String)) -> Result<Update> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.busy = true;
        let wake = self.wake.clone().unwrap();
        std::thread::spawn(move || {
            let send = |msg| {
                let _ = tx.send(msg);
                wake();
            };
            send(
                job(&|msg| send(Update::Status(msg)))
                    .unwrap_or_else(|e| Update::Error(format!("{e:#}"))),
            );
        });
    }
    pub fn poll(&mut self, _: f64, _: &mut Tx) -> bool {
        let mut changed = false;
        while let Some(msg) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            changed = true;
            self.busy = matches!(msg, Update::Status(_));
            match msg {
                Update::Status(s) | Update::Error(s) => self.status = s,
                Update::Ready(e) => {
                    self.engines = Some(e);
                    self.status = "Ready · All processing stays on this computer".into()
                }
                Update::Open(path) => self.open(path),
            }
        }
        changed
    }
    pub fn choose(&mut self) {
        if self.busy {
            return;
        }
        let Some(engines) = self.engines.clone() else {
            self.prepare();
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Scans", &["png", "jpg", "jpeg", "pdf"])
            .pick_file()
        else {
            return;
        };
        let dir = self.root.join("documents").join(Uuid::new_v4().to_string());
        self.status = "Preparing pages…".into();
        self.work(move |progress| {
            import::import(&path, &dir, &engines, progress)?;
            Ok(Update::Open(dir))
        });
    }
    pub fn home(&mut self) {
        self.scans.clear();
        self.figures.clear();
        self.fields.clear();
        self.doc = Doc::default();
        self.pending = None;
        self.hover = None;
        self.active = None;
        let mut recent = vec![];
        if let Ok(entries) = fs::read_dir(self.root.join("documents")) {
            for e in entries.flatten() {
                let path = e.path();
                if let Ok(d) = Doc::load(&path) {
                    let modified = path
                        .join("document.json")
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok();
                    recent.push((modified, path, d.name))
                }
            }
        }
        recent.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        self.recent = recent.into_iter().map(|(_, p, n)| (p, n)).collect();
    }
    pub fn open(&mut self, path: PathBuf) {
        let load = || -> Result<_> {
            let doc = Doc::load(&path)?;
            let mut scans = vec![];
            for i in 0..doc.pages {
                let im = image::open(path.join(format!("{i}.png")))?.to_rgba8();
                let (w, h) = im.dimensions();
                let pixels = Pixels::new();
                pixels.set(w, h, im.into_raw());
                scans.push(Scan {
                    pixels,
                    w: w as f32,
                    h: h as f32,
                });
            }
            let mut figures = std::collections::HashMap::new();
            for (i, u) in doc.units.iter().enumerate() {
                if let Some(file) = &u.figure {
                    let im = image::open(path.join(file))?.into_rgba8();
                    let (w, h) = im.dimensions();
                    let pixels = Pixels::new();
                    pixels.set(w, h, im.into_raw());
                    figures.insert(
                        i,
                        Scan {
                            pixels,
                            w: w as f32,
                            h: h as f32,
                        },
                    );
                }
            }
            Ok((doc, scans, figures))
        };
        match load() {
            Ok((doc, scans, figures)) => {
                self.pending = None;
                self.active = None;
                self.hover = None;
                self.dir = path;
                self.scans = scans;
                self.figures = figures;
                self.fields = doc.units.iter().map(|u| TextEdit::new(&u.text)).collect();
                self.doc = doc;
                self.tab = 0;
                self.red = false;
                self.attach = false;
                self.status = "Saved locally".into();
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    pub fn save(&mut self) {
        self.status = match self.doc.save(&self.dir) {
            Ok(()) => "Saved locally".into(),
            Err(e) => format!("Could not save: {e}"),
        }
    }
    pub fn edit(&mut self, i: usize) {
        let text = self.fields[i].text.clone();
        if text != self.doc.units[i].text {
            if self.pending.as_ref().is_some_and(|(id, _)| *id == i) {
                self.pending = None;
            }
            self.doc.edit(i, text, false);
            self.save()
        }
    }
    pub fn move_active(&mut self, delta: isize) {
        if let Some(i) = self.active
            && !self.doc.units[i].furniture()
        {
            self.shift(i, Some(delta))
        } else {
            self.status = "Click a paragraph, table or diagram to move it.".into()
        }
    }
    pub fn shift(&mut self, i: usize, delta: Option<isize>) {
        self.doc.move_block(i, delta);
        self.tab = 0;
        self.save()
    }
    pub fn undo(&mut self, i: usize) {
        self.pending = None;
        let original = self.doc.units[i].original.clone();
        self.fields[i] = TextEdit::new(&original);
        self.doc.edit(i, original, true);
        self.save()
    }
    pub fn check(&mut self, i: usize, j: usize) {
        let u = &mut self.doc.units[i];
        let flag = u.flags.remove(j);
        let word = u.text[flag.range].to_owned();
        self.doc.record(i, "Checked", flag.alt, word);
        self.save();
    }
    pub fn annotate(&mut self, write: bool) {
        if self.red {
            self.status = "Switch to Edit first".into();
            return;
        }
        if let Some(i) = self.active {
            let (a, b) = self.fields[i].range();
            if a < b {
                self.pending = Some((i, a..b));
                self.note = TextEdit::new("");
                if !write {
                    self.add_note()
                }
                return;
            }
        }
        self.status = "Select text in one paragraph or cell first".into();
    }
    pub fn add_note(&mut self) {
        let Some((i, range)) = self.pending.take() else {
            return;
        };
        let u = &mut self.doc.units[i];
        let quote = u.text[range.clone()].to_owned();
        let body = self.note.text.clone();
        u.notes.push(Note {
            range,
            quote: quote.clone(),
            body: body.clone(),
        });
        self.doc.record(
            i,
            if body.is_empty() { "Highlight" } else { "Note" },
            quote,
            body,
        );
        self.tab = 1;
        self.save()
    }
    pub fn remove(&mut self, i: usize, j: usize) {
        let n = self.doc.units[i].notes.remove(j);
        self.doc.record(i, "Removed note", n.quote, n.body);
        self.save()
    }
    pub fn export(&mut self, red: bool) {
        let name = if red { "redline.pdf" } else { "clean.pdf" };
        let path = if self.fixture {
            self.dir.join(name)
        } else {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .set_file_name(name)
                .save_file()
            else {
                return;
            };
            path
        };
        self.status = match pdf::export(&self.doc, &self.dir, &path, red, self.attach) {
            Ok(()) => format!("Exported {}", path.display()),
            Err(e) => format!("Export failed: {e}"),
        };
    }
}
