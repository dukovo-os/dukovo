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
//! run again: what it wrote has the steps, and names its recording.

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
/// How long a run that has begun may take to end once the time is over. One
/// that failed looks for its fewest steps meanwhile, which DukUI gives 20
/// seconds.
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
        let making = || format!("making {}", folder.display());
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(error).context(making);
            }
            _ => fs::create_dir_all(&folder).context(making)?,
        }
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

/// Goes on for `time` with those of `tests` that did not fail in `results`,
/// and puts the time they took and the failures they found there.
pub fn go_on(
    env: &Env,
    pictures: &Pictures,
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
    /// No other run begins.
    over: bool,
}

/// How a test has fared.
#[derive(Debug, Default)]
struct Fared {
    /// How many runs came to an end.
    runs: usize,
    /// How long those took.
    took: Duration,
    /// When those that go on began.
    begun: Vec<(u64, Instant)>,
    /// What its first run that failed wrote.
    failed: Option<String>,
}

impl Fared {
    /// How much of the time it has had.
    fn had(&self) -> Duration {
        self.begun.iter().map(|(_, began)| began.elapsed()).sum::<Duration>() + self.took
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
        let turns = Mutex::new(Turns { fared, seed: first, over: false });
        Exploring { pictures, tests, first, time, turns, began: Instant::now() }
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
            let end = || {
                this.turns().over = true;
                stops.iter().for_each(Stop::stop);
            };
            let (mut done, mut over) = (Ok(false), false);
            // Those that end as they are stopped are heard too.
            loop {
                match ran.recv_timeout(TICK) {
                    Ok(ran) => {
                        if let Err(error) = this.ended(env, ran) {
                            (done, over) = (Err(error), true);
                            end();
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
                    end();
                } else if took >= this.time + LAST_RUNS {
                    over = true;
                    end();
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
        if turns.over || self.began.elapsed() >= self.time {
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
        let fared = &mut turns.fared[which];
        if let Some(place) = fared.begun.iter().position(|(begun, _)| *begun == seed) {
            fared.took += fared.begun.swap_remove(place).1.elapsed();
        }
        let again = format!("{SEED}={seed} runs it again");
        let wrote = results.cases.into_iter().map(|case| case.output).collect::<String>();
        let why = match end {
            // It never came to an end.
            End::Stopped => return Ok(()),
            End::Ended { good: true, .. } => {
                fared.runs += 1;
                return Ok(());
            }
            // It names the seed itself.
            End::Ended { .. } if wrote.contains(SEED) => wrote,
            End::Ended { said, .. } if wrote.is_empty() => {
                let said: Vec<String> = said.lines().map(plain).collect();
                format!("it ended the test program: {again}\n{}", said.join("\n"))
            }
            End::Ended { .. } => format!("{wrote}\n{again}\n"),
            End::Silent => format!("it had not ended after {}: {again}\n", in_words(RUN_MOST)),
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
            if fared.runs == 0 {
                let words = format!("{} takes longer than that: give it more time", test.test);
                env.say.news(Tone::Notice, "note", &words, &[]);
            }
            let Some(case) = results.cases.iter_mut().rfind(|case| case.name == test.test) else {
                continue;
            };
            case.seconds = Some(case.seconds.unwrap_or_default() + fared.took.as_secs_f64());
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
        #[ignore = "slow"]
        fn takes_long() {
            if seed().is_some() {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        }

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
        assert!(case.seconds.unwrap() > 1.0, "the time it explored is added");
    }

    #[test]
    fn a_program_that_ends_with_its_test_is_a_failure_too() {
        let (said, results) = explored(&["ends_the_program"], Duration::from_mins(5));
        assert!(said[1].starts_with("it ended the test program: DUKUI_EXPLORE_SEED="), "{said:?}");
        assert_eq!(results.cases[0].outcome, Outcome::Failed);
    }

    #[test]
    fn a_quick_test_and_a_slow_one_have_as_much_of_the_time() {
        let folder = Scratch::new("explore-shares");
        let (env, pictures) = (env(&folder), pictures_of(&folder));
        let tests = vec![stand_in("passes"), stand_in("takes_long")];
        let exploring = Exploring::new(&pictures, tests, 1, Duration::from_secs(2));
        exploring.run(&env, 2, || false).unwrap();
        let turns = exploring.turns();
        let [quick, slow] = &turns.fared[..] else { panic!("{turns:?}") };
        assert!(quick.runs > slow.runs && slow.runs > 0, "{turns:?}");
        let apart = quick.took.abs_diff(slow.took);
        assert!(apart < Duration::from_millis(1500), "{turns:?}");
        assert_eq!(turns.seed, 1 + (quick.runs + slow.runs) as u64, "no seed runs twice");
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
        assert!(said[0].ends_with("never_ends takes longer than that: give it more time"));
        assert!(said[1].starts_with("explored 0 runs of 1 test in "), "{said:?}");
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
            hold(|| go_on(&env, &pictures, tests, time, &mut results).unwrap()).1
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
