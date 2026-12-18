use crate::{diagnostics, engine::Build, power::Power};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Instant,
};

const FILE: &str = "telemetry.jsonl";
static MACHINE: LazyLock<String> = LazyLock::new(machine);

fn record(root: &Path, mut event: Value) {
    event["utc"] = json!(chrono::Utc::now().to_rfc3339());
    let _ = diagnostics::append_line(root, FILE, &format!("{event}\n"));
}

pub fn startup(root: &Path) {
    record(
        root,
        json!({"event":"startup", "version":env!("CARGO_PKG_VERSION"), "commit":env!("SCAN_COMMIT")}),
    );
    let root = root.to_owned();
    std::thread::spawn(move || record(&root, json!({"event":"machine","machine":*MACHINE})));
}

pub fn error(root: &Path, message: &'static str) {
    record(root, json!({"event":"error","error":message}));
}

pub fn failure(root: &Path, job: &crate::state::Job, raw: &str) {
    record(
        root,
        json!({"event":"error","error":diagnostics::error(job, raw)}),
    );
}

pub struct Read {
    root: PathBuf,
    id: uuid::Uuid,
    start: Instant,
    quick: bool,
    power: Power,
    primary: Cell<Option<Build>>,
    checker: Cell<Option<Build>>,
}

impl Read {
    pub fn start(root: &Path, quick: bool, power: Power) -> Self {
        let read = Self {
            root: root.to_owned(),
            id: uuid::Uuid::new_v4(),
            start: Instant::now(),
            quick,
            power,
            primary: Cell::default(),
            checker: Cell::default(),
        };
        read.log(json!({"event":"start","quick":quick,"power":power,"version":env!("CARGO_PKG_VERSION"),"commit":env!("SCAN_COMMIT")}));
        read
    }

    fn log(&self, mut event: Value) {
        event["read"] = json!(self.id.to_string());
        record(&self.root, event)
    }

    pub fn step<T>(&self, name: &'static str, f: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = diagnostics::timed(name, f);
        self.log(json!({"event":"step","step":name,"ms":start.elapsed().as_millis()}));
        result
    }

    pub fn layout(&self, pages: usize, regions: usize) {
        self.log(json!({"event":"layout","pages":pages,"regions":regions}));
    }

    pub fn served(&self, checker: bool, build: Build) {
        let slot = if checker {
            &self.checker
        } else {
            &self.primary
        };
        slot.set(Some(build));
    }

    pub fn failed(&self, checker: bool, build: Build, e: &anyhow::Error) {
        let detail = diagnostics::error_detail(&e.to_string());
        self.log(json!({"event":"failure","build":build,"checker":checker,"error":format!("{build:?} reader failed ({detail})")}));
    }

    pub fn region(
        &self,
        checker: bool,
        build: Build,
        page: usize,
        region: usize,
        timings: &Value,
        image_ms: Option<f64>,
    ) {
        // Whitelist only numeric timing fields. Never serialize the server response.
        self.log(json!({
            "event":"region","checker":checker,"build":build,"page":page,"region":region,
            "prompt_n":timings["prompt_n"].as_u64(),"prompt_ms":timings["prompt_ms"].as_f64(),
            "image_ms":image_ms,"predicted_n":timings["predicted_n"].as_u64(),
            "predicted_ms":timings["predicted_ms"].as_f64()
        }));
    }

    pub fn finish(&self, pages: usize, regions: usize) {
        self.log(json!({
            "event":"complete","ms":self.start.elapsed().as_millis(),"pages":pages,"regions":regions,
            "quick":self.quick,"primary":self.primary.get(),"checker":self.checker.get(),"power":self.power
        }));
    }
}

fn safe_hardware(value: &str) -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    if value.contains(['/', '\\', '\n', '\r'])
        || (!user.is_empty() && value.to_lowercase().contains(&user.to_lowercase()))
    {
        return "Unknown hardware".into();
    }
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(windows)]
fn machine() -> String {
    use std::os::windows::process::CommandExt;
    // Only ask CIM for hardware labels and counts, never system or account names.
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$c = Get-CimInstance Win32_Processor -Property Name,NumberOfCores,NumberOfLogicalProcessors
$g = Get-CimInstance Win32_VideoController -Property Name
$o = Get-CimInstance Win32_OperatingSystem -Property Caption,Version,BuildNumber
$m = Get-CimInstance Win32_ComputerSystem -Property TotalPhysicalMemory
"$($o.Caption) $($o.Version) build $($o.BuildNumber), $($c.Name), $($c.NumberOfCores) cores, $($c.NumberOfLogicalProcessors) threads, $([math]::Round($m.TotalPhysicalMemory / 1GB)) GB RAM, GPU $($g.Name -join ', ')"
"#;
    let Some(system) = std::env::var_os("SystemRoot") else {
        return "Windows".into();
    };
    std::process::Command::new(
        PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    )
    .args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ])
    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
    .output()
    .ok()
    .filter(|v| v.status.success() && !v.stdout.is_empty())
    .map(|v| safe_hardware(String::from_utf8_lossy(&v.stdout).trim()))
    .unwrap_or_else(|| "Windows (hardware unavailable)".into())
}

#[cfg(target_os = "macos")]
fn machine() -> String {
    let sysctl = |key| {
        std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", key])
            .output()
            .ok()
            .map(|o| safe_hardware(String::from_utf8_lossy(&o.stdout).trim()))
            .unwrap_or_default()
    };
    let cpu = sysctl("machdep.cpu.brand_string");
    let gib = sysctl("hw.memsize").parse::<u64>().unwrap_or_default() >> 30;
    format!(
        "macOS, {cpu}, {} cores, {} threads, {gib} GB RAM, GPU {cpu}",
        sysctl("hw.physicalcpu"),
        sysctl("hw.logicalcpu")
    )
}

#[cfg(not(any(windows, target_os = "macos")))]
fn machine() -> String {
    let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = info
        .lines()
        .find_map(|line| {
            line.strip_prefix("model name")
                .and_then(|s| s.split_once(':'))
        })
        .map_or_else(
            || std::env::consts::ARCH.to_owned(),
            |(_, s)| safe_hardware(s),
        );
    format!("{}, {model}", std::env::consts::OS)
}

pub fn snapshot(root: &Path) -> (String, String) {
    let log = fs::read_to_string(root.join(FILE)).unwrap_or_default();
    let mut summary = format!("Scan Editor {}\n{}\n", env!("CARGO_PKG_VERSION"), *MACHINE);
    let events = log
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect::<Vec<_>>();
    if !events.iter().any(|e| e["event"] == "complete") {
        summary.push_str("No completed reads recorded yet.\n");
    }
    for event in events.iter().filter(|e| e["event"] == "complete").take(3) {
        let pages = event["pages"].as_u64().unwrap_or_default();
        if pages == 0 {
            continue;
        }
        let secs = event["ms"].as_f64().unwrap_or_default() / 1000. / pages as f64;
        let mode = if event["quick"] == true {
            "Quick read"
        } else {
            "Both readers"
        };
        let build = match (event["primary"].as_str(), event["checker"].as_str()) {
            (Some("vulkan"), Some("cpu")) => "Vulkan then CPU",
            (Some("cpu"), Some("vulkan")) => "CPU then Vulkan",
            (Some("vulkan"), _) => "Vulkan",
            (Some("cpu"), _) => "CPU",
            _ => "system default",
        };
        let source = if event["power"]["battery"] == true {
            ", on battery"
        } else {
            ""
        };
        let power = if event["power"]["saver"] == true {
            ", battery saver"
        } else if event["power"]["best_performance"] == false {
            ", below Best performance"
        } else {
            ""
        };
        let unit = if pages == 1 { "page" } else { "pages" };
        summary.push_str(&format!(
            "{mode}, {build}{source}{power}, {pages} {unit}, {secs:.1} seconds per page\n"
        ));
    }
    if !events.iter().any(|e| e["error"].is_string()) {
        summary.push_str("No recent errors recorded.\n");
    }
    for error in events.iter().filter_map(|e| e["error"].as_str()).take(3) {
        summary.push_str(&format!("Recent error — {error}\n"));
    }
    (summary, log)
}

// b13435 trace level 4 exposes the encoder interval only in the server log.
// Keep microsecond timestamps in memory and discard every message.
pub fn image_times(stream: impl std::io::Read, tx: std::sync::mpsc::Sender<(usize, f64)>) {
    use std::io::{BufRead, BufReader};
    let mut start = None;
    let mut request = 0;
    for line in BufReader::new(stream).split(b'\n').map_while(Result::ok) {
        let Ok(entry) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let (Some(msg), Some(t)) = (entry["msg"].as_str(), entry["time"].as_u64()) else {
            continue;
        };
        if msg.contains("encoding mtmd batch from idx") {
            request += 1;
            start = Some(t);
        } else if msg.starts_with("decoding image batch 1/")
            && let Some(elapsed) = start.take().and_then(|s| t.checked_sub(s))
        {
            let _ = tx.send((request, elapsed as f64 / 1000.));
        }
    }
}

#[test]
#[ignore = "downloads models and runs local OCR"]
fn real_reader_timings() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let mut engines = crate::engine::Engines::setup(Path::new("../.runs/gguf"), &|_| {})?;
    engines.quick_read = false;
    let read = Read::start(root.path(), false, Power::default());
    let doc = crate::import::import(
        Path::new("../samples/sidebyside.png"),
        &root.path().join("doc"),
        &engines,
        &read,
        &|_| {},
    )?;
    read.finish(doc.pages, doc.sources.len());
    let (summary, log) = snapshot(root.path());
    println!("{summary}{log}");
    assert!(!log.contains("Fixture Schedule") && !log.contains("sidebyside"));
    let events: Vec<Value> = log
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let regions = events
        .iter()
        .filter(|e| e["event"] == "region")
        .collect::<Vec<_>>();
    assert_eq!(regions.len(), doc.sources.len() * 2);
    for r in regions {
        assert!(
            r["prompt_ms"].is_number()
                && r["predicted_ms"].is_number()
                && r["predicted_n"].is_number()
        );
        assert!(
            r["image_ms"]
                .as_f64()
                .is_some_and(|ms| ms > 0. && ms <= r["prompt_ms"].as_f64().unwrap())
        );
    }
    Ok(())
}

#[test]
fn never_store_raw_server_data_or_user_paths() {
    let dir = tempfile::tempdir().unwrap();
    let read = Read::start(
        dir.path(),
        true,
        Power {
            battery: Some(true),
            ..Default::default()
        },
    );
    let (tx, rx) = std::sync::mpsc::channel();
    image_times(
        br#"{"msg":"SECRET page content","time":0}
{"msg":"slot encoding mtmd batch from idx = 5","time":100}
{"msg":"decoding image batch 1/1","time":2100}
"#
        .as_slice(),
        tx,
    );
    let response = json!({"prompt_n":15,"prompt_ms":48.0,"predicted_n":3,"predicted_ms":6.0,
        "text":"SECRET transcript","prompt":"SECRET filename.pdf","image":"data:image/png;base64,SECRET"});
    read.failed(
        false,
        Build::Vulkan,
        &anyhow::anyhow!(r"Permission denied C:\Users\SECRET\invoice.pdf"),
    );
    read.region(
        false,
        Build::Cpu,
        1,
        1,
        &response,
        rx.try_recv().ok().map(|(_, ms)| ms),
    );
    read.region(
        false,
        Build::Cpu,
        1,
        2,
        &json!({"prompt_ms":"SECRET"}),
        None,
    );
    read.served(false, Build::Cpu);
    read.finish(1, 2);
    let (summary, log) = snapshot(dir.path());
    for value in [&log, &summary] {
        assert!(
            !value.contains("SECRET")
                && !value.contains("invoice.pdf")
                && !value.contains("base64")
        );
    }
    assert!(log.contains("\"image_ms\":2.0") && log.contains("\"prompt_ms\":null"));
    assert!(
        summary.contains("Quick read, CPU, on battery") && summary.contains("Permission denied")
    );
    assert_eq!(safe_hardware(r"C:\Users\SECRET"), "Unknown hardware");
}

#[test]
fn rotation_keeps_complete_records() {
    let dir = tempfile::tempdir().unwrap();
    let long = "é".repeat(crate::diagnostics::LIMIT / 4);
    for i in 0..4 {
        record(dir.path(), json!({"event":"test","i":i,"value":long}));
    }
    let log = fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(log.len() <= crate::diagnostics::LIMIT);
    let rows = log
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.last().unwrap()["i"], 3);
}
