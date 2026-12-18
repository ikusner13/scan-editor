use std::{path::Path, time::Instant};

#[derive(Clone, Debug)]
pub struct Setup {
    pub total: [u64; 4],
    pub done: [u64; 4],
    pub step: usize,
    pub file: String,
    pub started: Instant,
    pub initial: u64,
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            total: [0; 4],
            done: [0; 4],
            step: 0,
            file: String::new(),
            started: Instant::now(),
            initial: 0,
        }
    }
}
pub fn size(name: &str) -> u64 {
    include_str!("../sizes.tsv")
        .lines()
        .find_map(|l| {
            let (n, f) = l.split_once('\t')?;
            (f == name).then(|| n.parse().unwrap())
        })
        .expect("pin each download size")
}
pub fn releases() -> Vec<&'static str> {
    if std::env::var_os("SCAN_EDITOR_LLAMA").is_some() {
        return vec![];
    }
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let os = if cfg!(windows) {
        "win-"
    } else if cfg!(target_os = "macos") {
        "macos-"
    } else {
        "ubuntu-"
    };
    include_str!("../releases.tsv")
        .lines()
        .filter(|l| l.contains(&format!("bin-{os}")) && l.contains(&format!("-{arch}.")))
        .collect()
}
pub fn plan(root: &Path) -> Vec<(usize, &'static str, std::path::PathBuf)> {
    let files = releases()
        .into_iter()
        .map(|l| (0, l))
        .chain(include_str!("../layout.tsv").lines().map(|l| (1, l)))
        .chain(
            include_str!("../models.tsv")
                .lines()
                .enumerate()
                .map(|(n, l)| (2 + n / 2, l)),
        );
    files
        .map(|(i, l)| {
            (
                i,
                l,
                match i {
                    1 => root.join("layout-v4"),
                    2 => root.join("paddle-q8"),
                    _ => root.into(),
                },
            )
        })
        .collect()
}
impl Setup {
    pub fn new(root: &Path) -> Self {
        let mut s = Self::default();
        for (i, line, dir) in plan(root) {
            let name = line.rsplit('/').next().unwrap();
            let bytes = size(name);
            s.total[i] += bytes;
            if dir.join(name).is_file() {
                s.done[i] += bytes;
                s.initial += bytes;
            }
        }
        s
    }
    pub fn summary(&self) -> (String, f32) {
        let done = self.done.iter().sum::<u64>();
        let total = self.total.iter().sum::<u64>().max(1);
        let ratio = done as f32 / total as f32;
        let seconds = self.started.elapsed().as_secs_f64();
        let mut msg = format!(
            "{:.2} GB of {:.2} GB   ·   {}%",
            done as f64 / 1e9,
            total as f64 / 1e9,
            (ratio * 100.) as u32
        );
        if done > self.initial && seconds > 2. && done < total {
            let left =
                ((total - done) as f64 * seconds / (done - self.initial) as f64).ceil() as u64;
            msg.push_str(&if left >= 60 {
                format!("   ·   About {} min left", left.div_ceil(60))
            } else {
                format!("   ·   About {left} sec left")
            })
        }
        (msg, ratio)
    }
}

#[test]
fn every_download_has_a_size_and_partial_files_do_not_count() {
    for line in include_str!("../models.tsv")
        .lines()
        .chain(include_str!("../releases.tsv").lines())
        .chain(include_str!("../layout.tsv").lines())
    {
        assert!(size(line.rsplit('/').next().unwrap()) > 0);
    }
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("download.tmp"), b"partial").unwrap();
    let p = Setup::new(temp.path());
    assert_eq!(p.initial, 0);
    assert_eq!(p.summary().1, 0.);
}

#[test]
fn updated_reader_has_its_own_offline_marker() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("layout-v4")).unwrap();
    for dir in [root.to_owned(), root.join("layout-v4")] {
        std::fs::write(dir.join("installed"), b"").unwrap();
    }
    for (step, _, dir) in plan(root) {
        assert_eq!(dir.join("installed").exists(), step != 2);
    }
}
