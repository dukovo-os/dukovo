// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a list of 12-megapixel photos (`speed-pictures`): what a
//! scroll through it looks like while DukUI reads and decodes them.
//!
//! The list is scrolled down once, in stretches, so that each stretch comes
//! to photos that were never decoded. After each the fingers rest, then
//! lift, so that the list stops where it is.

use std::path::PathBuf;
use std::time::Duration;

use dukui::measure::Frame;
use dukui_speed::PICTURES;
use dukui_speed::photos::{self, Format};

use super::{Play, Row, Way};
use crate::cost;
use crate::frames::Times;
use crate::machine;
use crate::report::{Amount, Report};
use crate::stage::{Place, Program, Stage};

const PROGRAM: Program = Program { file: "speed-pictures", app_id: PICTURES };

/// How many photos the list has.
const PHOTOS: usize = 60;

/// How far two fingers scroll in a step, in logical pixels, and how far
/// apart the steps are: a touchpad's rate.
const FINGERS: f64 = 24.0;
const EVERY: Duration = Duration::from_nanos(16_666_667);

/// The stretches, and the steps of each: together they stay short of the
/// list's end.
const STRETCHES: u32 = 10;
const STEPS: u32 = 40;

/// How long the fingers rest before they lift: longer than the moves that
/// give a lift its speed are kept, so that the list does not coast.
const HOLD: Duration = Duration::from_millis(200);

/// How long after a lift the pictures on the screen have to arrive.
const ARRIVE: Duration = Duration::from_secs(3);

/// The steps from one reading of the app's memory to the next.
const MEMORY_EVERY: u32 = 4;

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "pictures",
        about: "two fingers scroll a list of 12-megapixel JPEG photos",
        play: Play::Own { ways: &[Way::Timed], measure: jpeg },
    },
    Row {
        name: "pictures_other",
        about: "the same with PNG and WebP photos",
        play: Play::Own { ways: &[Way::Timed], measure: png_and_webp },
    },
];

fn jpeg(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    scroll(stage, Format::Jpeg, report)
}

fn png_and_webp(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    scroll(stage, Format::PngAndWebp, report)
}

/// The photos of a row, in a folder for files that do not stay, removed
/// when this is dropped.
struct Photos(PathBuf);

impl Photos {
    fn make(format: Format) -> Result<Photos, String> {
        let name = format!("dukui-speed-photos-{}-{format:?}", std::process::id());
        let folder = Photos(std::env::temp_dir().join(name));
        photos::make(&folder.0, format, PHOTOS, photos::SIZE)?;
        Ok(folder)
    }
}

impl Drop for Photos {
    fn drop(&mut self) {
        // The folder for files that do not stay is emptied at the next
        // start anyway.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scroll(stage: &mut Stage, format: Format, report: &mut Report) -> Result<(), String> {
    let photos = Photos::make(format)?;
    let window = stage.open(PROGRAM, &[&format!("--in={}", photos.0.display())])?;
    let area = stage.area(window)?;
    let middle = Place {
        x: (area.corner.x + area.width / 2.0).round(),
        y: (area.corner.y + area.height / 2.0).round(),
    };
    stage.point(middle)?;
    std::thread::sleep(ARRIVE);
    if told(stage)?.last().is_none_or(|frame| frame.counts.pictures == 0) {
        return Err("the first photos never showed".to_owned());
    }
    let mut stretches = Vec::new();
    let (mut shown, mut memory) = (Duration::ZERO, 0);
    for _ in 0..STRETCHES {
        let mut stopped = 0;
        cost::pace(STEPS, EVERY, |number| {
            stage.fingers(FINGERS)?;
            stopped = sysapi::time::monotonic_ns();
            if number % MEMORY_EVERY == 0 {
                memory = memory.max(private(stage)?);
            }
            Ok(())
        })?;
        std::thread::sleep(HOLD);
        stage.fingers(0.0)?;
        std::thread::sleep(ARRIVE);
        memory = memory.max(private(stage)?);
        let frames = told(stage)?;
        shown = shown.max(shown_after(&frames, stopped));
        stretches.push(frames);
    }
    report.say_times(&Times::of_runs(&stretches));
    report.say("shown_worst", Amount::Time(shown));
    report.say("memory", Amount::Kib(memory));
    Ok(())
}

/// The frames the app told since the last time.
fn told(stage: &Stage) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for listener in stage.frames() {
        frames.extend(listener.take()?);
    }
    Ok(frames)
}

/// The app's private memory now.
fn private(stage: &Stage) -> Result<u64, String> {
    let mut kib = 0;
    for app in stage.apps() {
        let memory = machine::memory(app)?;
        kib += memory.private + memory.swapped;
    }
    Ok(kib)
}

/// How long after `stopped` the last photo that the screen waited for showed:
/// the first frame of the UI thread's that was committed with as many decoded
/// as any of `frames`. Nothing, where that was before.
fn shown_after(frames: &[Frame], stopped: u64) -> Duration {
    let most = frames.iter().map(|frame| frame.counts.pictures).max();
    let first = frames
        .iter()
        .find(|frame| frame.record.build.is_some() && Some(frame.counts.pictures) == most);
    let at = first.map(|frame| frame.record.presented.unwrap_or(frame.record.commit));
    Duration::from_nanos(at.unwrap_or_default().saturating_sub(stopped))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame presented at `at` with `pictures` decoded, built by the UI
    /// thread if `built`.
    fn frame(at: u64, pictures: u64, built: bool) -> Frame {
        let mut frame = Frame::default();
        (frame.record.commit, frame.record.presented) = (at, Some(at));
        frame.record.build = built.then_some((at, at));
        frame.counts.pictures = pictures;
        frame
    }

    #[test]
    fn a_stretch_is_shown_when_the_last_photo_is_drawn() {
        let frames = [frame(10, 4, true), frame(30, 5, true), frame(40, 6, false)];
        // The render thread's own frame draws no new photo.
        let drawn = [frames[0], frames[1], frame(50, 6, true), frame(60, 6, true)];
        assert_eq!(shown_after(&drawn, 20), Duration::from_nanos(30));
        assert_eq!(shown_after(&frames[..2], 35), Duration::ZERO, "it was there already");
        assert_eq!(shown_after(&[], 5), Duration::ZERO);
    }
}
