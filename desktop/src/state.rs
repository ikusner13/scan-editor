use crate::{
    doc::{Doc, Note},
    engine::Engines,
    import, pdf,
};
use anyhow::Result;
use rune::{Pixels, TextEdit, Tx, Waker};
use std::{fs, ops::Range, path::PathBuf, sync::mpsc};
use uuid::Uuid;

use crate::setup::Setup;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
type Loaded = (Doc, Vec<Scan>, std::collections::HashMap<usize, Scan>);
#[derive(Clone, Default)]
pub enum Job {
    #[default]
    Setup,
    Import(PathBuf),
    Open(PathBuf),
    Save,
    Collection,
    QuickRead,
    Correction(usize, Option<usize>),
    Delete,
    Archive,
    Tips,
    Export(pdf::Copy),
    Folder(PathBuf),
}
#[derive(Clone, Default)]
pub struct Progress {
    pub title: String,
    pub step: String,
    pub part: Option<(usize, usize)>,
}
impl Progress {
    pub fn new(title: &str, step: String, part: Option<(usize, usize)>) -> Self {
        Self {
            title: title.into(),
            step,
            part,
        }
    }
}
impl From<&str> for Progress {
    fn from(title: &str) -> Self {
        Self::new(title, String::new(), None)
    }
}
impl std::fmt::Display for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}  {}", self.title, self.step)
    }
}
enum Update {
    Download(Setup),
    Saved(PathBuf),
    Status(Progress),
    Ready(Engines),
    Open(PathBuf, Loaded),
    Error(String),
}
pub struct Scan {
    pub pixels: Pixels,
    pub w: f32,
    pub h: f32,
}
#[derive(Default)]
pub struct State {
    pub feedback: Option<crate::feedback::Form>,
    pub root: PathBuf,
    pub recent: Vec<(PathBuf, String)>,
    pub doc: Doc,
    pub dir: PathBuf,
    pub fields: Vec<TextEdit>,
    pub scans: Vec<Scan>,
    pub visible_page: usize,
    pub figures: std::collections::HashMap<usize, Scan>,
    pub tab: usize,
    pub red: bool,
    pub fixing: Option<(usize, Range<usize>)>,
    pub hover: Option<usize>,
    pub active: Option<usize>,
    pub pending: Option<(usize, Range<usize>)>,
    pub note: TextEdit,
    pub status: String,
    pub step: String,
    pub part: Option<(usize, usize)>,
    pub busy: bool,
    pub details: bool,
    pub job: Job,
    pub problem: Option<String>,
    pub setup_progress: Setup,
    pub started: Option<std::time::Instant>,
    pub hint: bool,
    pub hide_hint: bool,
    pub options: bool,
    pub settings: bool,
    pub collection_off: bool,
    pub quick_read_off: bool,
    pub power: crate::power::Power,
    pub correction_count: usize,
    pub confirm_delete: bool,
    capture: Option<(usize, Option<usize>)>,
    pub saved: Option<PathBuf>,
    cancel: Arc<AtomicBool>,
    pub fixture: bool,
    engines: Option<Engines>,
    wake: Option<Waker>,
    rx: Option<mpsc::Receiver<Update>>,
}
impl State {
    pub fn init() -> Self {
        Self::from_root(
            dirs::data_local_dir()
                .expect("Local data directory")
                .join("Scan Editor"),
        )
    }
    fn from_root(root: PathBuf) -> Self {
        let mut s = Self {
            root,
            ..Default::default()
        };
        s.quick_read_off = s.root.join("quick-read-off").exists();
        s.collection_off = s.root.join("corrections-off").exists();
        s.hide_hint = s.root.join("hide-tips").exists();
        s.home();
        s
    }
    pub fn toggle_quick_read(&mut self) {
        let path = self.root.join("quick-read-off");
        let result = if self.quick_read_off {
            fs::remove_file(path)
        } else {
            fs::write(path, b"")
        };
        match result {
            Ok(()) => self.quick_read_off = !self.quick_read_off,
            Err(e) => self.fail(Job::QuickRead, e),
        }
    }
    pub fn toggle_collection(&mut self) {
        let path = self.root.join("corrections-off");
        let result = if self.collection_off {
            fs::remove_file(path)
        } else {
            fs::write(path, b"")
        };
        match result {
            Ok(()) => self.collection_off = !self.collection_off,
            Err(e) => self.fail(Job::Collection, e),
        }
    }
    fn fail(&mut self, job: Job, e: impl std::fmt::Display) {
        self.details = false;
        crate::diagnostics::log(&crate::diagnostics::error(&job, &e.to_string()));
        crate::telemetry::failure(&self.root, &job, &e.to_string());
        self.job = job;
        self.problem = Some(e.to_string())
    }
    pub fn settings_view(&mut self) {
        self.confirm_delete = false;
        self.settings = true;
        self.correction_count = fs::read_dir(self.root.join("training"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|s| s == "jsonl"))
            .count();
    }
    pub fn delete_corrections(&mut self) {
        if !self.confirm_delete {
            return;
        }
        match crate::training::clear(&self.root) {
            Ok(()) => {
                self.confirm_delete = false;
                self.correction_count = 0;
                self.status = "Saved corrections deleted".into()
            }
            Err(e) => self.fail(Job::Delete, e),
        }
    }
    pub fn export_corrections(&mut self) {
        let Some(dest) = rfd::FileDialog::new()
            .add_filter("ZIP", &["zip"])
            .set_file_name("corrections.zip")
            .save_file()
        else {
            return;
        };
        let root = self.root.clone();
        self.work(Job::Archive, "Saving your corrections", move |_| {
            crate::training::export(&root, &dest)?;
            Ok(Update::Saved(dest))
        })
    }
    fn save_correction(&mut self) {
        if let Some((i, at)) = self.capture.take()
            && !self.collection_off
            && let Err(e) = crate::training::update(&self.root, &self.dir, &self.doc, i, at)
        {
            self.fail(Job::Correction(i, at), e)
        }
    }
    pub fn toggle_hint(&mut self) {
        let file = self.root.join("hide-tips");
        let result = if self.hide_hint {
            fs::remove_file(file)
        } else {
            fs::write(file, b"")
        };
        match result {
            Ok(()) => self.hide_hint = !self.hide_hint,
            Err(e) => self.fail(Job::Tips, e),
        }
    }
    pub fn setup(&mut self, wake: Waker) {
        self.wake = Some(wake);
        if !self.fixture {
            self.prepare()
        }
    }
    pub fn prepare(&mut self) {
        let root = self.root.join("engines");
        self.setup_progress = Setup::new(&root);
        self.work(Job::Setup, "Checking your reading tools", move |send| {
            Ok(Update::Ready(Engines::setup(&root, &|p| {
                send(Update::Download(p))
            })?))
        });
    }
    fn work(
        &mut self,
        job: Job,
        status: &str,
        run: impl FnOnce(&dyn Fn(Update)) -> Result<Update> + Send + 'static,
    ) {
        crate::diagnostics::log(status);
        self.job = job;
        self.problem = None;
        self.details = false;
        self.status = status.into();
        self.step.clear();
        self.part = None;
        self.started = Some(std::time::Instant::now());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.busy = true;
        let wake = self.wake.clone().unwrap();
        let tick = wake.clone();
        let ticking = Arc::new(AtomicBool::new(true));
        let live = ticking.clone();
        std::thread::spawn(move || {
            while live.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_secs(1));
                tick();
            }
        });
        std::thread::spawn(move || {
            let send = |msg| {
                let _ = tx.send(msg);
                wake();
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&send)))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Background task stopped")));
            ticking.store(false, Ordering::Relaxed);
            send(result.unwrap_or_else(|e| Update::Error(format!("{e:#}"))));
        });
    }
    pub fn poll(&mut self, _: f64, _: &mut Tx) -> bool {
        let mut changed = self.busy;
        while let Some(msg) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            changed = true;
            self.busy = matches!(msg, Update::Status(_) | Update::Download(_));
            match msg {
                Update::Download(p) => {
                    if p.file != self.setup_progress.file || p.step != self.setup_progress.step {
                        crate::diagnostics::log(&format!("Setup step {} {}", p.step + 1, p.file));
                    }
                    self.setup_progress = p
                }
                Update::Status(p) => {
                    self.status = p.title;
                    self.step = p.step;
                    self.part = p.part
                }
                Update::Error(e) => self.fail(self.job.clone(), e),
                Update::Ready(e) => {
                    crate::diagnostics::log("Setup ready");
                    self.engines = Some(e);
                    self.status =
                        "Ready to read offline. Your documents stay on this computer.".into()
                }
                Update::Open(path, loaded) => self.show(path, loaded),
                Update::Saved(path) => self.saved = Some(path),
            }
        }
        #[cfg(windows)]
        if !self.fixture
            && (if self.busy {
                matches!(self.job, Job::Import(_))
            } else {
                self.scans.is_empty() && !self.settings
            })
        {
            let power = crate::power::current();
            changed |= self.power != power;
            self.power = power;
        }
        changed
    }
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.rx = None;
        self.busy = false;
        self.problem = None;
        self.status = "Stopped. Choose a scan when you’re ready.".into()
    }
    pub fn retry(&mut self) {
        self.problem = None;
        match self.job.clone() {
            Job::Setup => self.prepare(),
            Job::Import(path) => self.read(path),
            Job::Open(path) => self.open(path),
            Job::Save => self.save(),
            Job::QuickRead => self.toggle_quick_read(),
            Job::Tips => self.toggle_hint(),
            Job::Collection => self.toggle_collection(),
            Job::Correction(i, at) => {
                self.capture = Some((i, at));
                self.save_correction()
            }
            Job::Delete => self.delete_corrections(),
            Job::Archive => self.export_corrections(),
            Job::Export(kind) => self.export(kind),
            Job::Folder(path) => self.folder(path),
        }
    }
    pub fn open_folder(path: &std::path::Path) -> std::io::Result<()> {
        let command = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(command)
            .arg(path.parent().unwrap())
            .spawn()?;
        Ok(())
    }
    pub fn folder(&mut self, path: PathBuf) {
        if let Err(e) = Self::open_folder(&path) {
            self.fail(Job::Folder(path), e)
        }
    }
    pub fn choose(&mut self) {
        if self.busy {
            return;
        }
        let Some(_) = self.engines else {
            self.prepare();
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Scans", &["png", "jpg", "jpeg", "pdf"])
            .pick_file()
        else {
            return;
        };
        self.read(path)
    }
    fn read(&mut self, path: PathBuf) {
        let mut engines = self.engines.clone().unwrap();
        self.cancel = Default::default();
        engines.cancel = self.cancel.clone();
        engines.quick_read = !self.quick_read_off;
        #[cfg(windows)]
        {
            self.power = crate::power::current();
            crate::diagnostics::log(&format!("Read {:?}", self.power));
        }
        let read = crate::telemetry::Read::start(&self.root, engines.quick_read, self.power);
        let dir = self.root.join("documents").join(Uuid::new_v4().to_string());
        self.work(
            Job::Import(path.clone()),
            "Getting ready to read",
            move |send| {
                let result =
                    import::import(&path, &dir, &engines, &read, &|p| send(Update::Status(p)));
                if result.is_err() || engines.cancel.load(Ordering::Relaxed) {
                    let _ = fs::remove_dir_all(&dir);
                    result?;
                    anyhow::bail!("Cancelled")
                }
                send(Update::Status("Opening your editable document".into()));
                let loaded = read.step("Import open editor", || Self::load(&dir))?;
                if engines.cancel.load(Ordering::Relaxed) {
                    let _ = fs::remove_dir_all(&dir);
                    anyhow::bail!("Cancelled")
                }
                read.finish(loaded.0.pages, loaded.0.sources.len());
                Ok(Update::Open(dir, loaded))
            },
        )
    }
    pub fn home(&mut self) {
        self.options = false;
        self.settings = false;
        self.saved = None;
        self.problem = None;
        self.status = "Your work stays on this computer.".into();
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
        self.cancel = Default::default();
        if self.fixture {
            self.show(path.clone(), Self::load(&path).unwrap());
            return;
        }
        self.work(
            Job::Open(path.clone()),
            "Opening your saved document",
            move |_| {
                let loaded = Self::load(&path)?;
                Ok(Update::Open(path, loaded))
            },
        )
    }
    fn load(path: &std::path::Path) -> Result<Loaded> {
        let mut doc = Doc::load(path)?;
        let mut scans = vec![];
        for i in 0..doc.pages {
            let im = image::open(path.join(format!("{i}.png")))?.to_rgba8();
            let (w, h) = im.dimensions();
            if doc.units.iter().any(|u| {
                u.figure.is_none()
                    && (u.page == i || u.joins.iter().any(|j| j.page == i))
                    && (u.cell.is_some() || !u.words.iter().any(|w| w.page == i))
            }) {
                doc.locate(i, w, h, im.as_raw());
            }
            let pixels = Pixels::new();
            pixels.set(w, h, im.into_raw());
            scans.push(Scan {
                pixels,
                w: w as f32,
                h: h as f32,
            });
        }
        crate::native_text::locate(&mut doc, path)?;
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
    }
    fn show(&mut self, path: PathBuf, (doc, scans, figures): Loaded) {
        self.hint = true;
        self.pending = None;
        self.active = None;
        self.hover = None;
        self.dir = path;
        self.visible_page = 0;
        self.scans = scans;
        self.figures = figures;
        self.fields = doc.units.iter().map(|u| TextEdit::new(&u.text)).collect();
        self.doc = doc;
        self.tab = 0;
        self.red = false;
        self.fixing = None;
        self.status = "Saved locally".into();
    }
    pub fn save(&mut self) {
        self.status = match self.doc.save(&self.dir) {
            Ok(()) => {
                self.save_correction();
                "Saved locally".into()
            }
            Err(e) => {
                self.fail(Job::Save, e);
                "Unsaved edits".into()
            }
        }
    }
    pub fn fix(&mut self, i: usize, range: Range<usize>) {
        self.fixing = Some((i, range));
        self.edit(i);
        self.fixing = None;
    }
    pub fn classify(&mut self, i: usize, old: Range<usize>) {
        let u = &mut self.doc.units[i];
        let was_fix = u.fixes.contains(&old);
        if was_fix {
            u.fixes.retain(|r| *r != old)
        } else {
            u.fixes.push(old)
        }
        let (a, b) = if was_fix {
            ("Reading fix", "Change")
        } else {
            ("Change", "Reading fix")
        };
        self.doc.record(i, "Reclassified", a.into(), b.into());
        self.capture = Some((i, None));
        self.fixing = None;
        self.save()
    }
    pub fn edit(&mut self, i: usize) {
        let text = self.fields[i].text.clone();
        if text != self.doc.units[i].text {
            if self.pending.as_ref().is_some_and(|(id, _)| *id == i) {
                self.pending = None;
            }
            let before = &self.doc.units[i];
            let was_fix = !before.fixes.is_empty();
            let fixing = self
                .fixing
                .take()
                .filter(|(id, r)| {
                    *id == i
                        && text.starts_with(&before.text[..r.start])
                        && text.ends_with(&before.text[r.end..])
                        && text.len() >= before.text.len() - r.len()
                })
                .map(|(_, r)| r.start..text.len() - (before.text.len() - r.end));
            self.doc.edit(i, text, false);
            let unit = &mut self.doc.units[i];
            if let Some(r) = fixing {
                for e in unit.edits() {
                    if e.fix || e.new.start < r.start || e.new.start > r.end {
                        continue;
                    }
                    // Number flags leave trailing punctuation outside the selection.
                    // The word diff includes it, but only unchanged marks belong to the fix.
                    let tail = &unit.text[r.end.min(e.new.end)..e.new.end];
                    if tail.trim_matches(['.', ',', ';', ':']).is_empty()
                        && unit.original[e.old.clone()].ends_with(tail)
                    {
                        unit.fixes.push(e.old)
                    }
                }
                self.fixing = Some((i, r));
            }
            if was_fix || !unit.fixes.is_empty() {
                self.capture = Some((i, None));
            }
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
        self.fixing = None;
        let original = self.doc.units[i].original.clone();
        self.fields[i] = TextEdit::new(&original);
        self.doc.edit(i, original, true);
        self.capture = Some((i, None));
        self.save()
    }
    pub fn check(&mut self, i: usize, j: usize) {
        let u = &mut self.doc.units[i];
        let flag = u.flags.remove(j);
        self.capture = Some((i, Some(flag.range.start)));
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
    pub fn export(&mut self, kind: pdf::Copy) {
        let name = kind.name();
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
        let doc = self.doc.clone();
        let dir = self.dir.clone();
        self.options = false;
        if self.fixture {
            pdf::export(&doc, &dir, &path, kind).unwrap();
            self.saved = Some(path);
            return;
        }
        self.work(Job::Export(kind), "Saving your PDF", move |_| {
            pdf::export(&doc, &dir, &path, kind)?;
            Ok(Update::Saved(path))
        });
    }
}

#[test]
fn quick_read_defaults_on_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    let open = || State::from_root(dir.path().into());
    let mut s = open();
    assert!(!s.quick_read_off);
    s.toggle_quick_read();
    let mut s = open();
    assert!(s.quick_read_off);
    s.toggle_quick_read();
    assert!(!open().quick_read_off);
}
