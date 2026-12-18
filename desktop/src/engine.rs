use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::DynamicImage;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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

fn download(root: &Path, line: &str, progress: &dyn Fn(String)) -> Result<PathBuf> {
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
    progress(format!("Downloading {name}"));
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
            progress(format!("{name}  •  {} MB", (total + n) / 1_000_000))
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

fn install(root: &Path, platform: &str, progress: &dyn Fn(String)) -> Result<PathBuf> {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let target = format!("{platform}-{arch}.");
    let line = include_str!("../releases.tsv")
        .lines()
        .find(|l| l.contains(&target))
        .context("No bundled runtime for this platform")?;
    let dir = root.join(line.split_once('\t').unwrap().0);
    if let Some(exe) = executable(&dir) {
        return Ok(exe);
    }
    let archive = download(root, line, progress)?;
    let file = fs::File::open(&archive)?;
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

#[derive(Clone)]
pub struct Engines {
    pub layout: PathBuf,
    servers: Vec<PathBuf>,
    models: Vec<PathBuf>,
}
impl Engines {
    pub fn setup(root: &Path, progress: &dyn Fn(String)) -> Result<Self> {
        fs::create_dir_all(root)?;
        let servers = if let Some(path) = std::env::var_os("SCAN_EDITOR_LLAMA") {
            vec![path.into()]
        } else if cfg!(windows) {
            vec![
                install(root, "win-vulkan", progress)?,
                install(root, "win-cpu", progress)?,
            ]
        } else {
            vec![install(
                root,
                if cfg!(target_os = "macos") {
                    "macos"
                } else {
                    "ubuntu"
                },
                progress,
            )?]
        };
        let models = include_str!("../models.tsv")
            .lines()
            .map(|line| download(root, line, progress))
            .collect::<Result<_>>()?;
        if !root.join("installed").exists() {
            fs::write(root.join("installed"), b"")?
        }
        let layout = root.join("layout-v4");
        fs::create_dir_all(&layout)?;
        for line in include_str!("../layout.tsv").lines() {
            download(&layout, line, progress)?;
        }
        if !layout.join("installed").exists() {
            fs::write(layout.join("installed"), b"")?
        }
        Ok(Self {
            servers,
            models,
            layout,
        })
    }

    pub fn read(
        &self,
        checker: bool,
        pages: &[(crate::layout::Region, DynamicImage)],
        progress: &dyn Fn(String),
    ) -> Result<Vec<String>> {
        let (model, proj, prompt, name) = if checker {
            (2, 3, "Text Recognition:", "GLM")
        } else {
            (1, 0, "OCR:", "Paddle")
        };
        let mut errors = vec![];
        for path in &self.servers {
            progress(format!("Starting {name}…"));
            let run = || -> Result<Vec<_>> {
                let start = || Server::start(path, &self.models[model], &self.models[proj]);
                let mut server = start()?;
                pages
                    .iter()
                    .enumerate()
                    .map(|(i, (region, image))| {
                        progress(format!(
                            "{name}  •  Region {} of {} ({})",
                            i + 1,
                            pages.len(),
                            region.kind
                        ));
                        let instruction = match region.kind.as_str() {
                            "table" => "Table Recognition:",
                            "display_formula" | "inline_formula" => "Formula Recognition:",
                            _ => prompt,
                        };
                        let short = checker && region.kind != "page" && region.kind != "table";
                        match server.ask(image, instruction, short) {
                            Ok(answer) => Ok(answer),
                            Err(e)
                                if checker
                                    && e.downcast_ref::<ureq::Error>().is_some_and(|e| {
                                        matches!(e, ureq::Error::StatusCode(500))
                                    }) =>
                            {
                                // A failed multimodal slot can poison subsequent reads.
                                // Release the process before retrying this crop on a clean slot.
                                server.stop();
                                server = start()?;
                                server.ask(image, instruction, short)
                            }
                            Err(e) => Err(e),
                        }
                    })
                    .collect()
            };
            match run() {
                Ok(p) => return Ok(p),
                Err(e) => errors.push(format!("{}: {e:#}", path.display())),
            }
        }
        bail!("{}", errors.join("\n"))
    }
}

struct Server {
    child: Child,
    url: String,
    key: String,
    client: ureq::Agent,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop()
    }
}
impl Server {
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Server {
    fn start(path: &Path, model: &Path, proj: &Path) -> Result<Self> {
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
        let child = cmd
            .args([
                "--offline",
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
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut s = Self {
            child,
            url: format!("http://127.0.0.1:{port}"),
            key,
            client: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .build()
                .into(),
        };
        loop {
            if let Some(code) = s.child.try_wait()? {
                bail!("llama-server exited ({code})")
            }
            if s.client.get(format!("{}/health", s.url)).call().is_ok() {
                return Ok(s);
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    fn ask(&self, im: &DynamicImage, prompt: &str, short: bool) -> Result<String> {
        let mut png = Cursor::new(Vec::new());
        im.write_to(&mut png, image::ImageFormat::Png)?;
        let url = format!(
            "data:image/png;base64,{}",
            STANDARD.encode(png.into_inner())
        );
        let body = json!({"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":url}},{"type":"text","text":prompt}]}],"temperature":0,"cache_prompt":false,"max_tokens":if short {1024} else {4096}});
        let result: Value = self
            .client
            .post(format!("{}/v1/chat/completions", self.url))
            .header("Authorization", format!("Bearer {}", self.key))
            .send_json(body)?
            .body_mut()
            .read_json()?;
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
