use crate::state::Job;
use std::{backtrace::Backtrace, fs, io::Write, path::Path, sync::Mutex, time::Instant};

const LIMIT: usize = 128 * 1024;
static LOCK: Mutex<()> = Mutex::new(());

fn append(root: &Path, message: &str) -> std::io::Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = root.join("recent.log");
    let line = format!("{} {message}\n", chrono::Utc::now().to_rfc3339());
    let line = &line[..line.floor_char_boundary(LIMIT)];
    if fs::metadata(&path).is_ok_and(|m| m.len() + line.len() as u64 > LIMIT as u64) {
        let old = fs::read_to_string(&path)?;
        let start = old.ceil_char_boundary(
            old.len()
                .saturating_sub((LIMIT - line.len()).min(LIMIT / 2)),
        );
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        tmp.write_all(&old.as_bytes()[start..])?;
        tmp.write_all(line.as_bytes())?;
        tmp.persist(path)?;
    } else {
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(line.as_bytes())?;
    }
    Ok(())
}

pub fn log(message: &str) {
    if let Some(root) = dirs::data_local_dir() {
        let _ = append(&root.join("Scan Editor"), message);
    }
}

pub fn start() -> Option<std::path::PathBuf> {
    let root = dirs::data_local_dir()?.join("Scan Editor");
    Some(start_in(root))
}

fn start_in(root: std::path::PathBuf) -> std::path::PathBuf {
    let _ = fs::create_dir_all(&root);
    let marker = root.join("running");
    if marker.exists() {
        let _ = append(
            &root,
            "Previous session did not close cleanly or another window is open",
        );
    }
    let _ = fs::write(&marker, b"running");
    let _ = append(
        &root,
        concat!(
            "Startup ",
            env!("CARGO_PKG_VERSION"),
            " ",
            env!("SCAN_COMMIT")
        ),
    );
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Panic payloads may quote the input that triggered the failure.
        let location = info
            .location()
            .map(|l| {
                format!(
                    "{}:{}",
                    l.file().rsplit(['/', '\\']).next().unwrap_or(""),
                    l.line()
                )
            })
            .unwrap_or_default();
        let trace = Backtrace::force_capture().to_string();
        let frames = trace
            .lines()
            .filter(|l| !l.trim_start().starts_with("at "))
            .collect::<Vec<_>>()
            .join("\n");
        let _ = append(&root, &format!("Panic {location}\n{frames}"));
        previous(info);
    }));
    marker
}

pub fn timed<T>(step: &'static str, run: impl FnOnce() -> T) -> T {
    log(step);
    let start = Instant::now();
    let result = run();
    log(&format!(
        "{step} elapsed {} ms",
        start.elapsed().as_millis()
    ));
    result
}

pub fn error(job: &Job, raw: &str) -> String {
    // Never interpolate an arbitrary decoder, filesystem or server error.
    let detail = [
        "Permission denied",
        "Access denied",
        "No readable regions",
        "Cancelled",
        "Background task stopped",
        "OCR response truncated",
        "Missing OCR response",
        "No pages in PDF",
        "The source pixels changed",
        "Checksum failed",
        "llama-server exited",
        "Network unreachable",
        "No such file or directory",
        "No space left on device",
    ]
    .into_iter()
    .find(|s| raw.contains(s))
    .unwrap_or("Details withheld");
    format!("{} ({detail})", crate::ui::error_message(job, raw))
}

#[test]
fn bounded_log_keeps_latest_event() {
    let dir = tempfile::tempdir().unwrap();
    for _ in 0..16 {
        append(dir.path(), &"é".repeat(8192)).unwrap();
    }
    append(dir.path(), "latest").unwrap();
    let log = fs::read_to_string(dir.path().join("recent.log")).unwrap();
    assert!(log.len() <= LIMIT && log.ends_with("latest\n"));
}

#[test]
fn panic_survives_restart_without_its_payload() {
    const CHILD: &str = "SCAN_EDITOR_PANIC_TEST_DIR";
    if let Some(root) = std::env::var_os(CHILD) {
        let restart = Path::new(&root).join("running").exists();
        let marker = start_in(root.into());
        if restart {
            fs::remove_file(marker).unwrap();
            return;
        }
        panic!("SECRET input");
    }
    // The child owns its panic hook and leaves the marker behind.
    let tmp = tempfile::tempdir().unwrap();
    let child = || {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "diagnostics::panic_survives_restart_without_its_payload",
            ])
            .env(CHILD, tmp.path())
            .output()
            .unwrap()
    };
    assert!(!child().status.success());
    assert!(tmp.path().join("running").exists());
    assert!(child().status.success());
    assert!(!tmp.path().join("running").exists());
    let log = fs::read_to_string(tmp.path().join("recent.log")).unwrap();
    assert!(log.contains("Panic diagnostics.rs:") && !log.contains("SECRET"));
    assert!(log.contains("Previous session did not close cleanly"));
}
