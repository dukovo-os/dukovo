// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frames an app of the measuring build tells (`dukui::measure`), and
//! the times of a row read from them.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dukui::measure::Frame;

/// What an app told so far.
#[derive(Debug, Default)]
struct Told {
    frames: Vec<Frame>,
    /// Why the reading ended before the app did.
    failed: Option<String>,
}

/// The socket one app tells its frames on, read by a thread of its own
/// until the app ends.
#[derive(Debug)]
pub struct Listener {
    path: PathBuf,
    told: Arc<Mutex<Told>>,
}

impl Listener {
    /// A socket for the app `name`, in the folder for files that do not
    /// stay.
    ///
    /// # Errors
    ///
    /// When it cannot be made.
    pub fn new(name: &str) -> Result<Listener, String> {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let file = format!("{name}-{}-{number}.frames", std::process::id());
        let path = std::env::temp_dir().join(file);
        let failed = |why: std::io::Error| format!("{}: {why}", path.display());
        let socket = UnixListener::bind(&path).map_err(failed)?;
        let told = Arc::new(Mutex::new(Told::default()));
        let kept = Arc::clone(&told);
        std::thread::Builder::new()
            .name("frames".into())
            .spawn(move || {
                if let Err(why) = read(&socket, &kept) {
                    lock(&kept).failed = Some(why);
                }
            })
            .map_err(failed)?;
        Ok(Listener { path, told })
    }

    /// The socket's path, for the app's `DUKUI_MEASURE`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Takes the frames told since the last time.
    ///
    /// # Errors
    ///
    /// When a line was no frame, or some were lost.
    pub fn take(&self) -> Result<Vec<Frame>, String> {
        let mut told = lock(&self.told);
        if let Some(why) = &told.failed {
            return Err(why.clone());
        }
        let frames = std::mem::take(&mut told.frames);
        let lost: u64 = frames.iter().map(|frame| frame.lost).sum();
        if lost > 0 { Err(format!("{lost} frames were not told")) } else { Ok(frames) }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The socket is in the folder that is emptied at the next start.
        let _ = std::fs::remove_file(&self.path);
    }
}

fn lock(told: &Mutex<Told>) -> MutexGuard<'_, Told> {
    told.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads the frames of the first program that connects, until it ends.
fn read(socket: &UnixListener, told: &Mutex<Told>) -> Result<(), String> {
    let (stream, _) = socket.accept().map_err(|why| why.to_string())?;
    for line in BufReader::new(stream).lines() {
        let line = line.map_err(|why| why.to_string())?;
        let frame = line.parse::<Frame>().map_err(|why| why.to_string())?;
        lock(told).frames.push(frame);
    }
    Ok(())
}

/// The spread of a time over a row's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spread {
    /// The time half the frames stayed within.
    pub median: Duration,
    /// The time 99 of 100 stayed within.
    pub p99: Duration,
    /// The longest.
    pub worst: Duration,
}

impl Spread {
    /// The spread of `times`, or none of none.
    pub fn of(mut times: Vec<Duration>) -> Option<Spread> {
        times.sort_unstable();
        let worst = *times.last()?;
        // The nearest rank: the smallest time that so many stayed within.
        let within = |percent: usize| times[(times.len() * percent).div_ceil(100).max(1) - 1];
        Some(Spread { median: within(50), p99: within(99), worst })
    }
}

/// What the frames of a row say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Times {
    /// How many frames were committed.
    pub frames: usize,
    /// How many of them answered an input.
    pub answers: usize,
    /// How many showed after the refresh they were drawn for.
    pub missed: usize,
    /// From an input to the commit of the frame that answers it.
    pub response: Option<Spread>,
    /// From an input to the frame on the screen.
    pub seen: Option<Spread>,
    /// From a window's new size to the commit at that size.
    pub resized: Option<Spread>,
    /// The UI thread's work for a frame.
    pub build: Option<Spread>,
    /// The render thread's, to the commit.
    pub draw: Option<Spread>,
    /// Between a frame on the screen and the one before it.
    pub beat: Option<Spread>,
}

impl Times {
    /// The times of `frames`, in the order they were told.
    pub fn of(frames: &[Frame]) -> Times {
        Times::of_runs(&[frames.to_vec()])
    }

    /// The times of several runs of frames with rests between them, which
    /// are no beat.
    pub fn of_runs(runs: &[Vec<Frame>]) -> Times {
        let frames: Vec<Frame> = runs.iter().flatten().copied().collect();
        let spread = |time: &dyn Fn(&Frame) -> Option<(u64, u64)>| {
            let times = frames.iter().filter_map(time);
            Spread::of(times.map(|(from, to)| nanoseconds(from, to)).collect())
        };
        let beats = runs.iter().flat_map(|run| {
            // Each window has a beat of its own.
            let mut last = BTreeMap::new();
            let shown =
                run.iter().filter_map(|frame| Some((frame.window, frame.record.presented?)));
            let beats = shown.filter_map(|(window, time)| {
                last.insert(window, time).map(|before| nanoseconds(before, time))
            });
            beats.collect::<Vec<_>>()
        });
        Times {
            frames: frames.len(),
            answers: frames.iter().filter(|frame| frame.record.input.is_some()).count(),
            missed: frames.iter().filter(|frame| frame.record.missed()).count(),
            response: spread(&|Frame { record, .. }| Some((record.input?, record.commit))),
            seen: spread(&|Frame { record, .. }| Some((record.input?, record.presented?))),
            resized: spread(&|Frame { record, .. }| Some((record.configured?, record.commit))),
            build: spread(&|Frame { record, .. }| record.build),
            draw: spread(&|Frame { record, .. }| Some((record.render, record.commit))),
            beat: Spread::of(beats.collect()),
        }
    }
}

fn nanoseconds(from: u64, to: u64) -> Duration {
    Duration::from_nanos(to.saturating_sub(from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::time::Instant;

    fn frame(number: u64) -> Frame {
        let mut frame = Frame { window: 1, ..Frame::default() };
        frame.record.number = number;
        frame
    }

    /// What `listener` was told, once it was told `count` frames.
    fn told(listener: &Listener, count: usize) -> Result<Vec<Frame>, String> {
        let until = Instant::now() + Duration::from_secs(30);
        let mut frames = Vec::new();
        while frames.len() < count && Instant::now() < until {
            frames.extend(listener.take()?);
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(frames)
    }

    #[test]
    fn an_apps_frames_are_taken_once_each() {
        let listener = Listener::new("one").unwrap();
        let mut app = UnixStream::connect(listener.path()).unwrap();
        writeln!(app, "{}\n{}", frame(1), frame(2)).unwrap();
        assert_eq!(told(&listener, 2), Ok(vec![frame(1), frame(2)]));
        writeln!(app, "{}", frame(3)).unwrap();
        assert_eq!(told(&listener, 1), Ok(vec![frame(3)]));
        let path = listener.path().to_owned();
        drop(listener);
        assert!(!path.exists());
    }

    #[test]
    fn lost_frames_and_a_wrong_line_are_errors() {
        let listener = Listener::new("two").unwrap();
        let mut app = UnixStream::connect(listener.path()).unwrap();
        writeln!(app, "{}", Frame { lost: 2, ..frame(1) }).unwrap();
        assert_eq!(told(&listener, 1).unwrap_err(), "2 frames were not told");
        writeln!(app, "picture").unwrap();
        assert!(told(&listener, 1).unwrap_err().starts_with("not a frame's line"));
    }

    #[test]
    fn a_spread_takes_the_nearest_rank() {
        let of = |count: u64| Spread::of((1..=count).rev().map(Duration::from_millis).collect());
        let ms = Duration::from_millis;
        assert_eq!(of(0), None);
        assert_eq!(of(1), Some(Spread { median: ms(1), p99: ms(1), worst: ms(1) }));
        assert_eq!(of(100), Some(Spread { median: ms(50), p99: ms(99), worst: ms(100) }));
        assert_eq!(of(200), Some(Spread { median: ms(100), p99: ms(198), worst: ms(200) }));
    }

    #[test]
    fn a_rows_times_are_read_from_its_frames() {
        let mut first = frame(1);
        first.record.input = Some(1_000);
        first.record.build = Some((1_100, 1_400));
        (first.record.render, first.record.commit) = (1_500, 2_000);
        (first.record.predicted, first.record.presented) = (3_000, Some(3_000));
        // One the render thread drew alone, which showed late.
        let mut second = frame(2);
        (second.record.render, second.record.commit) = (3_100, 3_200);
        (second.record.predicted, second.record.presented) = (4_000, Some(5_003_000));
        // One at a new size, which never showed.
        let mut third = frame(3);
        third.record.configured = Some(5_000);
        (third.record.render, third.record.commit, third.record.discarded) = (5_100, 5_900, true);

        let ns = |ns| Some(Duration::from_nanos(ns));
        let times = Times::of(&[first, second, third]);
        assert_eq!((times.frames, times.answers, times.missed), (3, 1, 1));
        assert_eq!(times.response.map(|spread| spread.worst), ns(1_000));
        assert_eq!(times.seen.map(|spread| spread.worst), ns(2_000));
        assert_eq!(times.resized.map(|spread| spread.worst), ns(900));
        assert_eq!(times.build.map(|spread| spread.worst), ns(300));
        assert_eq!(times.draw.map(|spread| spread.median), ns(500));
        assert_eq!(times.beat.map(|spread| spread.worst), ns(5_000_000));
        assert_eq!(Times::of(&[]), Times::default());
        // The rest between two runs is no beat.
        let apart = Times::of_runs(&[vec![first], vec![second]]);
        assert_eq!((apart.frames, apart.beat), (2, None));
    }

    #[test]
    fn two_windows_that_show_at_once_have_a_beat_each() {
        let shown = |window, time| {
            let mut frame = Frame { window, ..frame(1) };
            frame.record.presented = Some(time);
            frame
        };
        let frames = [shown(1, 100), shown(2, 100), shown(1, 300), shown(2, 500)];
        let beat = Times::of(&frames).beat.unwrap();
        assert_eq!(
            (beat.median, beat.worst),
            (Duration::from_nanos(200), Duration::from_nanos(400))
        );
    }
}
