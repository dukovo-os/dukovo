//! DukUI's renderer spike (design section 45.1, row S): draws section
//! 45.1's scenes with each candidate renderer and prints one `SPIKE` line
//! of JSON for each result, for ADRs 1051 and 1079.
//!
//! ```text
//! dukui-spike-render [all|<scene>...] [--quick] [--font PATH] [--samples DIR]
//! ```
//!
//! Scenes: copy, text-window, scroll-1080, scroll-4k, redraw-4k,
//! resize-4k, page-push-4k, glyphs-4k, simd-levels, memory-10-windows,
//! color-glyphs, samples; and, outside `all`, snapshots (pictures of each
//! backend's Mail and text windows). Text samples go to `--samples`
//! (default: the project's spikes/text-samples folder); pictures go to
//! `render/snapshots` beside it.
//! The lab runs it on the office desktop (OptiPlex 2); the first line says
//! which machine and SIMD level a run had, and the last is `SPIKE done`.

mod backends;
mod copy;
mod font;
mod own_f16;
mod runs;
mod samples;
mod scene;

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use font::Font;

/// The scenes `all` runs, in order.
const SCENES: &[&str] = &[
    "copy",
    "text-window",
    "scroll-1080",
    "scroll-4k",
    "redraw-4k",
    "resize-4k",
    "page-push-4k",
    "glyphs-4k",
    "simd-levels",
    "memory-10-windows",
    "color-glyphs",
    "samples",
];

/// How long a measurement may take, and how many runs it needs.
#[derive(Clone, Copy)]
pub struct Budget {
    pub warmup: usize,
    pub time: Duration,
    pub least: usize,
    pub most: usize,
}

/// The times of a measurement's runs.
pub struct Stats {
    pub median: f64,
    pub p99: f64,
    pub min: f64,
    pub max: f64,
    pub n: usize,
}

impl Stats {
    pub fn of(mut ms: Vec<f64>) -> Stats {
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        let at = |q: f64| ms[((n as f64 - 1.0) * q).round() as usize];
        Stats { median: at(0.5), p99: at(0.99), min: ms[0], max: ms[n - 1], n }
    }
}

impl Budget {
    /// Runs `work` until the budget's time is spent, after its warm-up,
    /// and gives each run's milliseconds.
    pub fn measure(&self, mut work: impl FnMut()) -> Stats {
        for _ in 0..self.warmup {
            work();
        }
        let start = Instant::now();
        let mut ms = Vec::new();
        while ms.len() < self.least || (start.elapsed() < self.time && ms.len() < self.most) {
            let run = Instant::now();
            work();
            ms.push(run.elapsed().as_secs_f64() * 1e3);
        }
        Stats::of(ms)
    }
}

/// One `SPIKE` line of JSON, built a field at a time.
pub struct Line(String);

impl Line {
    pub fn new(scene: &str) -> Line {
        let mut line = Line(String::from("{\"spike\":\"render\""));
        line = line.text("scene", scene);
        line
    }

    pub fn text(mut self, key: &str, value: &str) -> Line {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = write!(self.0, ",\"{key}\":\"{escaped}\"");
        self
    }

    pub fn number(mut self, key: &str, value: f64) -> Line {
        if value.is_finite() {
            let _ = write!(self.0, ",\"{key}\":{}", (value * 1000.0).round() / 1000.0);
        } else {
            let _ = write!(self.0, ",\"{key}\":null");
        }
        self
    }

    pub fn whole(mut self, key: &str, value: u64) -> Line {
        let _ = write!(self.0, ",\"{key}\":{value}");
        self
    }

    pub fn flag(mut self, key: &str, value: bool) -> Line {
        let _ = write!(self.0, ",\"{key}\":{value}");
        self
    }

    pub fn stats(self, stats: &Stats) -> Line {
        self.number("median_ms", stats.median)
            .number("p99_ms", stats.p99)
            .number("min_ms", stats.min)
            .number("max_ms", stats.max)
            .whole("n", stats.n as u64)
    }

    pub fn print(self) {
        println!("SPIKE {}}}", self.0);
    }
}

/// What the run is told.
pub struct Run {
    pub font: Arc<Font>,
    pub budget: Budget,
    pub quick: bool,
    pub samples: PathBuf,
}

fn main() {
    let mut scenes = Vec::new();
    let mut quick = false;
    let mut font_path = None;
    let mut samples = PathBuf::from("/mnt/project-files/plan/dukui/spikes/text-samples");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => quick = true,
            "--font" => font_path = args.next().map(PathBuf::from),
            "--samples" => samples = args.next().map(PathBuf::from).unwrap_or(samples),
            "all" => scenes.extend(SCENES.iter().map(|s| s.to_string())),
            scene if SCENES.contains(&scene) || scene == "snapshots" => scenes.push(scene.to_string()),
            other => {
                eprintln!("dukui-spike-render: no scene {other}; the scenes are all, {}", SCENES.join(", "));
                std::process::exit(2);
            }
        }
    }
    if scenes.is_empty() {
        scenes.extend(SCENES.iter().map(|s| s.to_string()));
    }
    let font = match load_font(font_path) {
        Ok(font) => Arc::new(font),
        Err(error) => {
            eprintln!("dukui-spike-render: {error}");
            std::process::exit(1);
        }
    };
    let budget = if quick {
        Budget { warmup: 1, time: Duration::from_millis(400), least: 3, most: 60 }
    } else {
        Budget { warmup: 2, time: Duration::from_millis(2500), least: 8, most: 400 }
    };
    machine_line();
    let run = Run { font, budget, quick, samples };
    for scene in &scenes {
        let start = Instant::now();
        runs::run(scene, &run);
        eprintln!("dukui-spike-render: {scene} took {:.1} s", start.elapsed().as_secs_f64());
    }
    println!("SPIKE done");
}

/// The font: the one named, else the system's Noto Sans on Radix, else
/// the copy the spike fetched on the build machine.
fn load_font(path: Option<PathBuf>) -> Result<Font, String> {
    let path = match path {
        Some(path) => path,
        None if cfg!(target_os = "radix") => first_ttf("/system/resources/fonts/noto-sans")?,
        None => PathBuf::from("/home/user/spikes/fonts/NotoSans-Regular.ttf"),
    };
    let bytes = std::fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Font::load(bytes)
}

pub fn first_ttf(folder: &str) -> Result<PathBuf, String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|error| format!("cannot list {folder}: {error}"))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "ttf"))
        .collect();
    found.sort();
    let regular = found.iter().find(|p| p.to_string_lossy().contains("Regular")).cloned();
    regular.or_else(|| found.first().cloned()).ok_or_else(|| format!("no .ttf in {folder}"))
}

/// The machine: its processor's name, its CPUs and the SIMD level
/// fearless_simd picks there.
fn machine_line() {
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let level = format!("{:?}", fearless_simd::Level::new());
    let level = level.split('(').next().unwrap_or("").to_string();
    Line(String::from("{\"spike\":\"render\""))
        .text("machine", &processor_name())
        .whole("cpus", cpus as u64)
        .text("simd_level", &level)
        .text("os", std::env::consts::OS)
        .print();
}

/// The processor's brand string, from CPUID leaves 0x80000002 to 4.
fn processor_name() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        let mut bytes = Vec::with_capacity(48);
        for leaf in 0x8000_0002u32..=0x8000_0004 {
            let r = std::arch::x86_64::__cpuid(leaf);
            for word in [r.eax, r.ebx, r.ecx, r.edx] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        String::from_utf8_lossy(&bytes).trim_matches(char::from(0)).trim().to_string()
    }
    #[cfg(not(target_arch = "x86_64"))]
    String::from("unknown")
}
