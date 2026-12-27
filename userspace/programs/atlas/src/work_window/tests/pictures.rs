// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of the window with the work and of the questions about taken
//! names, compared with those under `tests/golden`.

use std::collections::HashSet;
use std::time::Duration;

use dukui::DateTime;
use dukui::prelude::Scheme;
use dukui::testing::Variants;
use dukui::widget::Direction;
use file_work::ask::{Doing, Row, State};
use file_work::plan::{Act, Moment};
use file_work::said::{Clash, Side};

use super::{Played, Stage, clashing_at, held, progress, row};
use crate::work_window::clashes::ClashCommand;

/// The evening the pictures are taken on.
const NOW: &str = "2026-12-23T21:41:00Z";

fn now() -> DateTime {
    NOW.parse().unwrap()
}

/// The three jobs of a busy evening.
fn jobs(bytes: u64) -> Vec<Row> {
    let mut photos = row(1, State::Running);
    photos.progress = Some(progress(9, bytes));
    let mut film = row(2, State::Waiting);
    film.doing = Doing { count: 1, first: "film.mkv".into(), from: None, ..film.doing };
    film.progress = None;
    let mut moved = row(3, held());
    moved.doing = Doing {
        id: 3,
        act: Act::Move,
        count: 212,
        first: "a".into(),
        from: Some("/users/dana/downloads".into()),
        to: Some("/net/nas/media".into()),
        client: None,
    };
    moved.progress = Some(progress(5, 23_700_000));
    vec![photos, film, moved]
}

#[test]
fn three_jobs_look_as_drawn() {
    let mut stage = Stage::new(jobs(1_000_000));
    stage.app.set_now(now());
    stage.click("More");
    let mut bytes: u64 = 1_000_000;
    for second in 0..40_u32 {
        let wave = f64::from(second) / 5.0;
        bytes += (900_000.0 + 500_000.0 * wave.sin()) as u64;
        stage.app.advance(Duration::from_secs(1));
        stage.jobs(jobs(bytes));
    }
    stage.jobs(jobs(41_000_000));
    stage.app.window(0);
    stage.app.resize(582, 412);
    stage.app.snapshot("work");
    stage.app.snapshot_in("work", Variants::one(Scheme::Light, 200, Direction::RightToLeft));
}

/// Seconds since 1970 as a file's time.
fn side(folder: &str, name: &str, seconds: i64, size: u64) -> Side {
    let path = format!("{folder}/{name}");
    Side { path, folder: false, size, modified: Moment(seconds, 0) }
}

fn clash(id: u32, name: &str, coming: (i64, u64), there: (i64, u64)) -> Clash {
    Clash {
        id,
        from: side("/users/dana/downloads", name, coming.0, coming.1),
        to: side("/users/dana/documents", name, there.0, there.1),
        trash: true,
    }
}

fn to_documents(clashes: Vec<Clash>) -> Stage {
    let count = clashes.len() as u64;
    let mut job = row(4, State::Clashes(count));
    job.doing.count = 214;
    job.doing.from = Some("/users/dana/downloads".into());
    job.doing.to = Some("/users/dana/documents".into());
    job.progress = Some(progress(210, 1));
    clashing_at(Played { clashes, ..Played::default() }, job, Some(now()))
}

#[test]
fn four_taken_names_look_as_drawn() {
    let mut stage = to_documents(vec![
        clash(1, "budget.ods", (1_798_060_320, 49_000), (1_797_768_000, 48_000)),
        clash(2, "duke.jpg", (1_785_758_400, 4_100_000), (1_794_225_600, 5_000_000)),
        clash(3, "Letters/to Dana.txt", (1_798_016_400, 3_000), (1_796_126_400, 3_000)),
        clash(4, "lease.pdf", (1_796_126_400, 80_000), (1_796_126_400, 80_000)),
    ]);
    // The files are nowhere: what a look into them finds is said here.
    stage.app.settle();
    stage.other().run(ClashCommand::Same(HashSet::from([4])));
    stage.app.settle();
    stage.app.resize(842, 482);
    stage.app.snapshot("clashes");
    let large = Variants::one(Scheme::Light, 200, Direction::LeftToRight);
    stage.app.snapshot_in("clashes", large);
    let contrast = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight);
    stage.app.snapshot_in("clashes", contrast);
}

#[test]
fn one_taken_name_looks_as_drawn() {
    let notes = clash(1, "notes.txt", (1_798_060_320, 3_000), (1_796_205_600, 2_000));
    let mut stage = to_documents(vec![notes]);
    stage.app.window(1);
    stage.app.resize(340, 180);
    stage.app.snapshot("clash-one");
}
