use crate::setup::{self, Setup};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::DynamicImage;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    fs,
    io::{Cursor, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use uuid::Uuid;

fn download(root: &Path, line: &str, progress: &dyn Fn(u64)) -> Result<PathBuf> {
    let (hash, url) = line.split_once('\t').unwrap();
    let name = url.rsplit('/').next().unwrap();
    let dest = root.join(name);
    if dest.exists() {
        return Ok(dest);
    }
    ensure!(
        !root.join("installed").exists(),
        "Missing local file {name}. Restore the file from backup to keep working offline."
    );
    progress(0);
    let mut response = ureq::get(url).call()?;
    let mut reader = response.body_mut().as_reader();
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    let mut sha = Sha256::new();
    let mut buffer = vec![0; 65536];
    let mut total = 0;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        tmp.write_all(&buffer[..n])?;
        sha.update(&buffer[..n]);
        if (total + n) / 1_000_000 > total / 1_000_000 {
            progress((total + n) as u64)
        }
        total += n;
    }
    ensure!(
        format!("{:x}", sha.finalize()) == hash,
        "Checksum failed for {name}"
    );
    tmp.persist(&dest)?;
    Ok(dest)
}

fn executable(dir: &Path) -> Option<PathBuf> {
    let exe = format!("llama-server{}", std::env::consts::EXE_SUFFIX);
    let file = dir.join(&exe);
    if file.is_file() {
        return Some(file);
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path().join(&exe))
        .find(|p| p.is_file())
}

fn install(root: &Path, line: &str, archive: &Path) -> Result<PathBuf> {
    let dir = root.join(line.split_once('\t').unwrap().0);
    if let Some(exe) = executable(&dir) {
        return Ok(exe);
    }

    let file = fs::File::open(archive)?;
    let tmp = tempfile::tempdir_in(root)?;
    if cfg!(windows) {
        zip::ZipArchive::new(file)?.extract(tmp.path())?
    } else {
        tar::Archive::new(flate2::read::GzDecoder::new(file)).unpack(tmp.path())?
    }
    ensure!(
        executable(tmp.path()).is_some(),
        "llama-server missing from archive"
    );
    fs::rename(tmp.path(), &dir)?;
    executable(&dir).context("Could not install llama-server")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Build {
    Vulkan,
    Cpu,
    Default,
}
impl Build {
    fn for_release(name: &str) -> Self {
        if name.contains("-win-vulkan-") {
            Self::Vulkan
        } else if name.contains("-win-cpu-") {
            Self::Cpu
        } else {
            Self::Default
        }
    }
    fn log(self, reader: &str, status: &str) {
        let build = match self {
            Self::Vulkan => "vulkan",
            Self::Cpu => "cpu",
            Self::Default => return,
        };
        crate::diagnostics::log(&format!("Read {reader} build={build} {status}"));
    }
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Vulkan => &["--device", "Vulkan0", "-ngl", "all"],
            Self::Cpu => &["--device", "none"],
            Self::Default => &[],
        }
    }
}

#[derive(Clone)]
pub struct Engines {
    pub layout: PathBuf,
    pub cancel: Arc<AtomicBool>,
    pub quick_read: bool,
    servers: Vec<(Build, PathBuf)>,
    models: Vec<PathBuf>,
}
pub fn instruction(kind: &str, checker: bool) -> &'static str {
    match kind {
        "table" => "Table Recognition:",
        "display_formula" | "inline_formula" => "Formula Recognition:",
        _ if checker => "Text Recognition:",
        _ => "OCR:",
    }
}
impl Engines {
    pub fn setup(root: &Path, progress: &dyn Fn(Setup)) -> Result<Self> {
        let layout = root.join("layout-v4");
        let paddle = root.join("paddle-q8");
        fs::create_dir_all(&layout)?;
        fs::create_dir_all(&paddle)?;
        let mut status = Setup::new(root);
        let mut servers = std::env::var_os("SCAN_EDITOR_LLAMA")
            .map(|path| (Build::Default, PathBuf::from(path)))
            .into_iter()
            .collect::<Vec<_>>();
        let mut models = vec![];
        let mut verify = vec![];
        for (step, line, dir) in setup::plan(root) {
            let name = line.rsplit('/').next().unwrap();
            status.step = step;
            status.file = name.into();
            let base = status.done[step];
            let existed = dir.join(name).exists();
            let file = download(&dir, line, &|bytes| {
                let mut update = status.clone();
                update.done[step] = base + bytes.min(setup::size(name));
                progress(update);
            })?;
            if !existed {
                status.done[step] += setup::size(name);
            }
            progress(status.clone());
            if !dir.join("installed").exists() {
                verify.push((line, file.clone()));
            }
            match step {
                0 => servers.push((Build::for_release(name), install(root, line, &file)?)),
                1 => (),
                _ => models.push(file),
            }
        }
        status.step = 4;
        for (line, file) in verify {
            status.file = file.file_name().unwrap().to_string_lossy().into();
            progress(status.clone());
            let mut hash = Sha256::new();
            std::io::copy(&mut fs::File::open(&file)?, &mut hash)?;
            if format!("{:x}", hash.finalize()) != line.split_once('\t').unwrap().0 {
                fs::remove_file(file)?;
                bail!("Checksum failed for {}", status.file)
            }
        }
        for dir in [root, &layout, &paddle] {
            if !dir.join("installed").exists() {
                fs::write(dir.join("installed"), b"")?
            }
        }
        servers.sort_by_key(|(build, _)| *build != Build::Vulkan);
        Ok(Self {
            quick_read: true,
            servers,
            models,
            layout,
            cancel: Default::default(),
        })
    }

    pub fn steps(&self) -> usize {
        if self.quick_read { 2 } else { 3 }
    }

    pub fn read(
        &self,
        checker: bool,
        read: Option<&crate::telemetry::Read>,
        pages: &[(crate::layout::Region, DynamicImage)],
        progress: &dyn Fn(crate::state::Progress),
    ) -> Result<Vec<String>> {
        let (model, proj, name) = if checker {
            (
                2,
                3,
                "Step 3 of 3 · Double-checking with a second reader".into(),
            )
        } else {
            (
                1,
                0,
                format!("Step 2 of {} · Reading the text", self.steps()),
            )
        };
        let reader = if checker { "checker" } else { "primary" };
        let mut errors = vec![];
        for (build, path) in &self.servers {
            ensure!(!self.cancel.load(Ordering::Relaxed), "Cancelled");
            progress(crate::state::Progress::new(
                "Getting ready to read",
                name.clone(),
                None,
            ));
            build.log(reader, "starting");
            let run = || -> Result<Vec<_>> {
                let start = || {
                    Server::start(
                        path,
                        *build,
                        &self.models[model],
                        &self.models[proj],
                        self.cancel.clone(),
                    )
                };
                let mut server = start()?;
                pages
                    .iter()
                    .enumerate()
                    .map(|(i, (region, image))| {
                        ensure!(!self.cancel.load(Ordering::Relaxed), "Cancelled");
                        progress(crate::state::Progress::new(
                            "Reading your scan",
                            format!(
                                "{name} · page {} of {}",
                                region.page + 1,
                                pages.last().unwrap().0.page + 1
                            ),
                            Some((i + 1, pages.len())),
                        ));
                        let instruction = instruction(&region.kind, checker);
                        let short = checker && region.kind != "page" && region.kind != "table";
                        let ask = |server: &mut Server| {
                            server.ask(image, instruction, short, |timings, image_ms| {
                                if let Some(read) = read {
                                    read.region(
                                        checker,
                                        *build,
                                        region.page + 1,
                                        i + 1,
                                        timings,
                                        image_ms,
                                    );
                                }
                            })
                        };
                        match ask(&mut server) {
                            Ok(answer) => Ok(answer),
                            Err(e)
                                if checker
                                    && !(*build == Build::Vulkan && i == 0)
                                    && e.downcast_ref::<ureq::Error>().is_some_and(|e| {
                                        matches!(e, ureq::Error::StatusCode(500))
                                    }) =>
                            {
                                // A failed multimodal slot can poison subsequent reads.
                                // Release the process before retrying this crop on a clean slot.
                                if let Some(read) = read {
                                    read.failed(checker, *build, &e);
                                }
                                server.stop();
                                server = start()?;
                                ask(&mut server)
                            }
                            Err(e) => Err(e),
                        }
                    })
                    .collect()
            };
            match run() {
                Ok(p) => {
                    if let Some(read) = read {
                        read.served(checker, *build);
                    }
                    build.log(reader, "completed");
                    return Ok(p);
                }
                Err(e) => {
                    if let Some(read) = read
                        && !self.cancel.load(Ordering::Relaxed)
                    {
                        read.failed(checker, *build, &e);
                    }
                    errors.push(format!("{}: {e:#}", path.display()));
                }
            }
        }
        bail!("{}", errors.join("\n"))
    }
}

struct Server {
    child: Arc<std::sync::Mutex<Child>>,
    url: String,
    key: String,
    client: ureq::Agent,
    requests: usize,
    image: std::sync::mpsc::Receiver<(usize, f64)>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop()
    }
}
impl Server {
    fn stop(&mut self) {
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}
impl Server {
    fn start(
        path: &Path,
        build: Build,
        model: &Path,
        proj: &Path,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self> {
        let port = TcpListener::bind("127.0.0.1:0")?
            .local_addr()?
            .port()
            .to_string();
        let key = Uuid::new_v4().to_string();
        let mut cmd = Command::new(path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .env_remove("LLAMA_ARG_LOG_FILE")
            .args(build.args())
            .args([
                "--offline",
                "--log-jsonl",
                "--log-timestamps",
                "-lv",
                "4",
                "-np",
                "1",
                "-c",
                "8192",
                "--no-webui",
                "--host",
                "127.0.0.1",
                "--port",
                &port,
                "--api-key",
                &key,
                "-m",
            ])
            .arg(model)
            .arg("--mmproj")
            .arg(proj)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = child.stdout.take().unwrap();
        let (tx, image) = std::sync::mpsc::channel();
        thread::spawn(move || crate::telemetry::image_times(stdout, tx));
        let child = Arc::new(std::sync::Mutex::new(child));
        let weak = Arc::downgrade(&child);
        thread::spawn(move || {
            while weak.strong_count() > 0 {
                if cancel.load(Ordering::Relaxed) {
                    if let Some(child) = weak.upgrade() {
                        let _ = child.lock().unwrap().kill();
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(100))
            }
        });
        let s = Self {
            requests: 0,
            image,
            child,
            url: format!("http://127.0.0.1:{port}"),
            key,
            client: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(600)))
                .build()
                .into(),
        };
        loop {
            if let Some(code) = s.child.lock().unwrap().try_wait()? {
                bail!("llama-server exited ({code})")
            }
            if s.client.get(format!("{}/health", s.url)).call().is_ok() {
                return Ok(s);
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    fn ask(
        &mut self,
        im: &DynamicImage,
        prompt: &str,
        short: bool,
        record: impl FnOnce(&Value, Option<f64>),
    ) -> Result<String> {
        let mut png = Cursor::new(Vec::new());
        im.write_to(&mut png, image::ImageFormat::Png)?;
        let url = format!(
            "data:image/png;base64,{}",
            STANDARD.encode(png.into_inner())
        );
        let body = json!({"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":url}},{"type":"text","text":prompt}]}],"temperature":0,"cache_prompt":false,"max_tokens":if short {1024} else {4096}});
        self.requests += 1;
        let result: Value = self
            .client
            .post(format!("{}/v1/chat/completions", self.url))
            .header("Authorization", format!("Bearer {}", self.key))
            .send_json(body)?
            .body_mut()
            .read_json()?;
        // One image per request. A late trace must not be charged to the next crop.
        let image_ms = self
            .image
            .try_iter()
            .find_map(|(i, ms)| (i == self.requests).then_some(ms));
        record(&result["timings"], image_ms);
        let choice = &result["choices"][0];
        if short && choice["finish_reason"] == "length" {
            // A looping checker is no evidence of agreement. Flag the whole crop.
            return Ok(String::new());
        }
        ensure!(
            choice["finish_reason"] != "length",
            "OCR response truncated"
        );
        Ok(choice["message"]["content"]
            .as_str()
            .context("Missing OCR response")?
            .to_owned())
    }
}

#[test]
fn completed_setup_stays_offline_if_a_file_disappears() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("installed"), b"").unwrap();
    let missing = download(
        dir.path(),
        include_str!("../models.tsv").lines().next().unwrap(),
        &|_| panic!("unexpected download"),
    );
    assert!(
        missing
            .unwrap_err()
            .to_string()
            .contains("Missing local file")
    );
}
