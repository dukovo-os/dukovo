// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo test`: the app's tests, here and on a Dukovo (design 9).
//!
//! `cargo test` runs on this computer with DukUI's headless engine. A test
//! marked `#[dukui::test(machine)]` wants a real Dukovo: here it is ignored,
//! under a name that ends in `on_a_dukovo`. Those are then built for Dukovo,
//! sent to a test machine started clean, and run there while `bundle
//! develop` runs the app, which they drive with `dukui-driver`.
//!
//! [`results`] reads what libtest writes. When a test on the machine finds
//! no app, what `bundle develop` said is shown above the results.
//!
//! A golden picture that differs is left by its test in `target/dukovo/`:
//! [`pictures`] takes it for the one that should be. [`explore`] goes on with
//! the tests that use the app at random.

mod explore;
mod pictures;
mod results;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use app_build::bundle::{Bundle, Kind};
use app_build::cargo::Profile;
use app_build::{Context, Error, Result};
use app_watch::pictures::Pictures;
use serde_json::json;

use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::key;
use crate::machine::{self, Machine, Stream, Wanted};
use crate::offers;
use crate::outside::{LINE_MOST, Lines, each_line};
use crate::pack::{self, For};
use crate::packages::{self, Part};
use crate::report;
use crate::say::{Tone, printable};
use crate::times;
use crate::work::{self, Ready};

use self::results::{Case, Outcome, Results};

/// What the name of a test of `#[dukui::test(machine)]` ends in: the macro
/// makes a module of the function's name with this test in it.
const ON_A_DUKOVO: &str = "::on_a_dukovo";
/// The slowest tests the summary names.
const SLOWEST: usize = 3;
/// The folder of the app on the machine, as for `dukovo run`.
const THERE: &str = ".cache/dukovo";

/// `dukovo test`.
pub const TEST: Command = Command {
    name: "test",
    group: Some(Group::LookCloser),
    operands: "[NAME]",
    brief: "run its tests",
    help: "Runs the tests of the app on this computer, then those marked\n\
           #[dukui::test(machine)] on a test machine. NAME runs the tests whose names\n\
           contain it, and what follows -- is given to the test programs.\n\
           \n\
           With --accept, the golden pictures that differ become as the app draws them\n\
           now: those whose names begin with NAME, or all of them, after asking.",
    flags: &[
        flag("on", Some("MACHINE"), "another test machine"),
        flag("junit", Some("FILE"), "also write the results as JUnit XML"),
        flag("accept", None, "take the pictures that differ as they are drawn now"),
        flag("explore", Some("TIME"), "go on with the random tests for 60s, 5m or 1h"),
    ],
    words: &[],
    run: Some(test),
};

/// What the tests of an app that all passed were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ran {
    /// How many ran.
    tests: usize,
    /// How many of them ran on a machine.
    on_a_machine: usize,
    /// How many golden pictures the app has, which they compare.
    pictures: usize,
}

impl Ran {
    /// `62 tests, 31 pictures, 9 on the test machine`.
    #[must_use]
    pub fn in_words(self) -> String {
        let mut text = tests_in_words(self.tests);
        if self.pictures > 0 {
            let s = if self.pictures == 1 { "" } else { "s" };
            text.push_str(&format!(", {} picture{s}", self.pictures));
        }
        if self.on_a_machine > 0 {
            text.push_str(&format!(", {} on the test machine", self.on_a_machine));
        }
        text
    }
}

/// Runs every test of the app at hand, as `dukovo test` does.
///
/// # Errors
///
/// If one fails, or they cannot be run.
pub fn all(env: &Env) -> Result<Ran> {
    run_tests(env, &Given::default(), None)
}

fn test(env: &Env, given: &Given) -> Result<()> {
    let name = match given.operands.as_slice() {
        [] => None,
        [name] => Some(name.as_str()),
        [_, more, ..] => return Err(Error::new(format!("`{more}` is one word too many"))),
    };
    has_tests(env)?;
    if given.has("accept") {
        return pictures::accept(env, given, name, std::env::var_os("CI").is_some());
    }
    run_tests(env, given, name).map(drop)
}

/// Runs the tests whose names contain `name`, or all of them.
fn run_tests(env: &Env, given: &Given, name: Option<&str>) -> Result<Ran> {
    let time = given.value("explore").map(explore::time).transpose()?;
    let ready = work::ready(env)?;
    // A name of a machine that there is not is said before the tests run.
    let wanted = wanted(env, given, &ready.bundle.sdk, std::env::consts::OS)?;

    let began = Instant::now();
    let pictures = Pictures::of(&ready.package);
    pictures::forget(&pictures)?;
    let mut tests = ready.cargo().host("test");
    tests.envs([pictures.variable()]);
    let offers = offers::Tested::by(&mut tests, &ready)?;
    let keep = ready.cargo().folder();
    let explored = time.map(|_| explore::Explorers::new(&keep)).transpose()?;
    if let Some(explored) = &explored {
        tests.envs([explored.variable()]);
    }
    let mut results = host_tests(tests, name, &given.rest, |results, line| {
        hear(env, results, line, "here");
    })?;
    offers.end(env, &ready)?;
    if let (Some(time), Some(explored)) = (time, explored) {
        explore::go_on(env, &pictures, &keep, explored.all()?, time, &mut results)?;
    }
    let machine_tests: Vec<String> = results
        .cases
        .iter()
        .filter(|case| wants_a_dukovo(case))
        .map(|case| case.name.clone())
        .collect();
    let mut on_a_machine = 0;
    if !machine_tests.is_empty() {
        match wanted {
            Some(wanted) => {
                machine_tests_run(env, &ready, &wanted, &machine_tests, &given.rest, &mut results)?;
                on_a_machine = machine_tests.len();
            }
            None => env.say.news(
                Tone::Notice,
                "note",
                "there is no test machine on Dukovo: run these in the GitHub Action, or from \
                 another computer",
                &[],
            ),
        }
    }
    pictures::say(env, &pictures)?;
    report::leave("test", || Ok(json!(for_report(&results, on_a_machine, &pictures)?)))?;
    finish(env, given.value("junit"), name, &ready, &results, began.elapsed())?;
    let pictures = pictures.count().context(|| "counting the golden pictures".to_string())?;
    Ok(Ran { tests: results.count(Outcome::Passed), on_a_machine, pictures })
}

/// What the report of a job says of `results`, of which `on_a_dukovo` ran on
/// a machine, and of the pictures the tests left.
fn for_report(
    results: &Results,
    on_a_dukovo: usize,
    pictures: &Pictures,
) -> Result<report::Tested> {
    let failed = results.cases.iter().filter(|case| case.outcome == Outcome::Failed);
    let failed = failed.map(|case| report::FailedTest {
        name: shown(&case.name).to_string(),
        output: case.output.clone(),
    });
    let (count, differing) = pictures::for_report(pictures)?;
    Ok(report::Tested {
        passed: results.count(Outcome::Passed),
        on_a_dukovo,
        failed: failed.collect(),
        pictures: count,
        differing,
        is_fast: machine::is_fast(),
    })
}

/// Runs the tests of the app whose names contain `name`, or all of them, on
/// this computer alone, as a client of `dukovo mcp` asks: a test machine is
/// the person's to start, and what is sent to it is signed with their key.
///
/// # Errors
///
/// If a test fails, or the tests cannot be run.
pub fn on_this_computer(env: &Env, name: Option<&str>) -> Result<()> {
    has_tests(env)?;
    let ready = work::ready(env)?;
    let began = Instant::now();
    let pictures = Pictures::of(&ready.package);
    pictures::forget(&pictures)?;
    let mut tests = ready.cargo().host("test");
    // Without it DukUI's own test writes the app's missing `commands` files.
    tests.envs([pictures.variable()]).env("CI", "true");
    let results = host_tests(tests, name, &[], |results, line| hear(env, results, line, "here"))?;
    let there = results.cases.iter().filter(|case| wants_a_dukovo(case)).count();
    if there > 0 {
        let text = format!(
            "{} for a Dukovo did not run: `dukovo test` in a terminal runs them on a test machine",
            tests_in_words(there)
        );
        env.say.news(Tone::Notice, "note", &text, &[]);
    }
    pictures::say(env, &pictures)?;
    finish(env, None, name, &ready, &results, began.elapsed())
}

/// Says why a bundle of files cannot be tested.
fn has_tests(env: &Env) -> Result<()> {
    if Bundle::read(&work::app_folder(env)?)?.kind == Kind::Files {
        return Err(Error::new("a bundle of files has nothing to test")
            .hint("`dukovo check` says what is wrong with it."));
    }
    Ok(())
}

/// Whether `case` was ignored here since it is a test for a Dukovo.
fn wants_a_dukovo(case: &Case) -> bool {
    case.outcome == Outcome::Skipped && case.name.ends_with(ON_A_DUKOVO)
}

/// The test machine the tests that want a Dukovo run on, or none on a
/// computer that runs `system` and can have none.
fn wanted(env: &Env, given: &Given, sdk: &str, system: &str) -> Result<Option<Wanted>> {
    let mut name = None;
    if let Some(on) = given.value("on") {
        if machine::is_computer(&env.home, on)? {
            env.say.news(
                Tone::Notice,
                "note",
                "UI tests need the test machine, since a person's computer lets no program type \
                 for them.",
                &[],
            );
        } else if machine::has_test_machine(&env.home, sdk, on) {
            name = Some(on.to_string());
        } else {
            return Err(Error::new(format!("there is no machine `{on}`"))
                .hint("`dukovo machine list` shows them."));
        }
    }
    let wanted = Wanted { name, sdk: sdk.to_string(), headless: true, memory: None, cpus: None };
    Ok((system != "radix").then_some(wanted))
}

/// Runs `cargo test`, which is `cargo`, on this computer and has `hear` take
/// in what it says.
fn host_tests(
    mut cargo: std::process::Command,
    name: Option<&str>,
    words: &[String],
    mut hear: impl FnMut(&mut Results, &str),
) -> Result<Results> {
    cargo.arg("--no-fail-fast").args(name);
    // The SDK's toolchain is a nightly, which gives each test's time.
    cargo.args(["--", "-Zunstable-options", "--report-time"]).args(words);
    let mut child = cargo
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context(|| "running cargo".to_string())?;
    let out = child.stdout.take().ok_or_else(|| Error::new("cargo has no output"))?;
    let mut results = Results::default();
    each_line(out, |line| hear(&mut results, line))
        .context(|| "reading what `cargo test` wrote".to_string())?;
    let status = child.wait().context(|| "running cargo".to_string())?;
    if !status.success() && results.count(Outcome::Failed) == 0 {
        return Err(
            Error::new("the tests did not run to their end").hint("What Cargo said is above.")
        );
    }
    Ok(results)
}

/// A line of libtest without what would steer the terminal.
fn plain(line: &str) -> String {
    let parts: Vec<String> = line.split('\t').map(|part| printable(part, LINE_MOST)).collect();
    parts.join("\t")
}

/// Takes in a line of libtest, and shows it.
fn hear(env: &Env, results: &mut Results, line: &str, place: &str) {
    let line = plain(line);
    env.say.lines(&line.replace(ON_A_DUKOVO, ""));
    if let Some(case) = results.line(&line) {
        env.say.object(&json!({
            "kind": "test",
            "name": shown(&case.name),
            "result": case.outcome.word(),
            "seconds": case.seconds,
            "where": place,
        }));
    }
}

/// A test's name as a person wrote it.
fn shown(name: &str) -> &str {
    name.strip_suffix(ON_A_DUKOVO).unwrap_or(name)
}

/// Builds the tests for Dukovo and runs those of `names` on the test machine
/// `wanted`, started clean, and puts their results in place of the ignored
/// ones.
fn machine_tests_run(
    env: &Env,
    ready: &Ready,
    wanted: &Wanted,
    names: &[String],
    words: &[String],
    results: &mut Results,
) -> Result<()> {
    let key = key::get(env)?;
    packages::need(env, &ready.bundle.sdk, &[Part::Rust, Part::Machine])?;
    let staged = pack::stage_app(env, Profile::Run, For::Run)?;
    pack::sign(&staged.folder, key.secret(), times::now())?;
    let programs =
        ready.cargo().test_programs(Profile::Run, &|news| env.say.done("moved", news))?;
    let folder = staged.builds.join("test");
    let names_there = gather(&programs, &folder)?;

    machine::end_for_a_clean_start(&env.home, wanted)?;
    let machine = machine::open(env, wanted)?;
    let id = &ready.bundle.id;
    machine.send(&staged.folder, &format!("{THERE}/{id}"))?;
    machine.send(&folder, &format!("{THERE}/{id}-test"))?;
    env.say.news(
        Tone::Good,
        "testing",
        &format!("{} on {}", tests_in_words(names.len()), machine.name()),
        &[],
    );
    run_there(env, machine.as_ref(), id, &names_there, names, words, results)
}

/// Copies the test programs into `folder`, emptied first, and gives the
/// names they have there.
fn gather(programs: &[PathBuf], folder: &Path) -> Result<Vec<String>> {
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("emptying {}", folder.display()))?;
    }
    std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    programs
        .iter()
        .map(|program| {
            let name = program.file_name().and_then(|name| name.to_str());
            let name = name.ok_or_else(|| {
                Error::new(format!("{} is no program of a test", program.display()))
            })?;
            let copy = folder.join(name);
            std::fs::copy(program, &copy).context(|| format!("copying {}", program.display()))?;
            Ok(name.to_string())
        })
        .collect()
}

/// The shell script that runs the app of `id` from its folder, then the
/// tests `names` of each of `programs`, and ends the app. TERM, which Ctrl+C
/// sends it, ends the tests and the app: a shell heeds it while it waits,
/// so a test program runs beside it as the app does.
///
/// The trap comes after the app: a process that a shell with a trap starts
/// has that trap too until it runs its program, and a TERM that reached it
/// before then would end nothing.
fn script(id: &str, programs: &[String], names: &[String], words: &[String]) -> String {
    let quote = |word: &str| format!("'{}'", word.replace('\'', r"'\''"));
    let tests = format!("{THERE}/{id}-test");
    let named: Vec<String> = names.iter().chain(words).map(|name| quote(name)).collect();
    let named = named.join(" ");
    let mut text = format!(
        "bundle develop {THERE}/{id} >{tests}/develop.log 2>&1 &\n\
         app=$!\n\
         trap 'kill $app $tests 2>/dev/null; wait; exit 143' TERM\n\
         code=0\n\
         export DUKOVO_TEST_APP={id}{}\n",
        dkv::develop::SUFFIX
    );
    for program in programs {
        text.push_str(&format!(
            "{tests}/{} --test-threads 1 -Zunstable-options --report-time --ignored --exact \
             {named} & tests=$!; wait $tests || code=1\n",
            quote(program)
        ));
    }
    text.push_str(&format!(
        "kill $app 2>/dev/null\n\
         wait $app\n\
         [ $code = 0 ] || cat {tests}/develop.log >&2\n\
         exit $code"
    ));
    text
}

/// Runs the tests on `machine`, where the app and the programs are.
fn run_there(
    env: &Env,
    machine: &dyn Machine,
    id: &str,
    programs: &[String],
    names: &[String],
    words: &[String],
    results: &mut Results,
) -> Result<()> {
    results.forget(names);
    let mut there = Results::default();
    let (mut lines, mut errors) = (Lines::new(LINE_MOST), Lines::new(LINE_MOST));
    let mut error = |line: &str| {
        // Nobody reads it when standard error is closed.
        let _ = writeln!(std::io::stderr().lock(), "{}", printable(line, LINE_MOST));
    };
    let words = ["sh".to_string(), "-c".to_string(), script(id, programs, names, words)];
    let mut on_text = |stream, bytes: &[u8]| match stream {
        Stream::Out => lines.push(bytes, |line| hear(env, &mut there, line, "machine")),
        Stream::Err => errors.push(bytes, &mut error),
    };
    let code = machine.run(&words, &mut on_text, &mut machine::ctrl_c())?;
    errors.finish(&mut error);
    lines.finish(|line| hear(env, &mut there, line, "machine"));
    if machine.interrupted() {
        return Err(Error::new("the tests were stopped"));
    }
    // A test the machine never answered for has failed, whatever ended it.
    for name in names {
        if !there.cases.iter().any(|case| case.name == *name) {
            there.cases.push(Case {
                name: name.clone(),
                outcome: Outcome::Failed,
                seconds: None,
                output: format!("it did not run: the tests on the machine ended with {code}"),
            });
        }
    }
    let unexplained = code != 0 && there.count(Outcome::Failed) == 0;
    results.cases.append(&mut there.cases);
    if unexplained {
        return Err(Error::new(format!("the tests on {} ended with {code}", machine.name())));
    }
    Ok(())
}

fn tests_in_words(count: usize) -> String {
    if count == 1 { "1 test".to_string() } else { format!("{count} tests") }
}

/// Says what ran, how long it took and which tests were slowest, writes the
/// JUnit file `junit`, and ends with an error if a test failed.
fn finish(
    env: &Env,
    junit: Option<&str>,
    name: Option<&str>,
    ready: &Ready,
    results: &Results,
    took: Duration,
) -> Result<()> {
    if let Some(file) = junit {
        let path = env.here.join(file);
        let xml = results::junit(&ready.package.name, &results.cases, ON_A_DUKOVO);
        crate::outside::replace(&path, xml.as_bytes())?;
    }
    verdict(env, name, results, took.as_secs_f64())
}

/// Says what came of the tests whose names contain `name`, or of all. None at
/// all is not said to have passed.
fn verdict(env: &Env, name: Option<&str>, results: &Results, seconds: f64) -> Result<()> {
    if results.cases.is_empty() {
        if let Some(name) = name {
            return Err(Error::new(format!("no test has `{}` in its name", printable(name, 100))));
        }
        let text = "No tests yet. A function in src/ marked #[test] is one.";
        env.say.news(Tone::Notice, "note", text, &[("passed", json!(0))]);
        return Ok(());
    }
    summary(env, results, seconds);
    match results.count(Outcome::Failed) {
        0 => Ok(()),
        failed => Err(Error::new(format!("{} failed", tests_in_words(failed)))),
    }
}

/// Says what ran and how long it took.
fn summary(env: &Env, results: &Results, seconds: f64) {
    let (passed, failed) = (results.count(Outcome::Passed), results.count(Outcome::Failed));
    let skipped = results.count(Outcome::Skipped);
    let ran = passed + failed;
    let mut text = format!("{passed} of {}", tests_in_words(ran));
    if failed > 0 {
        let names: Vec<&str> = results
            .cases
            .iter()
            .filter(|case| case.outcome == Outcome::Failed)
            .map(|case| shown(&case.name))
            .collect();
        text = format!("{failed} of {}: {}", tests_in_words(ran), names.join(", "));
    }
    text.push_str(&format!(" in {seconds:.1} s"));
    if skipped > 0 {
        text.push_str(&format!(", {skipped} skipped"));
    }
    let (tone, state) = if failed > 0 { (Tone::Bad, "failed") } else { (Tone::Good, "passed") };
    env.say.news(
        tone,
        state,
        &text,
        &[("passed", json!(passed)), ("failed", json!(failed)), ("skipped", json!(skipped))],
    );
    let slowest: Vec<String> = results
        .slowest(SLOWEST)
        .into_iter()
        .map(|(name, seconds)| format!("{} {seconds:.2} s", shown(name)))
        .collect();
    if !slowest.is_empty() {
        env.say.news(Tone::Faint, "slowest", &slowest.join(", "), &[]);
    }
}

#[cfg(test)]
mod tests;
