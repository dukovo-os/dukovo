// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of looking for files: a letter in Atlas's search, and findd(8)
//! at rest. `speed-findd` is findd with the index of the row's home, which
//! has the names of the files and nothing of what is inside them.

use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dukui::measure::Frame;
use dukui_speed::files;
use finding::ask::{Answer, Ask, Does, Find, MOST, Status};
use finding::client::{Answers, connect};
use finding::question::Question;
use sysapi::poll::wait_readable;
use sysapi::time::monotonic_ns;

use super::super::counter::say_own_memory;
use super::super::{Pace, Play, Row, Way, list};
use super::{PROGRAM, READ, serve, since, told, wait_for_socket};
use crate::frames::Spread;
use crate::machine;
use crate::report::{Amount, Report};
use crate::stage::Stage;

/// The program that is findd for the rows.
const FINDD: &str = "speed-findd";

/// Where it listens, in the home folder of the row.
const SOCKET: &str = ".finds";

/// How long the index may take to be whole.
const PATIENCE: Duration = Duration::from_mins(10);

/// The files in each of the folders of the home.
const IN_FOLDER: u32 = 1_000;

/// How many files there are by the clock, and when findd's memory is
/// counted: without KVM more take longer to make than the row to play.
const MANY: u32 = 200_000;
const COUNTED: u32 = 20_000;

/// What is in the field before the steps: it begins the number of every
/// file, so all of them are found.
const FIRST: &str = "0";

/// The steps: letters that leave the files of the numbers [`LEFT`], and what
/// takes them back.
const WORD: [&str; 8] = ["0", "0", "1", "2", "BackSpace", "BackSpace", "BackSpace", "BackSpace"];
const LEFT: RangeInclusive<u32> = 120..=129;

/// The steps of a word, and those that are timed.
const STEPS: u32 = 8;
const TIMED: u32 = 6 * STEPS;

/// Between two letters: past all that comes of one, and at every moment of
/// a refresh, as [`Pace::slow`].
const LETTER: Duration = Duration::from_millis(1_003);

/// How long after the last question findd has let go of the names it keeps
/// in memory for the next: it waits a minute.
const LET_GO: Duration = Duration::from_secs(75);

/// How long findd is given to write down the last of a new index and to give
/// back what it was made with. A question before that would count both.
const WRITTEN: Duration = Duration::from_secs(8);

pub(in crate::rows) const ROWS: &[Row] = &[
    Row {
        name: "search_atlas",
        about: "a letter more or less in Atlas's search for a name among 200,000 files",
        play: Play::Own { ways: &[Way::Timed, Way::Frames], measure: search },
    },
    Row {
        name: "rest_findd",
        about: "findd's memory with the names of 20,000 files, by the clock 200,000, after a question and a minute later, and a minute with nothing to do",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: at_rest },
    },
];

/// The findd of a row, whose index is whole.
struct Findd {
    process: u32,
    socket: PathBuf,
    /// What it says of the index.
    status: Status,
}

/// Has findd serve the home folder, with `count` files in folders of it.
fn finds(stage: &mut Stage, count: u32) -> Result<Findd, String> {
    let home = stage.home().to_owned();
    for number in 1..=count / IN_FOLDER {
        let folder = home.join(format!("Folder {number:03}"));
        files::fill(&folder, IN_FOLDER).map_err(|why| format!("{}: {why}", folder.display()))?;
    }
    let socket = home.join(SOCKET);
    let process = stage.serve(FINDD, &[&socket.to_string_lossy()])?;
    wait_for_socket(FINDD, &socket)?;
    let status = is_whole(&socket, count).map_err(|why| format!("{FINDD}: {why}"))?;
    Ok(Findd { process, socket, status })
}

/// Waits until the index of the findd at `socket` has `count` files and
/// there is nothing more to do. Returns what findd says of it.
fn is_whole(socket: &Path, count: u32) -> io::Result<Status> {
    let until = Instant::now() + PATIENCE;
    let (mut asks, mut answers) = connect(socket)?;
    asks.ask(Ask::Status)?;
    loop {
        if let Answer::Status(status) = next(&mut answers, until)?
            && status.does == Does::Keeps
            && status.names >= u64::from(count)
        {
            return Ok(*status);
        }
    }
}

/// The next answer, if it comes before `until`.
fn next(answers: &mut Answers, until: Instant) -> io::Result<Answer> {
    let left = until.saturating_duration_since(Instant::now());
    if !answers.has_more() && !wait_readable(&*answers, left)? {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let answered = answers.next().ok_or(io::ErrorKind::UnexpectedEof)??;
    Ok(answered.answer)
}

/// Types and takes back a word in the search of the home folder.
fn search(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let docd = serve(stage)?;
    let findd = finds(stage, MANY)?;
    let finds = format!("--finds={}", findd.socket.display());
    let window = stage.open(PROGRAM, &[&docd.option(), &finds])?;
    stage.find(window, "row", "Folder 001")?;
    stage.press("Ctrl+F")?;
    stage.wait_for_field(window, "Search")?;
    // The first question has findd take the names into its memory.
    stage.press(FIRST)?;
    std::thread::sleep(READ);
    let step = |stage: &mut Stage, number: u32| stage.press(WORD[number as usize % WORD.len()]);
    // A letter that finds nothing costs little, and would pass for a fast one.
    for number in 0..STEPS {
        step(stage, number)?;
        std::thread::sleep(LETTER);
        if number == STEPS / 2 - 1 {
            stage.find(window, "item", &files::newest_of(LEFT))?;
        }
    }
    if way == Way::Frames {
        return list(stage, Pace::new(STEPS, LETTER), Box::new(step), report);
    }
    told(stage)?;
    let (mut names, mut all) = (Vec::new(), Vec::new());
    for number in 0..TIMED {
        let began = monotonic_ns();
        step(stage, number)?;
        std::thread::sleep(LETTER);
        let (first, last) = shown(&told(stage)?, began).ok_or("Atlas drew nothing for a letter")?;
        names.push(first);
        all.push(last);
    }
    report.say_spread("names", Spread::of(names));
    report.say_spread("all", Spread::of(all));
    Ok(())
}

/// The times from `began` until the list showed what a letter finds, and
/// until the last of `frames`, which has the count of all that is found.
fn shown(frames: &[Frame], began: u64) -> Option<(Duration, Duration)> {
    // The letter in the field and the count below the list are little beside
    // the list.
    let most = frames.iter().map(|frame| frame.record.damage).max()?;
    let list = frames.iter().find(|frame| frame.record.damage > most / 2)?;
    Some((since(list, began), since(frames.last()?, began)))
}

fn at_rest(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let findd = finds(stage, if way == Way::Counted { COUNTED } else { MANY })?;
    report.say("index", Amount::Bytes(findd.status.bytes));
    std::thread::sleep(WRITTEN);
    question(&findd.socket).map_err(|why| format!("{FINDD}: {why}"))?;
    say_own_memory(findd.process, report, "_asked")?;
    std::thread::sleep(LET_GO);
    say_own_memory(findd.process, report, "")?;
    let wakes = || machine::status(findd.process).map(|status| status.sleeps);
    let before = wakes()?;
    std::thread::sleep(Duration::from_mins(1));
    report.say("wakes", Amount::Times(wakes()?.saturating_sub(before)));
    Ok(())
}

/// Asks the findd at `socket` for the files that the first letter of the
/// search finds, and waits until it found them.
fn question(socket: &Path) -> io::Result<()> {
    let until = Instant::now() + PATIENCE;
    let (mut asks, mut answers) = connect(socket)?;
    asks.ask(Ask::Find(Find { question: Question::read(FIRST), most: MOST, ..Find::default() }))?;
    while !matches!(next(&mut answers, until)?, Answer::Done(_)) {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use atlas::common::Common;
    use dukui::testing::{Role, TestApp};
    use dukui_speed::file_service;
    use file_kit::places::Places;
    use file_kit::search::Finder;

    use super::super::tests::{NOBODY, wait_for};
    use super::*;

    #[test]
    fn a_letter_took_until_the_list_showed_other_names_and_then_until_all_were_counted() {
        let frame = |at: u64, damage: u64| {
            let mut frame = Frame::default();
            (frame.record.commit, frame.record.damage) = (at, damage);
            frame
        };
        let (field, list, again, count) =
            (frame(15, 9_000), frame(24, 400_000), frame(61, 390_000), frame(94, 28_800));
        let times = Some((Duration::from_nanos(14), Duration::from_nanos(84)));
        assert_eq!(shown(&[field, list, again, count], 10), times);
        assert_eq!(shown(&[], 10), None);
    }

    /// What the rows do, without a window server: findd has the files, and
    /// Atlas finds fewer with each letter and all again without them.
    #[test]
    fn each_letter_of_the_word_leaves_fewer_files() {
        let home = std::env::temp_dir().join(format!("speed-search-{}", std::process::id()));
        files::fill(&home.join("Folder 001"), 200).unwrap();
        let (socket, at) = (home.join(SOCKET), home.to_str().unwrap().to_owned());
        // It serves until the test program ends.
        std::thread::spawn({
            let (socket, at) = (socket.clone(), at.clone());
            move || file_service::find(&socket, &at)
        });
        wait_for_socket(FINDD, &socket).unwrap();
        assert!(is_whole(&socket, 200).unwrap().bytes > 0);
        question(&socket).unwrap();

        let mut app = TestApp::new(atlas::app(move || {
            let finder = Finder::at(&socket, at.as_str());
            Common::new(Places::new(at), NOBODY).finding_with(finder)
        }));
        app.settle();
        app.press("ctrl+f");
        app.settle();
        app.type_text(FIRST);
        // Those that a letter finds alike stand in the order of their dates.
        let (all, left) = (files::newest(200), files::newest_of(LEFT));
        let shows = |app: &mut TestApp, name: &str| app.has(Role::ListItem, name);
        wait_for(&mut app, "all files", |app| shows(app, &all));
        for _ in 0..2 {
            let (letters, back) = WORD.split_at(WORD.len() / 2);
            letters.iter().for_each(|letter| app.type_text(letter));
            wait_for(&mut app, "those left", |app| shows(app, &left) && !shows(app, &all));
            back.iter().for_each(|key| app.press(key));
            wait_for(&mut app, "all files again", |app| shows(app, &all));
        }
        std::fs::remove_dir_all(&home).unwrap();
    }
}
