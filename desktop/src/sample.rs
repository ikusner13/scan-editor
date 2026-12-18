use crate::{
    State,
    doc::{Doc, doubts},
    grid, parse,
};
use std::{fs, path::PathBuf};
pub fn sample(s: &mut State) {
    s.fixture = true;
    s.root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/renders");
    let dir = s.root.join("documents/example");
    fs::create_dir_all(&dir).unwrap();
    let image = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../samples/invoice_awful.png");
    fs::copy(&image, dir.join("0.png")).unwrap();
    let raw: serde_json::Value =
        serde_json::from_str(include_str!("../tests/invoice.json")).unwrap();
    let bbox = grid::detect(&image::open(image).unwrap().to_luma8());
    let mut units = parse::parse(raw[0].as_str().unwrap(), raw[1].as_str(), bbox, 0);
    doubts(&mut units, raw[4].as_str().unwrap());
    Doc {
        name: "Invoice · March 18, 2026".into(),
        units,
        pages: 1,
        ..Default::default()
    }
    .save(&dir)
    .unwrap();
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
    click(&mut rt, "unit-28");
    rt.state.fields[28].set_selection(0, 5);
    rt.key(KeyEvent::from(Key::Text("65.00".into())));
    rt.frame(0.);
    assert_eq!(rt.state.doc.units[28].text, "65.00");
    assert!(rt.state.doc.units[28].flags.is_empty());
    rt.state.fields[28].set_selection(0, 5);
    click(&mut rt, "note");
    click(&mut rt, "note-body");
    rt.key(KeyEvent::from(Key::Text("Checked on paper".into())));
    rt.frame(0.);
    click(&mut rt, "save-note");
    assert_eq!(rt.state.doc.units[28].notes[0].body, "Checked on paper");
    click(&mut rt, "red");
    assert!(rt.state.red);
    click(&mut rt, "clean");
    click(&mut rt, "attach");
    click(&mut rt, "red-pdf");
    let dir = rt.state.dir.clone();
    for (kind, pages) in [("clean", 1), ("redline", 2)] {
        let file = dir.join(format!("{kind}.pdf"));
        assert_eq!(crate::import::images(&file).unwrap().len(), pages);
    }
    click(&mut rt, "home");
    click(&mut rt, "recent-0");
    assert_eq!(rt.state.doc.units[28].notes[0].quote, "65.00");
    click(&mut rt, "undo-28");
    assert_eq!(rt.state.doc.units[28].text, "63.00");
    click(&mut rt, "tab-2");
    click(&mut rt, "check-11-0");
    assert_eq!(rt.state.doc.log.last().unwrap().kind, "Checked");
}
