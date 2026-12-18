#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod doc;
mod engine;
mod grid;
mod import;
mod join;
mod layout;
mod order;
mod parse;
mod pdf;
#[cfg(any(test, debug_assertions))]
mod sample;
mod state;
mod ui;
use state::State;
fn main() {
    rune::run(rune::AppSpec::<State> {
        #[cfg(debug_assertions)]
        scenes: &[("invoice", sample::editor), ("redline", sample::redline)],
        min_size: Some((1024., 640.)),
        setup: Some(State::setup),
        poll: Some(State::poll),
        ..rune::AppSpec::new("Scan Editor", (1420., 900.), State::init, ui::view)
    });
}
