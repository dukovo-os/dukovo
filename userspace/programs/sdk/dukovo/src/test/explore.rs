// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo test --explore 60s`: the tests that use the app at random
//! (`TestApp::explore`, DukUI 23.6) run again and again, each time with
//! another seed, until the time is over (design 9).
//!
//! Which tests those are they say themselves as `cargo test` runs them
//! ([`Explorers`]). [`go_on`] then keeps each core busy with one run of one
//! test, always of the test that had the least of the time so far, so that a
//! quick test and a slow one have as much of it. A test that failed is not
//! run again: what it wrote has the steps, and names its recording. The
//! test programs are copies, as a build that somebody starts meanwhile
//! replaces Cargo's own.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use app_build::{Context, Error, Result};
use app_watch::pictures::Pictures;
use app_watch::previews::{End, Program, Stop};
use dukui_render::kept::{EXPLORED, Explored};
use serde_json::json;

use crate::Env;
use crate::machine;
use crate::say::Tone;

use super::results::{Case, Outcome, Results};
use super::{plain, tests_in_words};

/// The variable with the seed a run begins with.
const SEED: &str = "DUKUI_EXPLORE_SEED";
/// The longest that random tests go on: a day.
const TIME_MOST: Duration = Duration::from_hours(24);
/// How much longer than the longest run so far one that has begun may take
/// once the time is over. One that failed looks for its fewest steps
/// meanwhile, which DukUI gives 20 seconds.
const LAST_RUNS: Duration = Duration::from_secs(30);
/// A run that takes longer hangs.
const RUN_MOST: Duration = Duration::from_mins(10);
/// How often the time that is left is shown, and Ctrl+C is heard.
const TICK: Duration = Duration::from_millis(200);

/// The time that `--explore` was given: `60s`, `5m` or `1h`.
pub fn time(given: &str) -> Result<Duration> {
    let read = || {
        let unit = given.chars().next_back()?;
        let seconds = match unit {
            's' => 1,
            'm' => 60,
            'h' => 60 * 60,
            _ => return None,
        };
        let count: u64 = given.strip_suffix(unit)?.parse().ok()?;
        Some(Duration::from_secs(count.checked_mul(seconds)?))
    };
    match read() {
        Some(time) if !time.is_zero() && time <= TIME_MOST => Ok(time),
        _ => Err(Error::new(format!("`{given}` is no time to explore for"))
            .hint("Write 60s, 5m or 1h, and a day (24h) at most.")),
    }
}

/// The folder where the tests that use the app at random say so.
#[derive(Debug)]
pub struct Explorers(PathBuf);

impl Explorers {
    /// An empty folder for it in `folder`.
    pub fn new(folder: &Path) -> Result<Explorers> {
        let folder = folder.join("explored");
        make_empty(&folder)?;
        Ok(Explorers(folder))
    }

    /// The variable, and its value, with which such a test says so.
    pub fn variable(&self) -> (&'static str, OsString) {
        (EXPLORED, self.0.clone().into_os_string())
    }

    /// Those that said so.
    pub fn all(&self) -> Result<Vec<Explored>> {
        Explored::all(&self.0).context(|| "reading which tests explore".to_string())
    }
}

/// Makes `folder`, which nothing is in then.
fn make_empty(folder: &Path) -> Result<()> {
    let making = || format!("making {}", folder.display());
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error).context(making),
        _ => fs::create_dir_all(folder).context(making),
    }
}

/// `tests` with their programs as copies in `folder`, by the names they
/// have.
fn copied(tests: Vec<Explored>, folder: &Path) -> Result<Vec<Explored>> {
    let mut copies = BTreeMap::new();
    let copy = |test: Explored| {
        let own = match copies.entry(test.program) {
            Entry::Occupied(copied) => PathBuf::clone(copied.get()),
            Entry::Vacant(program) => {
                let from = program.key();
                let own = folder.join(from.file_name().unwrap_or_default());
                fs::copy(from, &own).context(|| format!("copying {}", from.display()))?;
                program.insert(own).clone()
            }
        };
        Ok(Explored { program: own, ..test })
    };
    tests.into_iter().map(copy).collect()
}

/// Goes on for `time` with those of `tests` that did not fail in `results`,
/// and puts how long the longest run of each took and the failures they
/// found there. `keep` is `dukovo`'s folder in Cargo's.
pub fn go_on(
    env: &Env,
    pictures: &Pictures,
    keep: &Path,
    tests: Vec<Explored>,
    time: Duration,
    results: &mut Results,
) -> Result<()> {
    if tests.is_empty() {
        env.say.news(
            Tone::Notice,
            "note",
            "no test explores: one that calls `app.explore(Explore::steps(300))` does",
            &[],
        );
        return Ok(());
    }
    let failed = |one: &Explored| {
        let same = |case: &Case| case.name == one.test && case.outcome == Outcome::Failed;
        results.cases.iter().any(same)
    };
    let tests: Vec<Explored> = tests.into_iter().filter(|one| !failed(one)).collect();
    if tests.is_empty() {
        env.say.news(Tone::Notice, "note", "nothing explored: the tests that do failed", &[]);
        return Ok(());
    }
    let programs = keep.join("exploring");
    make_empty(&programs)?;
    let tests = copied(tests, &programs)?;
    let first = std::env::var(SEED).ok().and_then(|seed| seed.parse().ok());
    // A short number is easier to type again.
    let first = first.unwrap_or_else(|| RandomState::new().build_hasher().finish() >> 32);
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let words = format!("{} for {}", tests_in_words(tests.len()), in_words(time));
    env.say.done("exploring", &words);
    let mut ctrl_c = machine::ctrl_c();
    let exploring = Exploring::new(pictures, tests, first, time);
    let interrupted = exploring.run(env, cores, || ctrl_c.try_recv().is_ok())?;
    env.say.progress("");
    exploring.finish(env, results);
    // They are large. Those that stay go before the next time.
    let _ = fs::remove_dir_all(&programs);
    if interrupted { Err(Error::new("the tests were stopped")) } else { Ok(()) }
}

/// `time` as a person writes it.
fn in_words(time: Duration) -> String {
    match time.as_secs() {
        seconds if seconds % 3600 == 0 => format!("{} h", seconds / 3600),
        seconds if seconds % 60 == 0 && seconds > 60 => format!("{} min", seconds / 60),
        seconds => format!("{seconds} s"),
    }
}

/// Tests that run at random until a time is over.
struct Exploring<'a> {
    pictures: &'a Pictures,
    tests: Vec<Explored>,
    first: u64,
    time: Duration,
    /// [`LAST_RUNS`].
    last_runs: Duration,
    turns: Mutex<Turns>,
    began: Instant,
}

/// Whose turn it is.
#[derive(Debug)]
struct Turns {
    /// How each test has fared, by its place among the tests.
    fared: Vec<Fared>,
    /// The seed of the next run.
    seed: u64,
    /// Why no other run begins.
    over: Option<Over>,
}

/// Why what runs is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    /// The time is, and so is what a run may take beyond it.
    Time,
    /// Somebody interrupted it, or it cannot go on.
    Interrupted,
}

/// How a test has fared.
#[derive(Debug, Default)]
struct Fared {
    /// How many runs came to an end.
    runs: usize,
    /// How long those took.
    took: Duration,
    /// How long the longest of them took, if it did not fail.
    longest: Duration,
    /// When those that go on began.
    begun: Vec<(u64, Instant)>,
    /// The seed of a run that did not end in the time there was.
    stopped: Option<u64>,
    /// What its first run that failed wrote.
    failed: Option<String>,
}

impl Fared {
    /// How much of the time it has had.
    fn had(&self) -> Duration {
        self.begun.iter().map(|(_, began)| began.elapsed()).sum::<Duration>() + self.took
    }
}

impl Turns {
    /// The longest that a run of any test took.
    fn longest(&self) -> Duration {
        self.fared.iter().map(|fared| fared.longest).max().unwrap_or_default()
    }
}

/// A run that ended.
struct Ran {
    /// The test's place.
    which: usize,
    seed: u64,
    end: io::Result<End>,
    /// What libtest said of it.
    results: Results,
}

impl<'a> Exploring<'a> {
    fn new(
        pictures: &'a Pictures,
        tests: Vec<Explored>,
        first: u64,
        time: Duration,
    ) -> Exploring<'a> {
        let fared = tests.iter().map(|_| Fared::default()).collect();
        let turns = Turns { fared, seed: first, over: None };
        let (turns, began) = (Mutex::new(turns), Instant::now());
        Exploring { pictures, tests, first, time, last_runs: LAST_RUNS, turns, began }
    }

    fn turns(&self) -> MutexGuard<'_, Turns> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs the tests, `at_once` of them at a time, and says which fail.
    /// Gives whether `interrupted` ended it before its time.
    fn run(
        &self,
        env: &Env,
        at_once: usize,
        mut interrupted: impl FnMut() -> bool,
    ) -> Result<bool> {
        let stops: Vec<Stop> = (0..at_once).map(|_| Stop::default()).collect();
        let (sender, ran) = mpsc::channel();
        let this = self;
        thread::scope(|scope| {
            for stop in &stops {
                let sender = sender.clone();
                scope.spawn(move || this.worker(stop, &sender));
            }
            drop(sender);
            let end = |why| {
                this.turns().over = Some(why);
                stops.iter().for_each(Stop::stop);
            };
            let (mut done, mut over) = (Ok(false), false);
            // Those that end as they are stopped are heard too.
            loop {
                match ran.recv_timeout(TICK) {
                    Ok(ran) => {
                        if let Err(error) = this.ended(env, ran) {
                            (done, over) = (Err(error), true);
                            end(Over::Interrupted);
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return done,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if over {
                    continue;
                }
                let took = this.began.elapsed();
                if interrupted() {
                    (done, over) = (Ok(true), true);
                    end(Over::Interrupted);
                } else if took >= this.time + this.last_runs + this.turns().longest() {
                    over = true;
                    end(Over::Time);
                }
                let runs: usize = this.turns().fared.iter().map(|fared| fared.runs).sum();
                let left = this.time.saturating_sub(took).as_secs();
                env.say.progress(&format!("exploring: {runs} runs, {left} s left"));
            }
        })
    }

    /// Runs whichever test's turn it is, until there is none.
    fn worker(&self, stop: &Stop, sender: &Sender<Ran>) {
        while let Some((which, seed)) = self.next() {
            let mut results = Results::default();
            let test = &self.tests[which];
            let program = Program {
                path: test.program.clone(),
                project: self.pictures.project().to_path_buf(),
                resources: None,
            };
            let words = ["--exact", &test.test, "--include-ignored", "--test-threads", "1"];
            let mut variables = self.pictures.variables();
            variables.push((SEED, seed.to_string().into()));
            let end = program.run(&words, &variables, RUN_MOST, stop, |line| {
                results.line(&plain(line));
                true
            });
            if sender.send(Ran { which, seed, end, results }).is_err() {
                return;
            }
        }
    }

    /// The test that had the least of the time, by its place, and the seed
    /// for its next run. None once the time is over, or all have failed.
    fn next(&self) -> Option<(usize, u64)> {
        let mut turns = self.turns();
        if turns.over.is_some() || self.began.elapsed() >= self.time {
            return None;
        }
        let seed = turns.seed;
        let going = turns.fared.iter_mut().enumerate().filter(|(_, fared)| fared.failed.is_none());
        let (which, fared) = going.min_by_key(|(_, fared)| (fared.had(), fared.begun.len()))?;
        fared.begun.push((seed, Instant::now()));
        turns.seed = seed.wrapping_add(1);
        Some((which, seed))
    }

    /// Takes in how a run ended, and says so if it is the test's first that
    /// failed.
    fn ended(&self, env: &Env, ran: Ran) -> Result<()> {
        let Ran { which, seed, end, results } = ran;
        let test = &self.tests[which];
        let end = end.context(|| format!("running {}", test.program.display()))?;
        let mut turns = self.turns();
        let Turns { fared, over, .. } = &mut *turns;
        let fared = &mut fared[which];
        let begun = fared.begun.iter().position(|(begun, _)| *begun == seed);
        let took = begun.map_or(Duration::ZERO, |at| fared.begun.swap_remove(at).1.elapsed());
        fared.took += took;
        let not_ended = || format!("it had not ended after {}", in_words(took));
        let again = format!("{SEED}={seed} runs it again");
        let ran_none = results.cases.is_empty();
        let wrote = results.cases.into_iter().map(|case| case.output).collect::<String>();
        let why = match end {
            // Others of its runs did end, and long ago by now.
            End::Stopped if *over == Some(Over::Time) && fared.runs > 0 => {
                format!("{}: {again}\n", not_ended())
            }
            End::Stopped => {
                fared.stopped = Some(seed);
                return Ok(());
            }
            End::Ended { good: true, .. } if ran_none => {
                "its program ran no test of this name\n".to_owned()
            }
            End::Ended { good: true, .. } => {
                fared.runs += 1;
                fared.longest = took.max(fared.longest);
                return Ok(());
            }
            // It names the seed itself.
            End::Ended { .. } if wrote.contains(SEED) => wrote,
            End::Ended { said, .. } if wrote.is_empty() => {
                let said: Vec<String> = said.lines().map(plain).collect();
                format!("it ended the test program: {again}\n{}", said.join("\n"))
            }
            End::Ended { .. } => format!("{wrote}\n{again}\n"),
            End::Silent => format!("{}: {again}\n", not_ended()),
        };
        fared.runs += 1;
        if fared.failed.is_none() {
            env.say.progress("");
            let words = format!("{} with seed {seed}", test.test);
            env.say.news(
                Tone::Bad,
                "failed",
                &words,
                &[("name", json!(test.test)), ("seed", json!(seed)), ("output", json!(why))],
            );
            env.say.lines(&why);
            fared.failed = Some(why);
        }
        Ok(())
    }

    /// Says what was explored, and puts it in `results`.
    fn finish(self, env: &Env, results: &mut Results) {
        let took = self.began.elapsed();
        let turns = self.turns.into_inner().unwrap_or_else(PoisonError::into_inner);
        let runs: usize = turns.fared.iter().map(|fared| fared.runs).sum();
        let last = turns.seed.wrapping_sub(1);
        for (test, fared) in self.tests.iter().zip(turns.fared) {
            if fared.runs == 0 && turns.over != Some(Over::Interrupted) {
                let run = fared.stopped.map_or_else(String::new, |seed| {
                    format!(" (its run with {SEED}={seed} did not end)")
                });
                let words = format!("{} takes longer than that{run}: give it more time", test.test);
                env.say.news(Tone::Notice, "note", &words, &[]);
            }
            let Some(case) = results.cases.iter_mut().rfind(|case| case.name == test.test) else {
                continue;
            };
            let longest = fared.longest.as_secs_f64();
            case.seconds = Some(case.seconds.unwrap_or_default().max(longest));
            if let Some(why) = fared.failed {
                case.outcome = Outcome::Failed;
                case.output = why;
            }
        }
        let words = format!(
            "{} of {} in {:.0} s, seeds {} to {last}",
            if runs == 1 { "1 run".to_owned() } else { format!("{runs} runs") },
            tests_in_words(self.tests.len()),
            took.as_secs_f64(),
            self.first,
        );
        let fields = [
            ("runs", json!(runs)),
            ("tests", json!(self.tests.len())),
            ("seconds", json!(took.as_secs_f64())),
            ("seeds", json!([self.first, last])),
        ];
        env.say.news(Tone::Good, "explored", &words, &fields);
    }
}

#[cfg(test)]
mod tests {
    use app_build::cargo::Package;

    use super::*;
    use crate::outside::Scratch;
    use crate::say::hold;
    use crate::test::tests::env;

    /// Tests that this program, run by the tests below, has instead of an
    /// app's. They pass where nothing gives them a seed.
    mod stand_ins {
        use super::SEED;

        fn seed() -> Option<u64> {
            std::env::var(SEED).ok().map(|seed| seed.parse().unwrap())
        }

        #[test]
        fn passes() {}

        #[test]
        fn breaks_at_a_seed() {
            let seed = seed().unwrap_or_default();
            assert!(seed % 5 != 4, "broken with {seed}");
        }

        #[test]
        fn ends_the_program() {
            if seed().is_some() {
                std::process::exit(7);
            }
        }

        #[test]
        fn hangs_at_a_later_seed() {
            if seed().is_some_and(|seed| seed == 3) {
                std::thread::sleep(std::time::Duration::from_mins(5));
            }
        }

        #[test]
        fn never_ends() {
            if seed().is_some() {
                std::thread::sleep(std::time::Duration::from_mins(5));
            }
        }
    }

    fn pictures_of(folder: &Scratch) -> Pictures {
        Pictures::of(&Package {
            manifest: folder.0.join("Cargo.toml"),
            name: "notes".into(),
            program: "notes".into(),
            workspace: folder.0.clone(),
            target: folder.0.join("target"),
        })
    }

    fn stand_in(name: &str) -> Explored {
        let test = format!("test::explore::tests::stand_ins::{name}");
        Explored { program: std::env::current_exe().unwrap(), test }
    }

    /// The results `cargo test` had of `tests`.
    fn passed(tests: &[Explored]) -> Results {
        let mut results = Results::default();
        for one in tests {
            results.line(&format!("test {} ... ok <1.000s>", one.test));
        }
        results
    }

    /// Explores `names` for `time` from the seed 1 on two cores, and gives
    /// what it said and the results.
    fn explored(names: &[&str], time: Duration) -> (Vec<String>, Results) {
        let folder = Scratch::new(&format!("explore-{}", names[0]));
        let (env, pictures) = (env(&folder), pictures_of(&folder));
        let tests: Vec<Explored> = names.iter().map(|name| stand_in(name)).collect();
        let mut results = passed(&tests);
        let ((), said) = hold(|| {
            let exploring = Exploring::new(&pictures, tests, 1, time);
            assert!(!exploring.run(&env, 2, || false).unwrap());
            exploring.finish(&env, &mut results);
        });
        (said, results)
    }

    /// As [`explored`], with no more time for the last runs than the longest
    /// took, until the first of them has begun.
    fn explored_and_stopped(names: &[&str]) -> (Vec<String>, Results) {
        let folder = Scratch::new(&format!("explore-stopped-{}", names[0]));
        let (env, pictures) = (env(&folder), pictures_of(&folder));
        let tests: Vec<Explored> = names.iter().map(|name| stand_in(name)).collect();
        let mut results = passed(&tests);
        let ((), said) = hold(|| {
            let exploring = Exploring {
                last_runs: Duration::from_millis(500),
                ..Exploring::new(&pictures, tests, 1, Duration::from_secs(1))
            };
            assert!(!exploring.run(&env, 2, || false).unwrap());
            exploring.finish(&env, &mut results);
        });
        (said, results)
    }

    #[test]
    fn a_time_is_a_number_with_its_unit() {
        assert_eq!(time("60s").unwrap(), Duration::from_mins(1));
        assert_eq!(time("5m").unwrap(), Duration::from_mins(5));
        assert_eq!(time("24h").unwrap(), Duration::from_hours(24));
        for wrong in ["", "60", "s", "0s", "-1s", "1.5h", "25h", "1d", "99999999999999999999h", "é"]
        {
            let why = time(wrong).unwrap_err();
            assert_eq!(why.message, format!("`{wrong}` is no time to explore for"));
        }
        assert_eq!(in_words(Duration::from_secs(60)), "60 s");
        assert_eq!(in_words(Duration::from_mins(5)), "5 min");
        assert_eq!(in_words(Duration::from_hours(1)), "1 h");
    }

    #[test]
    fn a_test_goes_on_with_other_seeds_until_it_fails_and_the_first_failure_is_said() {
        let (said, results) = explored(&["breaks_at_a_seed"], Duration::from_mins(5));
        let name = stand_in("breaks_at_a_seed").test;
        assert_eq!(said[0], format!("failed   {name} with seed 4"));
        assert!(said[1].contains("broken with 4"), "{said:?}");
        assert!(said[1].ends_with("\nDUKUI_EXPLORE_SEED=4 runs it again\n"), "{said:?}");
        let last = said.last().unwrap();
        assert!(last.starts_with("explored ") && last.contains(" of 1 test in "), "{last}");
        assert!(last.contains(" s, seeds 1 to "), "{last}");
        assert_eq!(said.len(), 3, "{said:?}");
        let case = &results.cases[0];
        assert_eq!((case.outcome, &case.output), (Outcome::Failed, &said[1]));
    }

    #[test]
    fn a_test_is_as_slow_as_its_longest_run_however_many_there_were() {
        let folder = Scratch::new("explore-longest");
        let pictures = pictures_of(&folder);
        let tests = vec![stand_in("passes"), stand_in("never_ends")];
        let mut results = passed(&tests);
        let exploring = Exploring::new(&pictures, tests, 1, Duration::ZERO);
        for (fared, longest) in exploring.turns().fared.iter_mut().zip([500, 4_000]) {
            let longest = Duration::from_millis(longest);
            *fared = Fared { runs: 9, took: longest * 8, longest, ..Fared::default() };
        }
        let ((), _) = hold(|| exploring.finish(&env(&folder), &mut results));
        let took: Vec<_> = results.cases.iter().map(|case| case.seconds).collect();
        assert_eq!(took, [Some(1.0), Some(4.0)], "the first took 1 s when it was run alone");
    }

    #[test]
    fn a_program_that_ends_with_its_test_is_a_failure_too() {
        let (said, results) = explored(&["ends_the_program"], Duration::from_mins(5));
        assert!(said[1].starts_with("it ended the test program: DUKUI_EXPLORE_SEED="), "{said:?}");
        assert_eq!(results.cases[0].outcome, Outcome::Failed);
    }

    #[test]
    fn the_next_run_is_of_the_test_that_had_the_least_of_the_time() {
        let folder = Scratch::new("explore-shares");
        let pictures = pictures_of(&folder);
        let tests = vec![stand_in("passes"), stand_in("takes_long"), stand_in("never_ends")];
        let exploring = Exploring::new(&pictures, tests, 7, Duration::from_hours(1));
        // None has had any: each begins once.
        let begun: Vec<_> = (0..3).map(|_| exploring.next().unwrap()).collect();
        assert_eq!(begun, [(0, 7), (1, 8), (2, 9)]);
        let has = |took: [u64; 3]| {
            let mut turns = exploring.turns();
            for (fared, took) in turns.fared.iter_mut().zip(took) {
                *fared = Fared { took: Duration::from_mins(took), ..Fared::default() };
            }
        };
        has([2, 1, 3]);
        assert_eq!(exploring.next(), Some((1, 10)));
        has([2, 4, 3]);
        assert_eq!(exploring.next(), Some((0, 11)));
        // What a run that goes on has had counts too.
        let since = Instant::now().checked_sub(Duration::from_mins(5)).unwrap();
        exploring.turns().fared[0].begun = vec![(11, since)];
        assert_eq!(exploring.next(), Some((2, 12)));
        // One that failed has no more turns.
        has([1, 2, 3]);
        exploring.turns().fared[0].failed = Some("it broke".into());
        assert_eq!(exploring.next(), Some((1, 13)));
    }

    #[test]
    fn a_run_that_does_not_end_as_the_others_did_is_a_failure() {
        let (said, results) = explored_and_stopped(&["hangs_at_a_later_seed"]);
        let name = stand_in("hangs_at_a_later_seed").test;
        assert_eq!(said[0], format!("failed   {name} with seed 3"));
        assert!(said[1].starts_with("it had not ended after "), "{said:?}");
        assert!(said[1].ends_with(" s: DUKUI_EXPLORE_SEED=3 runs it again\n"), "{said:?}");
        assert_eq!(results.cases[0].outcome, Outcome::Failed);
    }

    #[test]
    fn a_test_of_which_no_run_ended_needs_more_time() {
        let (said, results) = explored_and_stopped(&["never_ends"]);
        let words = "never_ends takes longer than that (its run with DUKUI_EXPLORE_SEED=";
        assert!(said[0].contains(words), "{said:?}");
        assert!(said[0].ends_with(" did not end): give it more time"), "{said:?}");
        assert_eq!(results.cases[0].outcome, Outcome::Passed);
    }

    #[test]
    fn a_test_that_is_not_there_is_no_run_that_ended_well() {
        let (said, _) = explored(&["is_not_there"], Duration::from_mins(5));
        assert_eq!(said[1], "its program ran no test of this name\n");
    }

    #[test]
    fn the_programs_are_copies_one_of_each() {
        let folder = Scratch::new("explore-copies");
        let programs = folder.0.join("programs");
        let copies = folder.0.join("copies");
        make_empty(&programs).unwrap();
        make_empty(&copies).unwrap();
        let program = programs.join("notes-1f");
        fs::write(&program, "one").unwrap();
        let test = |test: &str| Explored { program: program.clone(), test: test.into() };
        let tests = copied(vec![test("a"), test("b")], &copies).unwrap();
        fs::write(&program, "the next build").unwrap();
        let own = copies.join("notes-1f");
        let own = |test: &str| Explored { program: own.clone(), test: test.into() };
        assert_eq!(tests, [own("a"), own("b")]);
        assert_eq!(fs::read_to_string(&tests[0].program).unwrap(), "one");
    }

    #[test]
    fn whoever_interrupts_it_ends_what_runs() {
        let folder = Scratch::new("explore-interrupted");
        let (env, pictures) = (env(&folder), pictures_of(&folder));
        let tests = vec![stand_in("never_ends")];
        let mut results = passed(&tests);
        let exploring = Exploring::new(&pictures, tests, 1, Duration::from_hours(1));
        let (interrupted, said) = hold(|| {
            let interrupted = exploring.run(&env, 2, || true).unwrap();
            exploring.finish(&env, &mut results);
            interrupted
        });
        assert!(interrupted);
        assert!(said[0].starts_with("explored 0 runs of 1 test in "), "{said:?}");
        assert_eq!(results.cases[0].outcome, Outcome::Passed);
    }

    #[test]
    fn a_test_that_failed_already_is_not_explored() {
        let folder = Scratch::new("explore-failed");
        let (env, pictures) = (env(&folder), pictures_of(&folder));
        let mut results = Results::default();
        let mut go = |tests: Vec<Explored>| {
            for one in &tests {
                results.line(&format!("test {} ... FAILED <1.000s>", one.test));
            }
            let time = Duration::from_mins(1);
            hold(|| go_on(&env, &pictures, &folder.0, tests, time, &mut results).unwrap()).1
        };
        assert!(go(Vec::new())[0].starts_with("note     no test explores: "));
        let said = go(vec![stand_in("passes")]);
        assert_eq!(said, ["note     nothing explored: the tests that do failed"]);
    }

    #[test]
    fn the_folder_where_tests_say_that_they_explore_begins_empty() {
        let folder = Scratch::new("explore-explorers");
        let explorers = Explorers::new(&folder.0).unwrap();
        let (name, value) = explorers.variable();
        assert_eq!(name, EXPLORED);
        stand_in("passes").write(Path::new(&value)).unwrap();
        assert_eq!(explorers.all().unwrap(), [stand_in("passes")]);
        assert_eq!(Explorers::new(&folder.0).unwrap().all().unwrap(), []);
    }
}
