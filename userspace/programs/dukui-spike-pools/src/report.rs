//! Results as lines of `SPIKE {json}`, one object for each result, so the
//! lab's console log and a person's terminal hold the same thing and a
//! script can pick them out with `grep '^SPIKE '`.

use std::fmt::Write as _;
use std::time::Duration;

use crate::os;

/// One result: a JSON object built field by field, printed by
/// [`Row::emit`].
pub struct Row {
    text: String,
}

impl Row {
    /// A result of the row `row` (`class-change`, `frame` and so on).
    pub fn new(row: &str) -> Row {
        let mut text = String::from("{\"spike\":\"pools\",\"row\":");
        quote(&mut text, row);
        Row { text }
    }

    /// Adds a text field.
    pub fn text(mut self, key: &str, value: &str) -> Row {
        self.key(key);
        quote(&mut self.text, value);
        self
    }

    /// Adds a whole number.
    pub fn int(mut self, key: &str, value: impl Into<i128>) -> Row {
        self.key(key);
        let _ = write!(self.text, "{}", value.into());
        self
    }

    /// Adds a number with one decimal, as microseconds are shown.
    pub fn real(mut self, key: &str, value: f64) -> Row {
        self.key(key);
        if value.is_finite() {
            let _ = write!(self.text, "{value:.1}");
        } else {
            self.text.push_str("null");
        }
        self
    }

    /// Adds `true` or `false`.
    pub fn yes(mut self, key: &str, value: bool) -> Row {
        self.key(key);
        self.text.push_str(if value { "true" } else { "false" });
        self
    }

    /// Adds the median, 99th percentile and largest of `samples`, in
    /// microseconds, as `<prefix>_median_us` and so on.
    pub fn micros(self, prefix: &str, samples: &mut [Duration]) -> Row {
        let summary = Summary::of(samples);
        self.real(&format!("{prefix}_median_us"), micros(summary.median))
            .real(&format!("{prefix}_p99_us"), micros(summary.p99))
            .real(&format!("{prefix}_max_us"), micros(summary.max))
            .int(&format!("{prefix}_count"), samples.len() as i128)
    }

    /// Adds the median and 99th percentile of `samples` in nanoseconds.
    pub fn nanos(self, prefix: &str, samples: &mut [Duration]) -> Row {
        let summary = Summary::of(samples);
        self.int(&format!("{prefix}_median_ns"), summary.median.as_nanos() as i128)
            .int(&format!("{prefix}_p99_ns"), summary.p99.as_nanos() as i128)
    }

    /// Prints the line.
    pub fn emit(mut self) {
        self.text.push('}');
        println!("SPIKE {}", self.text);
    }

    fn key(&mut self, key: &str) {
        self.text.push(',');
        quote(&mut self.text, key);
        self.text.push(':');
    }
}

/// The median, 99th percentile and largest of a set of times.
pub struct Summary {
    pub median: Duration,
    pub p99: Duration,
    pub max: Duration,
}

impl Summary {
    /// Sorts `samples` and reads them; all zero for none.
    pub fn of(samples: &mut [Duration]) -> Summary {
        samples.sort_unstable();
        let at = |fraction: f64| {
            let last = samples.len().saturating_sub(1);
            // Rounded to the nearest sample, as the speed gate reads a
            // percentile from a few hundred frames.
            samples.get((last as f64 * fraction).round() as usize).copied().unwrap_or_default()
        };
        Summary { median: at(0.5), p99: at(0.99), max: at(1.0) }
    }
}

/// `duration` in microseconds, with its fraction.
pub fn micros(duration: Duration) -> f64 {
    duration.as_nanos() as f64 / 1000.0
}

/// The first line of every run: the machine, the user and the limits the
/// other rows depend on.
pub fn machine() {
    let cpus = std::thread::available_parallelism().map_or(0, |n| n.get());
    let mask = os::affinity(0).map(|cpus| cpus.len()).unwrap_or(0);
    let (nice_soft, nice_hard) = os::limit(os::Limit::Nice).unwrap_or((0, 0));
    let (rtprio_soft, _) = os::limit(os::Limit::RealTimePriority).unwrap_or((0, 0));
    Row::new("machine")
        .text("os", std::env::consts::OS)
        .text("cpu", &os::cpu_model())
        .int("available_parallelism", cpus as i128)
        .int("affinity_cpus", mask as i128)
        .int("euid", os::effective_user())
        .int("rlimit_nice", clamp_limit(nice_soft))
        .int("rlimit_nice_hard", clamp_limit(nice_hard))
        .int("rlimit_rtprio", clamp_limit(rtprio_soft))
        .int("nice", os::nice().unwrap_or(i32::MIN))
        .emit();
}

/// A limit as JSON shows it: no limit (`u64::MAX`) as -1.
fn clamp_limit(limit: u64) -> i128 {
    if limit == u64::MAX { -1 } else { i128::from(limit) }
}

/// Writes `value` as a JSON string.
fn quote(out: &mut String, value: &str) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
