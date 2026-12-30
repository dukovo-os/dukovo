// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::cli;
use crate::commands::COMMANDS;
use crate::home::Home;
use crate::machine::Stop;
use crate::outside::Scratch;
use crate::say::{Form, Say, hold};

pub(super) fn env(folder: &Scratch) -> Env {
    Env {
        say: Say::uncolored(Form::Lines),
        home: Home::in_folder(&folder.0),
        here: folder.0.clone(),
        package: None,
        confined: None,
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
    fn terminal(&self, _: &[String]) -> Result<i32> {
        unreachable!("nothing here runs in a terminal")
    }

    fn name(&self) -> &str {
        "the test machine"
    }

    fn is_test_machine(&self) -> bool {
        true
    }

    fn send(&self, _: &Path, _: &str) -> Result<u64> {
        Ok(0)
    }

    fn run(
        &self,
        words: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        _: &mut Stop,
    ) -> Result<i32> {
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
        lines[..2],
        [
            "bundle develop .cache/dukovo/org.example.notes \
             >.cache/dukovo/org.example.notes-test/develop.log 2>&1 &",
            "app=$!"
        ]
    );
    // A process that is started under a trap can miss a TERM.
    assert!(lines[2].starts_with("trap 'kill $app $tests "), "{script}");
    assert!(script.contains("DUKOVO_TEST_APP=org.example.notes.dev"), "{script}");
    assert!(
        lines[5].ends_with(
            "'notes-1f' --test-threads 1 -Zunstable-options --report-time --ignored --exact \
             'counts_there::on_a_dukovo' 'shows_there::on_a_dukovo' '--nocapture' \
             & tests=$!; wait $tests || code=1"
        ),
        "{script}"
    );
    assert!(lines[6].contains(r"/'it'\''s' "), "{script}");
    assert_eq!(lines.last(), Some(&"exit $code"));
}

/// A shell that runs the script in `folder`, with `bundle` and the program
/// of the tests, `test`, stood in for by scripts of their own.
#[cfg(unix)]
fn shell(folder: &Scratch, test: &str) -> std::process::Command {
    use crate::machine::testing::script as write_script;

    let tests = folder.0.join(".cache/dukovo/org.example.counter-test");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::create_dir_all(folder.0.join("path")).unwrap();
    write_script(
        &folder.0.join("path/bundle"),
        "trap 'echo stopped >>log; exit 0' TERM\necho started >>log\n\
         while :; do sleep 0.05; done\n",
    );
    write_script(
        &tests.join("counter-1f"),
        &format!("while [ ! -s log ]; do sleep 0.01; done\n{test}"),
    );
    let text = script("org.example.counter", &["counter-1f".into()], &["a".into()], &[]);
    let path = format!(
        "{}:{}",
        folder.0.join("path").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut shell = std::process::Command::new("sh");
    shell.args(["-c", &text]).current_dir(&folder.0).env("PATH", path);
    shell
}

#[cfg(unix)]
#[test]
fn a_shell_runs_the_script_and_ends_the_app_with_the_tests() {
    let folder = Scratch::new("test-script");
    let ran = shell(&folder, "echo \"$DUKOVO_TEST_APP $*\"\n").output().unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    let out = String::from_utf8_lossy(&ran.stdout);
    assert!(out.starts_with("org.example.counter.dev --test-threads 1 "), "{out}");
    assert_eq!(folder.text("log"), "started\nstopped\n");
    let ran = shell(&folder, "exit 101\n").output().unwrap();
    assert_eq!(ran.status.code(), Some(1), "a test program that failed");
}

#[cfg(unix)]
#[test]
fn ctrl_c_ends_the_tests_and_the_app_on_the_machine() {
    use std::io::{BufRead as _, BufReader};

    let folder = Scratch::new("test-stopped");
    let test = "trap 'echo ended >>log; exit 9' TERM\necho on\nwhile :; do sleep 0.05; done\n";
    let mut shell = shell(&folder, test).stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(shell.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line, "on\n");
    // As the shell around it does once Ctrl+C was pressed.
    let mut kill = std::process::Command::new("sh");
    let told = kill.args(["-c", "kill \"$0\"", &shell.id().to_string()]).status().unwrap();
    assert!(told.success());
    assert_eq!(shell.wait().unwrap().code(), Some(143));
    let log = folder.text("log");
    let mut log: Vec<&str> = log.lines().collect();
    log.sort_unstable();
    assert_eq!(log, ["ended", "started", "stopped"]);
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

pub(super) fn given(line: &str) -> Given {
    let line: Vec<String> = line.split_whitespace().map(String::from).collect();
    cli::read(COMMANDS, &line).unwrap().1
}

#[test]
fn files_have_nothing_to_test_and_no_sdk_is_fetched_to_say_so() {
    let folder = Scratch::new("test-files");
    folder.write(
        "bundle.toml",
        "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\nsdk = \"1.1\"\n",
    );
    let why = test(&env(&folder), &given("test")).unwrap_err();
    assert_eq!(why.message, "a bundle of files has nothing to test");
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

#[test]
fn no_test_at_all_is_not_said_to_have_passed() {
    let folder = Scratch::new("test-none");
    let env = env(&folder);
    let none = Results::default();
    let why = verdict(&env, Some("countr"), &none, 0.1).unwrap_err();
    assert_eq!(why.message, "no test has `countr` in its name");
    let (result, said) = hold(|| verdict(&env, None, &none, 0.1));
    result.unwrap();
    assert!(said.iter().any(|line| line.contains("No tests yet")), "{said:?}");
    assert!(!said.iter().any(|line| line.contains("passed")), "{said:?}");
}
