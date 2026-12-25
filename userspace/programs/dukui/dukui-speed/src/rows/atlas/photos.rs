// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of what Atlas shows of photos: the small pictures of a folder of
//! them, and Preview. docd has file-worker(8) read each, so they are timed
//! on a machine that has it.

use std::path::PathBuf;
use std::time::Duration;

use dukui::measure::Frame;
use dukui_driver::command::Button;
use dukui_speed::photos::{self, Format};
use sysapi::time::monotonic_ns;

use super::super::start::REST;
use super::super::{Play, Row, Way};
use super::{FOLDER, PROGRAM, READ, serve, told};
use crate::frames::Spread;
use crate::report::Report;
use crate::stage::Stage;

/// How many photos the folder has: they all fit on a screen of 1080p.
const PHOTOS: usize = 60;

/// How often the folder is opened with photos that are new, and as often
/// with those whose small pictures docd keeps.
const ROUNDS: usize = 5;

/// The photos that are looked at in Preview, one after the other.
const PREVIEWED: usize = 10;

/// How many pixels a frame draws anew at least that has the picture of a
/// photo in Preview: less than half its window has.
const PICTURE: u64 = 200_000;

/// The keys that give the window the whole screen.
const WHOLE_SCREEN: &str = "Super+Up";

/// The keys that have a folder show large icons.
const LARGE: &str = "Ctrl+2";

pub(in crate::rows) const ROWS: &[Row] = &[
    Row {
        name: "pictures_atlas",
        about: "a folder of 60 photos of 12 megapixels opened in Atlas, whose small pictures are new, and again with those that are kept",
        play: Play::Own { ways: &[Way::Timed], measure: small_pictures },
    },
    Row {
        name: "preview_atlas",
        about: "Space shows a photo of 12 megapixels in Preview, whose small picture is there",
        play: Play::Own { ways: &[Way::Timed], measure: preview },
    },
];

fn small_pictures(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    let files = serve(stage)?.option();
    let folder = make(stage)?;
    let (mut first, mut all) = (Vec::new(), Vec::new());
    let (mut kept_first, mut kept_all) = (Vec::new(), Vec::new());
    // In the first round the folder is not shown as it is from then on.
    for round in 0..=ROUNDS {
        photos::renew(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        for (first, all) in [(&mut first, &mut all), (&mut kept_first, &mut kept_all)] {
            // Atlas has them in its memory until it ends, so it is started
            // for each.
            let opened = open(stage, &files)?;
            if round == 0 {
                stage.press(LARGE)?;
                std::thread::sleep(READ);
            } else {
                first.push(opened.pictures(1)?);
                all.push(opened.pictures(PHOTOS as u64)?);
            }
            stage.close()?;
        }
    }
    report.say_spread("first_picture", Spread::of(first));
    report.say_spread("all_pictures", Spread::of(all));
    report.say_spread("first_kept", Spread::of(kept_first));
    report.say_spread("all_kept", Spread::of(kept_all));
    Ok(())
}

/// Each time it is another photo, since Atlas has the last ones ready.
fn preview(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    let files = serve(stage)?.option();
    make(stage)?;
    open(stage, &files)?;
    stage.press(LARGE)?;
    std::thread::sleep(READ);
    let (mut small, mut sharp) = (Vec::new(), Vec::new());
    for number in 0..=PREVIEWED {
        // The first arrow comes to the first photo.
        stage.press("Right")?;
        std::thread::sleep(REST);
        told(stage)?;
        let began = monotonic_ns();
        stage.press("space")?;
        std::thread::sleep(REST);
        let (at_once, last) = pictures_drawn(&told(stage)?, began)?;
        // The first time has all that Preview makes once.
        if number > 0 {
            small.push(at_once);
            sharp.push(last);
        }
        stage.press("space")?;
        std::thread::sleep(REST);
    }
    report.say_spread("small", Spread::of(small));
    report.say_spread("sharp", Spread::of(sharp));
    Ok(())
}

/// The times from `began` until the window that is new in `frames` drew the
/// small picture, and until it drew the photo itself.
fn pictures_drawn(frames: &[Frame], began: u64) -> Result<(Duration, Duration), String> {
    let new = frames.iter().map(|frame| frame.window).max();
    let drew = |frame: &&Frame| Some(frame.window) == new && frame.record.damage >= PICTURE;
    let at: Vec<Duration> = frames.iter().filter(drew).map(|frame| since(frame, began)).collect();
    match at[..] {
        [small, .., sharp] => Ok((small, sharp)),
        _ => Err(format!("Preview drew {} pictures of a photo, and not two", at.len())),
    }
}

/// The time from `began` until `frame` was handed to the window server.
fn since(frame: &Frame, began: u64) -> Duration {
    Duration::from_nanos(frame.record.commit.saturating_sub(began))
}

/// Makes the photos in a folder of the home, whose path it returns.
fn make(stage: &Stage) -> Result<PathBuf, String> {
    let folder = stage.home().join(FOLDER);
    photos::make(&folder, Format::Jpeg, PHOTOS, photos::SIZE)?;
    Ok(folder)
}

/// The folder of the photos as it was opened.
struct Opened {
    /// When that was asked for.
    began: u64,
    /// How many pictures the app had shown by then.
    before: u64,
    /// The frames that came of it.
    frames: Vec<Frame>,
}

impl Opened {
    /// How long it took until as many small pictures showed as `count`.
    fn pictures(&self, count: u64) -> Result<Duration, String> {
        let shows = |frame: &Frame| frame.counts.pictures.saturating_sub(self.before);
        let there = self.frames.iter().find(|frame| shows(frame) >= count);
        there.map(|frame| since(frame, self.began)).ok_or_else(|| {
            let all = self.frames.last().map_or(0, shows);
            format!("{all} small pictures showed, and not {count}")
        })
    }
}

/// Starts Atlas with the docd that `files` names and the whole screen, and
/// opens the folder with the photos.
fn open(stage: &mut Stage, files: &str) -> Result<Opened, String> {
    let window = stage.open(PROGRAM, &[files])?;
    stage.press(WHOLE_SCREEN)?;
    std::thread::sleep(REST);
    let place = stage.find(window, "row", FOLDER)?;
    stage.click(Button::Left, place)?;
    std::thread::sleep(REST);
    let before = told(stage)?.last().map_or(0, |frame| frame.counts.pictures);
    let began = monotonic_ns();
    stage.press("Enter")?;
    std::thread::sleep(READ);
    Ok(Opened { began, before, frames: told(stage)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of the window `window` at `at` that drew `damage` pixels,
    /// when `pictures` had shown in all.
    fn frame(window: u32, at: u64, damage: u64, pictures: u64) -> Frame {
        let mut frame = Frame { window, ..Frame::default() };
        (frame.record.commit, frame.record.damage) = (at, damage);
        frame.counts.pictures = pictures;
        frame
    }

    #[test]
    fn small_pictures_are_there_with_the_frame_that_has_the_last_of_them() {
        let frames = vec![frame(1, 20, 0, 7), frame(1, 30, 0, 8), frame(1, 50, 0, 12)];
        let opened = Opened { began: 10, before: 7, frames };
        assert_eq!(opened.pictures(1), Ok(Duration::from_nanos(20)));
        assert_eq!(opened.pictures(5), Ok(Duration::from_nanos(40)));
        let said = "5 small pictures showed, and not 6";
        assert_eq!(opened.pictures(6), Err(said.to_owned()));
    }

    #[test]
    fn preview_draws_a_photo_twice_in_a_window_of_its_own() {
        let small = frame(2, 20, PICTURE, 0);
        // Atlas draws beside it, and Preview a button.
        let others = [frame(1, 15, 2 * PICTURE, 0), frame(2, 25, 900, 0), frame(1, 60, PICTURE, 0)];
        let photo = frame(2, 40, 2 * PICTURE, 0);
        let frames = [others[0], small, others[1], photo, others[2]];
        let times = (Duration::from_nanos(10), Duration::from_nanos(30));
        assert_eq!(pictures_drawn(&frames, 10), Ok(times));
        assert!(pictures_drawn(&frames[..3], 10).is_err(), "the photo never came");
    }
}
