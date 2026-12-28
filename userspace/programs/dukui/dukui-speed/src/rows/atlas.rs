// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of Atlas, the file manager: its windows, folders of a thousand to
//! a hundred thousand files, and what it and docd(8) take at rest. What it
//! shows of photos is in `atlas/photos.rs`, and the search in
//! `atlas/search.rs`.
//!
//! A folder is opened from the one above it, with Enter, and left with
//! Alt+Up, so each time it is read anew. By the clock such a row is timed
//! from the press to a frame with a full screen of files, which is told from
//! one that shows the place without them by how much was laid out for it.

pub(super) mod photos;
pub(super) mod search;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dukui::measure::Frame;
use dukui_driver::command::Button;
use dukui_speed::{ATLAS, files};
use sysapi::time::monotonic_ns;

use super::counter::{say_memory, say_own_memory};
use super::notes::{ONE_WAY, SCROLL, fingers};
use super::start::{self, Shown};
use super::{Pace, Play, Row, Step, Way, count, list, rest};
use crate::frames::Spread;
use crate::machine;
use crate::report::{Amount, Report};
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-atlas", app_id: ATLAS };

/// The program that is docd for the rows.
const DOCD: &str = "speed-docd";

/// Where it listens, in the home folder of the row.
const SOCKET: &str = ".docd";

/// How long it may take to be there.
const PATIENCE: Duration = Duration::from_mins(1);

/// The folder with a row's files, in the home folder.
const FOLDER: &str = "Many files";

/// How many nodes a frame lays out at least that has a screen of files new:
/// more than one that shows a place without its files, and less than the 455
/// of the rows that such a screen has in Details.
const SCREEN: u64 = 400;

/// How long a folder is left alone once it was opened, put in order or left:
/// longer than the largest takes to be read, with the date of every file.
/// The steps come at every moment of a refresh, as [`Pace::slow`]'s do.
const READ: Duration = Duration::from_millis(4_003);

/// How often a folder is opened, or put in order, when that is counted, and
/// when it is timed.
const COUNTED: u32 = 5;
const TIMED: u32 = 10;

/// How long after its window opened Atlas has nothing left to do: once, after
/// half a minute, it saves what is open for the next start, and the thread
/// that wrote it ends 10 seconds later.
const SAVED: Duration = Duration::from_secs(45);

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "start_atlas",
        about: "Atlas from the start of its program to the files of the home folder",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: start },
    },
    Row {
        name: "window_atlas",
        about: "Atlas started again while it runs, which opens another window, and that one closed",
        play: Play::Own { ways: ALL, measure: window },
    },
    Row {
        name: "folder_1000",
        about: "a folder of 1,000 files opened and left again",
        play: Play::Own {
            ways: ALL,
            measure: |stage, way, report| folder(stage, way, report, 1_000),
        },
    },
    Row {
        name: "folder_10000",
        about: "a folder of 10,000 files opened and left again",
        play: Play::Own {
            ways: ALL,
            measure: |stage, way, report| folder(stage, way, report, 10_000),
        },
    },
    Row {
        name: "folder_100000",
        about: "a folder of 100,000 files opened and left again",
        play: Play::Own {
            ways: &[Way::Timed, Way::Frames],
            measure: |stage, way, report| folder(stage, way, report, 100_000),
        },
    },
    Row {
        name: "sort_date",
        about: "a folder put in order by date, whose files have not been asked for theirs: 100,000 of them by the clock, and 10,000 when that is counted",
        play: Play::Own { ways: ALL, measure: sort },
    },
    Row {
        name: "scroll_details",
        about: "two fingers scroll a folder of 10,000 files in Details",
        play: Play::Steps {
            counted: Some(Pace::slow(2 * ONE_WAY)),
            timed: Some(SCROLL),
            wire: None,
            set: |stage| scroll(stage, "Ctrl+6", "row"),
        },
    },
    Row {
        name: "scroll_icons",
        about: "the same folder with large icons",
        play: Play::Steps {
            counted: Some(Pace::slow(2 * ONE_WAY)),
            timed: Some(SCROLL),
            wire: None,
            set: |stage| scroll(stage, "Ctrl+2", "grid-cell"),
        },
    },
    Row {
        name: "rest_atlas",
        about: "one window of Atlas and docd with nothing to do for a minute, and the memory both take",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: at_rest },
    },
    Row {
        name: "memory_atlas",
        about: "Atlas's memory with the files of the home folder, with a folder of 100,000 files open, once that is in order by date, and after it was left",
        play: Play::Own { ways: &[Way::Counted], measure: memory },
    },
];

/// The ways of a row that is made of steps.
const ALL: &[Way] = &[Way::Counted, Way::Timed, Way::Frames];

/// The frame with the files of the home folder.
const HOME_SHOWN: Shown =
    Shown { name: "first_screen", starts: 20, shows: |frame| frame.counts.nodes >= SCREEN };

fn start(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let files = serve(stage)?.option();
    start::measure(stage, way, report, PROGRAM, &[&files], &HOME_SHOWN)
}

/// The docd of a row.
struct Docd {
    process: u32,
    socket: PathBuf,
}

impl Docd {
    /// What tells Atlas of it.
    fn option(&self) -> String {
        format!("--files={}", self.socket.display())
    }
}

/// Makes the home folder one with files in it, and has docd serve there.
fn serve(stage: &mut Stage) -> Result<Docd, String> {
    let said = |why: std::io::Error| format!("the home folder of the row: {why}");
    files::furnish(stage.home()).map_err(said)?;
    let socket = stage.home().join(SOCKET);
    let process = stage.serve(DOCD, &[&socket.to_string_lossy()])?;
    wait_for_socket(DOCD, &socket)?;
    Ok(Docd { process, socket })
}

/// Waits until `program` listens at `socket`.
fn wait_for_socket(program: &str, socket: &Path) -> Result<(), String> {
    let until = Instant::now() + PATIENCE;
    while !socket.exists() {
        if Instant::now() >= until {
            return Err(format!("{program} did not listen in {PATIENCE:?}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Starts Atlas once more, as the desktop does for Super+E, and closes the
/// window that comes of it. By the clock it is the time from before the start
/// to the window's first frame.
fn window(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let files = serve(stage)?.option();
    let first = stage.open(PROGRAM, &[&files])?;
    stage.find(first, "row", &files::name(1))?;
    let again = move |stage: &mut Stage| {
        let window = stage.open_again(PROGRAM, &[&files])?;
        stage.bring_forward(window)?;
        std::thread::sleep(start::REST);
        Ok(window)
    };
    let close = |stage: &mut Stage, window| {
        stage.press("Ctrl+W")?;
        stage.wait_closed(window)
    };
    if way != Way::Timed {
        let step: Step = Box::new(move |stage, _| again(stage).and_then(|it| close(stage, it)));
        return steps(stage, way, report, start::REST, step);
    }
    let mut times = Vec::new();
    let mut newest = told(stage)?.iter().map(|frame| frame.window).max().unwrap_or_default();
    for _ in 0..TIMED {
        let began = monotonic_ns();
        let window = again(stage)?;
        let frames = told(stage)?;
        let its_first = frames.iter().find(|frame| frame.window > newest);
        let its_first = its_first.ok_or("the new window told of no frame")?;
        newest = its_first.window;
        times.push(Duration::from_nanos(its_first.record.commit.saturating_sub(began)));
        close(stage, window)?;
    }
    report.say_spread("first_frame", Spread::of(times));
    Ok(())
}

/// Counts `step`, or lists its frames.
fn steps(
    stage: &mut Stage,
    way: Way,
    report: &mut Report,
    every: Duration,
    step: Step,
) -> Result<(), String> {
    let pace = Pace::new(COUNTED, every);
    if way == Way::Frames {
        list(stage, pace, step, report)
    } else {
        count(stage, pace, step, report)
    }
}

/// The frames that Atlas told since the last time.
fn told(stage: &Stage) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for listener in stage.frames() {
        frames.extend(listener.take()?);
    }
    Ok(frames)
}

/// The time from `began` until `frame` was handed to the window server.
fn since(frame: &Frame, began: u64) -> Duration {
    Duration::from_nanos(frame.record.commit.saturating_sub(began))
}

/// Opens Atlas at the home folder, with `count` files in one of its folders,
/// and chooses that. Returns the window.
fn beside(stage: &mut Stage, count: u32) -> Result<u32, String> {
    let files = serve(stage)?.option();
    let folder = stage.home().join(FOLDER);
    files::fill(&folder, count).map_err(|why| format!("{}: {why}", folder.display()))?;
    let window = stage.open(PROGRAM, &[&files])?;
    let place = stage.find(window, "row", FOLDER)?;
    stage.click(Button::Left, place)?;
    Ok(window)
}

/// Opens the folder that is chosen, and waits until it is read.
fn open(stage: &mut Stage) -> Result<(), String> {
    stage.press("Enter")?;
    std::thread::sleep(READ);
    Ok(())
}

fn folder(stage: &mut Stage, way: Way, report: &mut Report, count: u32) -> Result<(), String> {
    beside(stage, count)?;
    let act = |stage: &mut Stage| stage.press("Enter");
    let back = |stage: &mut Stage| stage.press("Alt+Up");
    if way != Way::Timed {
        return steps(stage, way, report, 2 * READ, in_turn(act, back));
    }
    // What is still to be read of a large folder is told in pieces, and each
    // may put other files on the screen.
    time(stage, report, act, back, first_screen)
}

/// The clicks are on the headers of the columns. The folder is left and
/// opened before the next round, so that Atlas asks for the dates again.
fn sort(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let count = if way == Way::Timed { 100_000 } else { 10_000 };
    let window = beside(stage, count)?;
    open(stage)?;
    let date = stage.find(window, "column-header", "Changed")?;
    let name = stage.find(window, "column-header", "Name")?;
    let act = move |stage: &mut Stage| stage.click(Button::Left, date);
    let back = move |stage: &mut Stage| {
        stage.click(Button::Left, name)?;
        std::thread::sleep(READ);
        stage.press("Alt+Up")?;
        std::thread::sleep(READ);
        open(stage)
    };
    // A click that sorts nothing costs little, and would pass for a fast one.
    act(stage)?;
    stage.find(window, "row", &files::newest(count))?;
    back(stage)?;
    if way != Way::Timed {
        return steps(stage, way, report, READ, in_turn(act, back));
    }
    time(stage, report, act, back, last_screen)
}

/// A step of `act` and `back`, each with the time to end.
fn in_turn(
    act: impl Fn(&mut Stage) -> Result<(), String> + 'static,
    back: impl Fn(&mut Stage) -> Result<(), String> + 'static,
) -> Step {
    Box::new(move |stage, _| {
        act(stage)?;
        std::thread::sleep(READ);
        back(stage)
    })
}

/// Does `act` and then `back`, over and over. Says the time from before `act`
/// to the commit of the frame that `chosen` takes of those that came, before
/// which so many nodes were laid out.
fn time(
    stage: &mut Stage,
    report: &mut Report,
    act: impl Fn(&mut Stage) -> Result<(), String>,
    back: impl Fn(&mut Stage) -> Result<(), String>,
    chosen: impl Fn(&[Frame], u64) -> Option<Frame>,
) -> Result<(), String> {
    let mut times = Vec::new();
    let mut before = 0;
    for number in 0..=TIMED {
        std::thread::sleep(READ);
        before = told(stage)?.last().map_or(before, |frame| frame.counts.nodes);
        let began = monotonic_ns();
        act(stage)?;
        std::thread::sleep(READ);
        let frames = told(stage)?;
        let shown = chosen(&frames, before);
        let shown = shown.ok_or_else(|| format!("no screen of files came in {READ:?}"))?;
        before = frames.last().map_or(before, |frame| frame.counts.nodes);
        // The first time the names are drawn that all later ones find ready.
        if number > 0 {
            times.push(Duration::from_nanos(shown.record.commit.saturating_sub(began)));
        }
        back(stage)?;
    }
    report.say_spread("first_screen", Spread::of(times));
    Ok(())
}

/// The first of `frames` by which a screen of files was laid out, where
/// `before` nodes were laid out before all of them. It can take more than
/// one: a frame shows the names that are read, and the next their dates.
fn first_screen(frames: &[Frame], before: u64) -> Option<Frame> {
    frames.iter().find(|frame| frame.counts.nodes.saturating_sub(before) >= SCREEN).copied()
}

/// The last of `frames` that alone laid out a screen of files anew: the one
/// with which the order stands.
fn last_screen(frames: &[Frame], mut before: u64) -> Option<Frame> {
    let mut last = None;
    for frame in frames {
        if frame.counts.nodes.saturating_sub(before) >= SCREEN {
            last = Some(*frame);
        }
        before = frame.counts.nodes;
    }
    last
}

/// The files in the view that the keys `view` choose, where each has the role
/// `role`, with the pointer on the first.
fn scroll(stage: &mut Stage, view: &str, role: &str) -> Result<Step, String> {
    let window = beside(stage, 10_000)?;
    open(stage)?;
    stage.press(view)?;
    let first = stage.find(window, role, &files::name(1))?;
    stage.point(first)?;
    Ok(fingers())
}

fn at_rest(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let docd = serve(stage)?;
    let window = stage.open(PROGRAM, &[&docd.option()])?;
    stage.find(window, "row", &files::name(1))?;
    std::thread::sleep(SAVED);
    let wakes = || machine::status(docd.process).map(|status| status.sleeps);
    let before = wakes()?;
    let passed = rest(stage, Duration::from_mins(1))?;
    report.say("wakes", Amount::Times(passed.wakes));
    report.say("wakes_docd", Amount::Times(wakes()?.saturating_sub(before)));
    report.say_cost(&passed, 1);
    if way == Way::Counted {
        // The apps of the measuring build are larger than a person's.
        say_memory(stage, report, "")?;
        say_own_memory(docd.process, report, "_docd")?;
    }
    Ok(())
}

/// The apps of the measuring build are larger than a person's, so only the
/// counted way has this.
fn memory(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    const COUNT: u32 = 100_000;
    let window = beside(stage, COUNT)?;
    std::thread::sleep(READ);
    say_memory(stage, report, "")?;
    open(stage)?;
    stage.find(window, "row", &files::name(1))?;
    say_memory(stage, report, "_folder")?;
    let date = stage.find(window, "column-header", "Changed")?;
    stage.click(Button::Left, date)?;
    std::thread::sleep(READ);
    stage.find(window, "row", &files::newest(COUNT))?;
    say_memory(stage, report, "_dates")?;
    stage.press("Alt+Up")?;
    std::thread::sleep(READ);
    stage.find(window, "row", FOLDER)?;
    say_memory(stage, report, "_left")
}

#[cfg(test)]
mod tests {
    use atlas::common::Common;
    use dukui::measure::{Counts, counts};
    use dukui::testing::{Role, TestApp};
    use file_kit::places::Places;

    use super::*;

    /// A person that no computer has, so that no docd answers.
    pub(super) const NOBODY: u32 = 4_000_000_000;

    /// Runs `app` until `is_there`: a folder is read by a thread.
    pub(super) fn wait_for(app: &mut TestApp, what: &str, is_there: impl Fn(&mut TestApp) -> bool) {
        let began = Instant::now();
        while !is_there(app) {
            assert!(began.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
            app.settle();
        }
    }

    /// The file that stands first in the folder called `folder`, below the
    /// names of the columns, once the window shows that folder.
    fn first(app: &mut TestApp, folder: &str) -> Option<String> {
        // The title has marks around the name.
        let shows = app.window(0).title().contains(folder);
        shows.then(|| app.find(Role::Table, folder).items().get(1).cloned())?
    }

    /// How many nodes are laid out from `act` until the place is `title` and
    /// the file `file` stands first in it, if there are any.
    fn nodes(app: &mut TestApp, act: fn(&mut TestApp), title: &str, file: Option<&str>) -> u64 {
        let before = counts().nodes;
        act(app);
        app.settle();
        wait_for(app, title, |app| app.window(0).title().contains(title));
        if let Some(file) = file {
            wait_for(app, file, |app| first(app, title).as_deref() == Some(file));
        }
        counts().nodes - before
    }

    /// What the rows do, without a window server: Atlas has what they look
    /// for, and a screen of files is told from a place without them.
    /// It runs in a process of its own: what is laid out is counted for the
    /// whole process, and other tests show apps meanwhile.
    #[test]
    fn the_rows_find_their_way_and_tell_a_screen_of_files() {
        const ALONE: &str = "DUKUI_SPEED_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let name = "rows::atlas::tests::the_rows_find_their_way_and_tell_a_screen_of_files";
            let ran = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(ALONE, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        let home = std::env::temp_dir().join(format!("speed-atlas-{}", std::process::id()));
        files::furnish(&home).unwrap();
        files::fill(&home.join(FOLDER), 1_000).unwrap();
        let called = home.file_name().unwrap().to_str().unwrap();
        let at = home.to_str().unwrap().to_owned();
        let mut app = TestApp::new(atlas::app(move || Common::new(Places::new(at), NOBODY)));
        app.settle();
        wait_for(&mut app, "the home folder", |app| {
            first(app, called).as_deref() == Some("Desktop")
        });
        assert!((HOME_SHOWN.shows)(&frame(counts().nodes)));

        app.click(Role::Row, "Desktop");
        let empty = nodes(&mut app, |app| app.press("enter"), "Desktop", None);
        assert!(empty < SCREEN, "a place without files lays out {empty} nodes");
        app.press("alt+up");
        app.settle();
        app.click(Role::Row, FOLDER);
        let name = files::name(1);
        for _ in 0..2 {
            let full = nodes(&mut app, |app| app.press("enter"), FOLDER, Some(&name));
            assert!(full >= SCREEN + empty, "a folder of files lays out {full} nodes");
            app.press("alt+up");
            wait_for(&mut app, "the folder above", |app| {
                first(app, called).as_deref() == Some("Desktop")
            });
        }

        app.press("enter");
        wait_for(&mut app, "the folder opens", |app| first(app, FOLDER).as_deref() == Some(&name));
        for view in ["ctrl+2", "ctrl+6"] {
            app.press(view);
            app.settle();
            let role = if view == "ctrl+2" { Role::GridCell } else { Role::Row };
            app.expect(role, &name);
        }
        let newest = files::newest(1_000);
        let before = counts().nodes;
        app.click(Role::ColumnHeader, "Changed");
        wait_for(&mut app, "the newest first", |app| {
            first(app, FOLDER).as_deref() == Some(&newest)
        });
        // The click changes the header too, a frame before the rows.
        let sorted = counts().nodes - before;
        assert!(sorted >= SCREEN + 100, "another order lays out {sorted} nodes");
        // The clicks on the headers leave the keyboard in the list.
        app.click(Role::ColumnHeader, "Name");
        app.press("alt+up");
        wait_for(&mut app, "the home folder", |app| {
            first(app, called).as_deref() == Some("Desktop")
        });
        app.press("enter");
        wait_for(&mut app, "the folder again", |app| first(app, FOLDER).as_deref() == Some(&name));
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// A frame of an app that laid out `nodes` nodes so far.
    fn frame(nodes: u64) -> Frame {
        Frame { counts: Counts { nodes, ..Counts::default() }, ..Frame::default() }
    }

    #[test]
    fn a_screen_of_files_may_come_in_two_frames_and_an_order_stands_with_one() {
        let half = SCREEN / 2;
        let frames = [half, SCREEN, 2 * SCREEN, 2 * SCREEN + half].map(frame);
        let nodes = |frame: Option<Frame>| frame.map(|frame| frame.counts.nodes);
        assert_eq!(nodes(first_screen(&frames, 0)), Some(SCREEN));
        assert_eq!(nodes(last_screen(&frames, 0)), Some(2 * SCREEN));
        assert_eq!(nodes(first_screen(&frames[..1], 0)), None);
        assert_eq!(nodes(last_screen(&frames[..2], 0)), None);
    }
}
