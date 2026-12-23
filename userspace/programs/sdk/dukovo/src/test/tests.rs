// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::cli;
use crate::commands::COMMANDS;
use crate::home::Home;
use crate::outside::Scratch;
use crate::say::{Form, Say, hold};

fn env(folder: &Scratch) -> Env {
    Env {
        say: Say::uncolored(Form::Lines),
        home: Home::in_folder(&folder.0),
        here: folder.0.clone(),
        package: None,
    }
}

/// A machine that says `out` when it is asked to run something.
struct Answers {
    out: &'static str,
    code: i32,
    asked: std::sync::Mutex<Vec<Vec<String>>>,
}

impl Answers {
    fn new(out: &'static str, code: i32) -> Answers {
        Answers { out, code, asked: std::sync::Mutex::default() }
    }
}

impl Machine for Answers {
    fn name(&self) -> &str {
        "the test machine"
    }

    fn is_test_machine(&self) -> bool {
        true
    }

    fn send(&self, _: &Path, _: &str) -> Result<u64> {
        Ok(0)
    }

    fn run(&self, words: &[String], hear: &mut dyn FnMut(Stream, &[u8])) -> Result<i32> {
        self.asked.lock().unwrap().push(words.to_vec());
        hear(Stream::Out, self.out.as_bytes());
        Ok(self.code)
    }

    fn interrupted(&self) -> bool {
        false
    }

    fn read(&self, _: &str, _: u64) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
}

/// The results of the host's tests: one that passed and two for the
/// machine.
fn of_the_host() -> Results {
    let mut results = Results::default();
    for line in [
        "test counts ... ok <0.001s>",
        "test counts_there::on_a_dukovo ... ignored, needs a Dukovo",
        "test shows_there::on_a_dukovo ... ignored, needs a Dukovo",
    ] {
        results.line(line);
    }
    results
}

fn names() -> Vec<String> {
    ["counts_there::on_a_dukovo", "shows_there::on_a_dukovo"].map(String::from).to_vec()
}

fn run_on(machine: &Answers, results: &mut Results) -> (Result<()>, Vec<String>) {
    let folder = Scratch::new("test-there");
    let env = env(&folder);
    let programs = ["counter-1f".to_string()];
    hold(|| run_there(&env, machine, "org.example.counter", &programs, &names(), &[], results))
}

#[test]
fn the_tests_on_the_machine_take_the_place_of_the_ignored_ones() {
    let machine = Answers::new(
        "test counts_there::on_a_dukovo ... ok <2.000s>\n\
         test shows_there::on_a_dukovo ... FAILED <1.000s>\n\
         \nfailures:\n\n---- shows_there::on_a_dukovo stdout ----\nno button\n",
        1,
    );
    let mut results = of_the_host();
    let (done, said) = run_on(&machine, &mut results);
    done.unwrap();
    assert_eq!(results.count(Outcome::Passed), 2);
    assert_eq!(results.count(Outcome::Failed), 1);
    assert_eq!(results.count(Outcome::Skipped), 0);
    assert!(said.contains(&"test counts_there ... ok <2.000s>".to_string()), "{said:?}");
    let asked = machine.asked.lock().unwrap();
    assert_eq!(&asked[0][..2], ["sh", "-c"]);
}

#[test]
fn a_test_the_machine_never_answers_for_has_failed() {
    let machine = Answers::new("test counts_there::on_a_dukovo ... ok <2.000s>\n", 139);
    let mut results = of_the_host();
    run_on(&machine, &mut results).0.unwrap();
    assert_eq!(results.count(Outcome::Failed), 1);
    let failed = results.cases.iter().find(|case| case.outcome == Outcome::Failed).unwrap();
    assert!(failed.output.contains("ended with 139"), "{}", failed.output);
}

#[test]
fn the_script_runs_the_app_then_each_program_and_ends_the_app() {
    let programs = ["notes-1f".to_string(), "it's".to_string()];
    let words = ["--nocapture".to_string()];
    let script = script("org.example.notes", &programs, &names(), &words);
    let lines: Vec<&str> = script.lines().collect();
    assert_eq!(
        lines[1],
        "bundle develop .cache/dukovo/org.example.notes <&3 \
         >.cache/dukovo/org.example.notes-test/develop.log 2>&1 &"
    );
    assert!(script.contains("DUKOVO_TEST_APP=org.example.notes.dev"), "{script}");
    assert!(
        lines[5].ends_with(
            "'notes-1f' --test-threads 1 -Zunstable-options --report-time --ignored --exact \
             'counts_there::on_a_dukovo' 'shows_there::on_a_dukovo' '--nocapture' || code=1"
        ),
        "{script}"
    );
    assert!(lines[6].contains(r"/'it'\''s' "), "{script}");
    assert_eq!(lines.last(), Some(&"exit $code"));
}

/// The script is one a shell runs: `bundle` and the programs are stood in
/// for by scripts of their own.
#[cfg(unix)]
#[test]
fn a_shell_runs_the_script_and_ends_the_app_with_the_tests() {
    use crate::machine::testing::script as write_script;

    let folder = Scratch::new("test-script");
    let tests = folder.0.join(".cache/dukovo/org.example.counter-test");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::create_dir_all(folder.0.join("path")).unwrap();
    write_script(
        &folder.0.join("path/bundle"),
        "echo started >>log\ntrap 'echo stopped >>log; exit 0' TERM\nsleep 30 & wait\n",
    );
    write_script(
        &tests.join("counter-1f"),
        "while [ ! -s log ]; do sleep 0.01; done\necho \"$DUKOVO_TEST_APP $*\"\n",
    );
    let text = script("org.example.counter", &["counter-1f".into()], &["a".into()], &[]);
    let path = format!(
        "{}:{}",
        folder.0.join("path").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let ran = std::process::Command::new("sh")
        .args(["-c", &text])
        .current_dir(&folder.0)
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    let out = String::from_utf8_lossy(&ran.stdout);
    assert!(out.starts_with("org.example.counter.dev --test-threads 1 "), "{out}");
    assert_eq!(folder.text("log"), "started\nstopped\n");
}

#[test]
fn the_summary_says_what_ran_how_long_and_the_slowest() {
    let folder = Scratch::new("test-summary");
    let env = env(&folder);
    let mut results = of_the_host();
    results.line("test slow ... ok <1.250s>");
    let ((), said) = hold(|| summary(&env, &results, 3.04));
    assert_eq!(said, ["passed   2 of 2 tests in 3.0 s, 2 skipped", "slowest  slow 1.25 s"]);
    results.line("test broken ... FAILED <0.001s>");
    let ((), said) = hold(|| summary(&env, &results, 3.04));
    assert_eq!(said[0], "failed   1 of 3 tests: broken in 3.0 s, 2 skipped");
}

fn given(line: &str) -> Given {
    let line: Vec<String> = line.split_whitespace().map(String::from).collect();
    cli::read(COMMANDS, &line).unwrap().1
}

#[test]
fn tests_that_type_run_on_a_test_machine_whatever_computer_is_named() {
    let folder = Scratch::new("test-wanted");
    let env = env(&folder);
    let mut asked = Vec::new();
    let mut of = |line: &str, system: &str| {
        let (wanted, said) = hold(|| wanted(&env, &given(line), "1.1", system));
        asked.extend(said);
        wanted
    };
    let wanted_here = of("test", "linux").unwrap().unwrap();
    assert_eq!((wanted_here.name, wanted_here.headless), (None, true));
    assert_eq!(of("test", "radix").unwrap(), None);
    assert_eq!(of("test --on desk", "linux").unwrap_err().message, "there is no machine `desk`");
    std::fs::create_dir_all(env.home.config()).unwrap();
    std::fs::write(
        env.home.config().join("machines.toml"),
        "[machines.desk]\naddress = \"alex@desk\"\n",
    )
    .unwrap();
    assert_eq!(of("test --on desk", "linux").unwrap().unwrap().name, None);
    let said = asked.join("\n");
    assert!(said.contains("UI tests need the test machine"), "{said}");
}
