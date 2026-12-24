// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A failed run: the fewest steps that still fail, found by leaving out
//! ever smaller parts of them, printed as a test to paste and left as a
//! recording to play.

use std::fmt::Write as _;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, io};

use dukui_render::kept::{Kind, shown};

use super::checks::Failure;
use super::steps::Step;
use super::{Explore, trial};
use crate::Recording;
use crate::encoding::Diagnostic;
use crate::testing::{TestApp, left};

/// The most runs a failure is shrunk with.
const TRIES_MOST: usize = 200;
/// The longest a failure is shrunk: `dukovo test --explore` waits a little
/// longer for the last runs.
const TIME_MOST: Duration = Duration::from_secs(20);

/// The message of a failed run: the failure, the seed, the steps, and the
/// recording, which is left for `dukovo replay`.
pub(super) fn failure(explore: &mut Explore, failure: Failure, steps: Vec<Step>) -> String {
    let after = steps.len();
    let (failure, steps, which) = shrink(explore, failure, steps, TIME_MOST);
    let seed = explore.seed;
    let mut out = format!(
        "explore failed after {after} steps with seed {seed} (DUKUI_EXPLORE_SEED={seed} runs it \
         again):\n{}\n",
        failure.message,
    );
    // Before the steps, of which there may be hundreds.
    if let Some(recording) = &failure.recording {
        let name = format!("{}-{seed}", left::test().replace("::", "-"));
        out.push_str(&match leave(recording, &left::folder(Kind::Recordings), &name) {
            Ok(file) => format!("\n`dukovo replay {}` plays its steps.\n", word(shown(&file))),
            Err(why) => format!("\nNo recording of its steps could be left: {why}\n"),
        });
    }
    let _ = writeln!(out, "\nA test that takes the {} steps, {which}:\n", steps.len());
    out.push_str("#[test]\nfn explore_found_a_failure() {\n");
    out.push_str(
        "    let mut app = TestApp::new(app()); // the app, as the failing test makes it\n",
    );
    let _ = writeln!(out, "    app.explore(Explore::steps(0).seed({seed}).replay([");
    for step in &steps {
        let _ = writeln!(out, "        {},", code(step));
    }
    out.push_str("    ])); // and the failing test's `.check(..)`\n}\n");
    out
}

/// `path` as one word of a line to type.
fn word(path: &Path) -> String {
    let path = path.display().to_string();
    if path.contains(' ') { format!("\"{path}\"") } else { path }
}

/// Writes `recording` to the file `name` in `folder`, and gives its path.
fn leave(recording: &Recording, folder: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let file = folder.join(format!("{name}.recording"));
    recording.save(&file)?;
    Ok(file)
}

/// The step as a test writes it.
fn code(step: &Step) -> String {
    match step {
        Step::Offer { command, nth } => {
            format!("Step::Offer {{ command: {command:?}.into(), nth: {nth} }}")
        }
        Step::Perform { role, name, nth, action } => format!(
            "Step::Perform {{ role: Role::{role:?}, name: {name:?}.into(), nth: {nth}, action: \
             Action::{action:?} }}"
        ),
        Step::DoubleClick { role, name } => {
            format!("Step::DoubleClick {{ role: Role::{role:?}, name: {name:?}.into() }}")
        }
        Step::LongPress { role, name } => {
            format!("Step::LongPress {{ role: Role::{role:?}, name: {name:?}.into() }}")
        }
        Step::Press(keys) => format!("Step::Press({keys:?}.into())"),
        Step::Type(text) => format!("Step::Type({text:?}.into())"),
        Step::Client { id, args } => format!(
            "Step::Client {{ id: {id:?}.into(), args: vec!{args:?} }} /* {} */",
            Diagnostic(args)
        ),
        Step::Query { id, args } => {
            format!("Step::Query {{ id: {id:?}.into(), args: {args:?}.into() }}")
        }
        Step::Answer(answer) => format!("Step::Answer(Answer::{answer:?})"),
        Step::Window(n) => format!("Step::Window({n})"),
    }
}

/// Leaves out parts of `steps` while the rest still fails the same check,
/// each try on a fresh app, for `time` at most, and says which steps it
/// gives back.
fn shrink(
    explore: &mut Explore,
    failure: Failure,
    steps: Vec<Step>,
    time: Duration,
) -> (Failure, Vec<Step>, &'static str) {
    let Some(fresh) = explore.fresh.clone() else { return (failure, steps, "all of them") };
    let began = Instant::now();
    let fails = |explore: &mut Explore, steps: &[Step]| {
        // The app of a failed try may panic again as it goes.
        let tried = panic::catch_unwind(AssertUnwindSafe(|| {
            let mut app = TestApp::new(fresh());
            app.seed = explore.seed;
            trial(explore, &mut app, Some(steps)).0.err()
        }));
        tried.ok().flatten().filter(|found| found.kind == failure.kind)
    };
    if fails(explore, &steps).is_none() {
        return (failure, steps, "all of them, which do not fail this way on a fresh app");
    }
    let mut kept = steps;
    let mut found = None;
    let mut tries = 1;
    let mut goes_on = || {
        tries += 1;
        tries <= TRIES_MOST && began.elapsed() < time
    };
    let mut part = kept.len().div_ceil(2);
    while part > 0 {
        let mut at = 0;
        while at < kept.len() {
            if !goes_on() {
                return (found.unwrap_or(failure), kept, "the fewest found in the time there was");
            }
            let mut rest = kept.clone();
            rest.drain(at..(at + part).min(rest.len()));
            match fails(explore, &rest) {
                Some(failure) => {
                    kept = rest;
                    found = Some(failure);
                }
                None => at += part,
            }
        }
        part /= 2;
    }
    (found.unwrap_or(failure), kept, "the fewest that still fail")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, Component, Cx, Element, IntoElement as _, Standard, Text, text};

    struct Page;

    impl Component for Page {
        type Command = Standard;

        fn view(&self) -> Element<Standard> {
            text(Text::data("a page")).into_element()
        }

        fn run(&mut self, _: Standard, _: &mut Cx<Page>) {}
    }

    #[test]
    fn a_failure_is_shrunk_no_longer_than_there_is_time() {
        let page = || App::new("org.example.page").window(|| Page);
        let mut explore = Explore::steps(3).fresh(page).check(|_| panic!("it never holds"));
        let mut shrunk = |time| {
            let (failed, steps) = trial(&mut explore, &mut TestApp::new(page()), None);
            let (_, _, which) = shrink(&mut explore, failed.unwrap_err(), steps, time);
            which
        };
        assert_eq!(shrunk(Duration::ZERO), "the fewest found in the time there was");
        assert_eq!(shrunk(Duration::from_hours(1)), "the fewest that still fail");
    }

    #[test]
    fn a_path_is_one_word_to_type() {
        assert_eq!(word(Path::new("target/a.recording")), "target/a.recording");
        assert_eq!(word(Path::new("/my apps/a.recording")), "\"/my apps/a.recording\"");
    }
}
