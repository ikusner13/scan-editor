use crate::{State, doc::Doc};
use std::{fs, path::PathBuf};
pub fn sample(s: &mut State) {
    s.fixture = true;
    s.root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/renders");
    let dir = s.root.join("documents/example");
    fs::create_dir_all(&dir).unwrap();
    let image = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../samples/invoice_awful.png");
    fs::copy(&image, dir.join("0.png")).unwrap();
    let mut doc: Doc = serde_json::from_str(include_str!("../tests/invoice.json")).unwrap();
    // Replay an earlier misreading so the demo has a correction to make.
    doc.units[28].text = "63.00".into();
    doc.units[28].original = "63.00".into();
    doc.units[28].flags[0].replacement = Some("65.00".into());
    doc.units[28].flags[0].alt = "read “65.00”".into();
    doc.units[11].flags.push(crate::doc::Flag {
        range: 0..10,
        replacement: None,
        scan: false,
        alt: "read “Demol ition”".into(),
    });
    doc.name = "Invoice · March 18, 2026".into();
    doc.save(&dir).unwrap();
    s.home();
}
pub fn editor(s: &mut State) {
    sample(s);
    s.open(s.recent[0].0.clone());
    s.tab = 2;
    s.hover = Some(28);
}
pub fn redline(s: &mut State) {
    editor(s);
    s.fields[28].replace_text("65.00");
    s.edit(28);
    s.active = Some(28);
    s.fields[28].set_selection(0, 5);
    s.annotate(true);
    s.note.replace_text("Checked against the paper invoice.");
    s.add_note();
    s.tab = 0;
    s.red = true;
}

#[test]
fn workflow() {
    use rune::{Env, Key, KeyEvent, Runtime};
    let mut state = State::default();
    sample(&mut state);
    let mut rt = Runtime::new(
        state,
        crate::ui::view,
        (1420., 900.),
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
    click(&mut rt, "recent-0");
    assert_eq!(rt.state.doc.units[28].text, "63.00");
    assert!(rt.state.doc.units.iter().all(|u| !u.boxes().is_empty()));
    assert_ne!(
        rt.state.doc.units[28].boxes(),
        rt.state.doc.units[29].boxes()
    );
    click(&mut rt, "tab-2");
    click(&mut rt, "fix-11-0");
    for c in "Remove".chars() {
        rt.key(KeyEvent::from(Key::Text(c.to_string())));
        rt.frame(0.);
    }
    assert_eq!(rt.state.doc.units[11].fixes, [0..10]);
    click(&mut rt, "tab-0");
    click(&mut rt, "undo-11");
    click(&mut rt, "tab-2");
    click(&mut rt, "use-28-0");
    assert_eq!(rt.state.doc.units[28].text, "65.00");
    assert_eq!(rt.state.doc.units[28].fixes, [0..5]);
    click(&mut rt, "tab-0");
    click(&mut rt, "kind-28-0");
    assert!(rt.state.doc.units[28].fixes.is_empty());
    click(&mut rt, "undo-28");
    click(&mut rt, "unit-28");
    rt.state.fields[28].set_selection(0, 5);
    rt.key(KeyEvent::from(Key::Text("65.00".into())));
    rt.frame(0.);
    assert_eq!(rt.state.doc.units[28].text, "65.00");
    assert!(rt.state.doc.units[28].flags.is_empty());
    rt.state.fields[28].set_selection(0, 5);
    click(&mut rt, "feedback");
    let report = rt.state.feedback.as_ref().unwrap();
    assert!(report.location.contains("Block 29"));
    assert!(report.reading.contains("Selected: 65.00"));
    click(&mut rt, "include-page");
    click(&mut rt, "include-text");
    assert!(rt.state.feedback.as_ref().unwrap().scan);
    assert!(rt.state.feedback.as_ref().unwrap().text);
    click(&mut rt, "cancel");
    click(&mut rt, "note");
    click(&mut rt, "note-body");
    rt.key(KeyEvent::from(Key::Text("Checked on paper".into())));
    rt.frame(0.);
    click(&mut rt, "save-note");
    assert_eq!(rt.state.doc.units[28].notes[0].body, "Checked on paper");
    click(&mut rt, "up");
    assert_eq!(rt.state.doc.log.last().unwrap().kind, "Moved");
    click(&mut rt, "down");
    assert!(rt.state.doc.moved.is_empty());
    click(&mut rt, "red");
    assert!(rt.state.red);
    click(&mut rt, "export");
    click(&mut rt, "clean");
    click(&mut rt, "done");
    click(&mut rt, "export");
    click(&mut rt, "original");
    click(&mut rt, "done");
    click(&mut rt, "export");
    click(&mut rt, "red-pdf");
    click(&mut rt, "done");
    let dir = rt.state.dir.clone();
    for (kind, pages) in [("scan", 1), ("clean", 1), ("redline", 1)] {
        let file = dir.join(format!("{kind}.pdf"));
        assert_eq!(crate::import::images(&file).unwrap().len(), pages);
    }
    click(&mut rt, "home");
    click(&mut rt, "recent-0");
    assert_eq!(rt.state.doc.units[28].notes[0].quote, "65.00");
    click(&mut rt, "undo-28");
    assert_eq!(rt.state.doc.units[28].text, "63.00");
    click(&mut rt, "tab-2");
    rt.state.doc.units[11].flags.push(crate::doc::Flag {
        range: 0..10,
        alt: "Demolition".into(),
        scan: false,
        replacement: None,
    });
    rt.frame(0.);
    click(&mut rt, "check-11-0");
    assert_eq!(rt.state.doc.log.last().unwrap().kind, "Checked");

    click(&mut rt, "tab-0");
    rt.state.doc.quick_read = true;
    rt.state.doc.units[28].flags.push(crate::doc::Flag {
        range: 0..5,
        alt: "Check the decimal point against the scan".into(),
        replacement: None,
        scan: true,
    });
    rt.frame(0.);
    click(&mut rt, "tab-2");
    click(&mut rt, "fix-28-0");
    assert_eq!(rt.state.fields[28].selected(), "63.00");
    click(&mut rt, "check-28-0");
    assert!(rt.state.doc.units[28].flags.is_empty());
}

pub fn setup(s: &mut State) {
    s.fixture = true;
    s.busy = true;
    let mut progress = crate::setup::Setup::new(&s.root.join("demo"));
    progress.done = [progress.total[0], progress.total[1], 679000000, 0];
    progress.step = 2;
    progress.file = "mmproj-PaddleOCR-VL-1.8-Q8_0.gguf".into();
    progress.started -= std::time::Duration::from_secs(45);
    s.started = Some(progress.started);
    s.setup_progress = progress;
}
pub fn busy(s: &mut State, title: &str) {
    s.fixture = true;
    s.busy = true;
    s.status = title.into();
    s.job = crate::state::Job::Import("scan.pdf".into());
    s.started = Some(std::time::Instant::now() - std::time::Duration::from_secs(16));
}
#[cfg(debug_assertions)]
pub fn quick_reading(s: &mut State) {
    busy(s, "Reading your scan");
    s.step = "Step 2 of 2 · Reading the text · page 2 of 3".into();
    s.part = Some((9, 19))
}
pub fn error(s: &mut State, raw: &str) {
    s.fixture = true;
    s.problem = Some(raw.into());
}

pub fn diagram(s: &mut State) {
    use crate::doc::Unit;
    s.fixture = true;
    s.root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/renders");
    let dir = s.root.join("diagram");
    fs::create_dir_all(&dir).unwrap();
    let scan = image::open("../samples/diagram.png").unwrap();
    scan.save(dir.join("0.png")).unwrap();
    scan.crop_imm(157, 328, 930, 335)
        .save(dir.join("figure.png"))
        .unwrap();
    let mut doc = Doc {
        name: "Drain layout".into(),
        pages: 1,
        ..Default::default()
    };
    for (kind, value) in [
        ("doc_title", "Basement Drain Layout"),
        (
            "text",
            "The sketch below shows how the new drain line runs from the laundry corner to the main stack. Flow goes from left to right.",
        ),
        ("image", ""),
        (
            "callouts",
            "Laundry sink · Cleanout A · Main stack · Floor drain · 38 ft · 12 ft",
        ),
        ("figure_title", "Figure 1. Drain line plan, not to scale."),
    ] {
        doc.units.push(Unit {
            kind: kind.into(),
            text: value.into(),
            original: value.into(),
            title: kind == "doc_title",
            figure: (kind == "image").then(|| "figure.png".into()),
            ..Default::default()
        });
    }
    doc.save(&dir).unwrap();
    s.open(dir)
}

pub fn feedback(s: &mut State) {
    redline(s);
    s.fields[28].set_selection(0, 5);
    crate::feedback::open(s);
    let f = s.feedback.as_mut().unwrap();
    f.category = 0;
    f.message
        .replace_text("The price was read as 63.00. It should be 65.00.");
    f.scan = true;
    f.text = true;
}
