#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod diagnostics;
mod doc;
mod engine;
mod feedback;
mod grid;
mod import;
mod join;
mod layout;
mod native_text;
mod numbers;
mod order;
mod original;
mod parse;
mod pdf;
mod position;
mod power;
#[cfg(any(test, debug_assertions))]
mod sample;
mod setup;
mod state;
mod telemetry;
mod training;
mod ui;
use state::State;
fn main() {
    let marker = (!std::env::args_os().any(|a| a == "--scene"))
        .then(diagnostics::start)
        .flatten();
    rune::run(rune::AppSpec::<State> {
        #[cfg(debug_assertions)]
        scenes: &[
            ("feedback-empty", |s| {
                sample::editor(s);
                feedback::open(s)
            }),
            ("feedback-filled", sample::feedback),
            ("feedback-saved", |s| {
                sample::feedback(s);
                feedback::save(s)
            }),
            ("feedback-no-mail", |s| {
                sample::feedback(s);
                feedback::save(s);
                s.feedback.as_mut().unwrap().mail_notice = Some(feedback::COPIED)
            }),
            ("invoice", sample::editor),
            ("diagram", sample::diagram),
            ("error-details", |s| {
                sample::error(s, "Checksum failed for inference.onnx");
                s.details = true
            }),
            ("cancelled", |s| {
                sample::sample(s);
                s.cancel()
            }),
            ("redline", sample::redline),
            ("home", sample::sample),
            ("empty", |s| {
                sample::sample(s);
                s.recent.clear()
            }),
            ("setup", sample::setup),
            ("details", |s| {
                sample::setup(s);
                s.details = true
            }),
            ("checking", |s| {
                sample::setup(s);
                s.setup_progress.step = 4;
                s.setup_progress.done = s.setup_progress.total
            }),
            ("offline", |s| sample::error(s, "Network unreachable")),
            ("disk", |s| sample::error(s, "No space left on device")),
            ("checksum", |s| sample::error(s, "Checksum failed")),
            ("editor", |s| {
                sample::editor(s);
                s.tab = 0
            }),
            ("empty-notes", |s| {
                sample::editor(s);
                s.tab = 1
            }),
            ("empty-history", |s| {
                sample::editor(s);
                s.tab = 3
            }),
            ("empty-check", |s| {
                sample::editor(s);
                for u in &mut s.doc.units {
                    u.flags.clear()
                }
            }),
            ("notes", |s| {
                sample::redline(s);
                s.tab = 1;
                s.red = false
            }),
            ("history", |s| {
                sample::redline(s);
                s.tab = 3
            }),
            ("move", |s| {
                sample::editor(s);
                s.shift(1, Some(-1))
            }),
            ("highlight", |s| {
                sample::editor(s);
                s.active = Some(28);
                s.hover = Some(1)
            }),
            ("note", |s| {
                sample::editor(s);
                s.active = Some(28);
                s.fields[28].set_selection(0, 5);
                s.annotate(true)
            }),
            ("export", |s| {
                sample::editor(s);
                s.options = true
            }),
            ("saved", |s| {
                sample::editor(s);
                s.saved = Some(s.dir.join("clean.pdf"))
            }),
            ("collection-off", |s| {
                sample::sample(s);
                s.settings = true;
                s.collection_off = true
            }),
            ("corrections", |s| {
                sample::sample(s);
                s.settings = true;
                s.correction_count = 12
            }),
            ("delete", |s| {
                sample::sample(s);
                s.settings = true;
                s.confirm_delete = true
            }),
            ("deleted", |s| {
                sample::sample(s);
                s.settings = true;
                s.status = "Saved corrections deleted".into()
            }),
            ("correction-error", |s| {
                sample::error(s, "The source pixels changed");
                s.job = state::Job::Correction(0, None)
            }),
            ("opening-page", |s| {
                sample::busy(s, "Opening your scan");
                s.step = "Page 2 of 3".into();
                s.part = Some((2, 3))
            }),
            ("zip-error", |s| {
                sample::error(s, "Access denied");
                s.job = state::Job::Archive
            }),
            ("zip-saving", |s| {
                sample::busy(s, "Saving your corrections");
                s.job = state::Job::Archive
            }),
            ("zip-saved", |s| {
                sample::sample(s);
                s.saved = Some(s.root.join("corrections.zip"))
            }),
            ("settings", |s| {
                sample::sample(s);
                s.settings = true
            }),
            ("save-error", |s| {
                sample::error(s, "Permission denied");
                s.job = crate::state::Job::Save
            }),
            ("read-error", |s| {
                sample::error(s, "No readable regions");
                s.job = crate::state::Job::Import("scan.pdf".into())
            }),
            ("export-error", |s| {
                sample::error(s, "Access denied");
                s.job = crate::state::Job::Export(pdf::Copy::Original)
            }),
            ("start", |s| {
                sample::busy(s, "Getting ready to read");
                s.step = "Step 2 of 3 · Reading the text".into()
            }),
            ("layout", |s| {
                sample::busy(s, "Reading your scan");
                s.step = "Step 1 of 3 · Finding the layout · page 2 of 3".into();
                s.part = Some((2, 3))
            }),
            ("reading", |s| {
                sample::busy(s, "Reading your scan");
                s.step = "Step 2 of 3 · Reading the text · page 2 of 3".into();
                s.part = Some((9, 19))
            }),
            ("quick-reading", sample::quick_reading),
            ("home-battery", |s| {
                sample::sample(s);
                s.power.battery = Some(true)
            }),
            ("reading-battery", |s| {
                sample::quick_reading(s);
                s.power.battery = Some(true)
            }),
            ("reading-saver", |s| {
                sample::quick_reading(s);
                s.power.saver = Some(true)
            }),
            ("reading-balanced", |s| {
                sample::quick_reading(s);
                s.power.best_performance = Some(false)
            }),
            ("double-check", |s| {
                sample::busy(s, "Reading your scan");
                s.step = "Step 3 of 3 · Double-checking with a second reader · page 2 of 3".into();
                s.part = Some((9, 19))
            }),
            ("saving", |s| {
                sample::busy(s, "Saving your PDF");
                s.job = crate::state::Job::Export(pdf::Copy::Original)
            }),
            ("opening", |s| {
                sample::busy(s, "Opening your saved document")
            }),
        ],
        min_size: Some((1024., 640.)),
        setup: Some(State::setup),
        poll: Some(State::poll),
        ..rune::AppSpec::new("Scan Editor", (1366., 768.), State::init, ui::view)
    });
    if let Some(path) = marker {
        let _ = std::fs::remove_file(path);
    }
}
