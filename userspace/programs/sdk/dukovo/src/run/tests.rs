// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::Mutex;

use dkv::develop::{News, Refused};

use super::*;
use crate::cli;
use crate::commands::COMMANDS;
use crate::home::Home;
use crate::machine::testing::{Folder, Script, Server, client_of};
use crate::machine::{Stop, Stream};
use crate::say::{Form, Say, hold};

const THERE_OF_APP: &str = ".cache/dukovo/org.example.counter";

/// A developer's computer with a signed bundle folder and Cargo's target
/// folder, and the server of the machine beside it.
pub(super) struct Bench {
    pub(super) folder: Folder,
    pub(super) env: Env,
    server: Server,
}

impl Bench {
    pub(super) fn new(name: &str) -> Bench {
        let folder = Folder::new(name);
        let env = Env {
            say: Say::uncolored(Form::Lines),
            home: Home::in_folder(&folder.path().join("home")),
            here: folder.path().to_path_buf(),
            package: None,
            confined: None,
        };
        let bundle = folder.path().join("bundle");
        std::fs::create_dir_all(bundle.join("bin")).unwrap();
        let manifest =
            manifest::bundle::template("org.example.counter", "Counter", "Example", "MIT");
        std::fs::write(bundle.join("manifest.json"), manifest).unwrap();
        std::fs::write(bundle.join("bin/counter"), "#!/bin/sh\n").unwrap();
        pack::sign(&bundle, key::get(&env).unwrap().secret(), 0).unwrap();
        let server = Server::start(folder.path().join("guest"));
        Bench { folder, env, server }
    }

    pub(super) fn app(&self, kind: Kind) -> App {
        App {
            folder: self.folder.path().join("bundle"),
            id: "org.example.counter".into(),
            name: "Counter".into(),
            version: "0.1.0".into(),
            sdk: "1.1".into(),
            kind,
            program: None,
            target: self.folder.path().join("target"),
            asked: Some(Vec::new()),
            what: FromFolder::Build,
        }
    }

    /// Runs the bundle on the server, which answers `command` with `script`,
    /// and gives what was said.
    fn run(
        &self,
        kind: Kind,
        options: &Options<'_>,
        command: &str,
        script: Script,
    ) -> (Result<Option<u8>>, Vec<String>) {
        self.server.script(command, script);
        let machine = machine::stand_in(client_of(&self.server, &self.folder), "alex@desk");
        hold(|| {
            let app = self.app(kind);
            develop(&self.env, machine.as_ref(), &app, options, self.making()).map(|ran| ran.code)
        })
    }

    pub(super) fn making(&self) -> File {
        making(&self.env, "org.example.counter").unwrap()
    }

    pub(super) fn kept(&self, name: &str) -> PathBuf {
        self.folder.path().join("target/dukovo").join(name)
    }

    pub(super) fn reports(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.kept("")).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.starts_with("report-")).collect()
    }
}

/// What runs an app with a window.
fn plain_command() -> String {
    format!("env DUKUI_TELL=1 bundle develop {THERE_OF_APP} --news")
}

fn script(news: &[News], code: u32) -> Script {
    let out: String = news.iter().flat_map(|news| [news.line(), "\n".to_string()]).collect();
    Script { out: out.into_bytes(), err: Vec::new(), code: Some(code) }
}

pub(super) fn started() -> News {
    News::Started {
        id: "org.example.counter.dev".into(),
        name: "Counter".into(),
        version: "0.1.0".into(),
        process: None,
    }
}

pub(super) fn ended(code: i32, why: Option<&str>) -> News {
    News::Ended {
        code,
        why: why.map(String::from),
        frames: Vec::new(),
        refused: Vec::new(),
        used: vec!["display".into()],
    }
}

pub(super) fn without_times(said: &[String]) -> Vec<&str> {
    let time = |line: &str| line.len() > 10 && line.as_bytes()[2] == b':';
    said.iter().map(|line| if time(line) { &line[10..] } else { line.as_str() }).collect()
}

#[test]
fn an_app_is_sent_run_and_followed_to_its_advice() {
    let bench = Bench::new("run-whole");
    let refusal = News::Refused(Refused {
        permission: Some("network.outbound".into()),
        what: "connect to sync.example.org, port 443".into(),
        asked: false,
        frames: Vec::new(),
    });
    let news = [
        started(),
        News::Err { text: "dukovo-shown: {\"after_ms\":41,\"width\":760,\"height\":480}\n".into() },
        News::Out { text: "Count: 0\n".into() },
        refusal,
        ended(0, None),
    ];
    let (code, said) =
        bench.run(Kind::App, &Options::default(), &plain_command(), script(&news, 0));
    assert_eq!(code.unwrap(), None);
    assert_eq!(bench.server.commands(), [plain_command()]);
    let sent = bench.server.path(THERE_OF_APP);
    dkv::signed::check_folder(&sent).unwrap();
    let said = without_times(&said);
    assert_eq!(
        said[..4],
        [
            "running  org.example.counter on alex@desk. Ctrl+C stops it",
            "window open, 760 by 480, first frame after 41 ms",
            "Count: 0",
            "refused: network.outbound, connect to sync.example.org, port 443",
        ]
    );
    let advice = said[4..].join("\n");
    assert!(advice.contains("Counter was refused 1 thing it did not ask for"), "{advice}");
    assert!(advice.contains("dukovo permissions add network.outbound --why"), "{advice}");
    let kept = Advice::read(bench.folder.path(), Some(&bench.folder.path().join("target")))
        .unwrap()
        .unwrap();
    assert_eq!(kept.refusals.len(), 1);
    assert_eq!(kept.runs.len(), 1);
    assert_eq!(kept.runs[0].used, ["display"]);
}

#[test]
fn an_app_that_ends_badly_says_why_exits_with_1_and_leaves_a_report() {
    let bench = Bench::new("run-bad");
    let news = [
        started(),
        News::Out { text: "loading\n".into() },
        ended(101, Some("panicked: no notes\nthe second line")),
    ];
    let (code, said) =
        bench.run(Kind::App, &Options::default(), &plain_command(), script(&news, 101));
    assert_eq!(code.unwrap(), Some(1));
    let said = said.join("\n");
    assert!(said.contains("Counter 0.1.0 with code 101: panicked: no notes"), "{said}");
    let reports = bench.reports();
    assert_eq!(reports.len(), 1, "{reports:?}");
    let report = std::fs::read_to_string(bench.kept(&reports[0])).unwrap();
    assert!(report.contains("on alex@desk, SDK 1.1"), "{report}");
    assert!(report.contains("the second line") && report.contains("loading"), "{report}");
}

#[test]
fn an_app_that_never_started_is_an_error_that_names_the_machine() {
    let bench = Bench::new("run-refused");
    let script = Script {
        out: Vec::new(),
        err: b"bundle: alex is not signed in at this computer\n".to_vec(),
        code: Some(1),
    };
    let (result, _) = bench.run(Kind::App, &Options::default(), &plain_command(), script);
    let error = result.unwrap_err();
    assert_eq!(error.message, "the app did not start on alex@desk");
    assert!(!bench.kept("advice.json").exists());
}

#[test]
fn a_package_that_the_developer_did_not_sign_runs_apart_from_their_own_build() {
    let bench = Bench::new("run-package");
    let there = format!("{THERE_OF_APP}.dev-package");
    let command = format!("env DUKUI_TELL=1 bundle develop {there} --news --package");
    let run = |script| {
        bench.server.script(&command, script);
        let machine = machine::stand_in(client_of(&bench.server, &bench.folder), "alex@desk");
        let app = App { what: FromFolder::Package, ..bench.app(Kind::App) };
        hold(|| develop(&bench.env, machine.as_ref(), &app, &Options::default(), bench.making())).0
    };
    assert_eq!(run(script(&[started(), ended(0, None)], 0)).unwrap().code, None);
    assert_eq!(bench.server.commands(), [command.as_str()]);
    assert!(bench.server.path(&there).is_dir());
    assert!(!bench.server.path(THERE_OF_APP).exists(), "the build there stays as it is");

    // One that does not start for a reason of its own says that by itself.
    let says = |err: &str| Script { out: Vec::new(), err: err.into(), code: Some(1) };
    let error = run(says("bundle: alex is not signed in at this computer\n")).unwrap_err();
    assert_eq!(error.hint, None);
    let error = run(says("bundle: Usage: bundle new ID\n       bundle list\n")).unwrap_err();
    assert!(error.hint.unwrap().contains("`system-update` there"));
}

#[test]
fn a_command_with_words_gives_its_own_code_and_no_report() {
    let bench = Bench::new("run-command");
    let words = vec!["--verbose".to_string(), "a b".to_string()];
    let options = Options { words: &words, ..Options::default() };
    let command = format!("bundle develop {THERE_OF_APP} --news -- --verbose 'a b'");
    let news = [started(), News::Out { text: "found nothing\n".into() }, ended(3, None)];
    let (code, said) = bench.run(Kind::Command, &options, &command, script(&news, 3));
    assert_eq!(code.unwrap(), Some(3));
    assert_eq!(said[0], "found nothing");
    assert!(
        !bench
            .kept("")
            .read_dir()
            .unwrap()
            .any(|entry| { entry.unwrap().file_name().to_string_lossy().starts_with("report-") })
    );
}

#[test]
fn a_service_that_fails_is_a_bad_end_and_a_command_that_finds_nothing_is_not() {
    let news = [started(), News::Out { text: "8080 is taken\n".into() }, ended(3, None)];
    for (kind, code, reports, first) in [
        (Kind::Service, Some(1), 1, "running  org.example.counter on alex@desk. Ctrl+C stops it"),
        (Kind::Command, Some(3), 0, "8080 is taken"),
    ] {
        let bench = Bench::new("run-kinds");
        let command = format!("bundle develop {THERE_OF_APP} --news");
        let ran = bench.run(kind, &Options::default(), &command, script(&news, 3));
        assert_eq!(ran.0.unwrap(), code, "{kind:?}");
        assert_eq!(bench.reports().len(), reports, "{kind:?}");
        assert_eq!(without_times(&ran.1)[0], first);
    }
}

#[test]
fn one_run_of_an_app_makes_and_sends_it_at_a_time() {
    let bench = Bench::new("run-lock");
    let first = bench.making();
    std::thread::scope(|scope| {
        let second = scope.spawn(|| hold(|| drop(bench.making())).1);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!second.is_finished(), "it waits for the first");
        making(&bench.env, "org.example.other").expect("another app does not wait");
        drop(first);
        let said = second.join().unwrap().join("\n");
        assert!(said.contains("another `dukovo run` of this app"), "{said}");
    });
}

#[test]
fn what_the_line_asks_reaches_bundle_develop_in_its_order() {
    let bench = Bench::new("run-options");
    let notes = bench.folder.path().join("a note.txt");
    std::fs::write(&notes, "text").unwrap();
    let options =
        Options { fresh: true, release_id: true, open: vec![notes], ..Options::default() };
    let command = format!(
        "env DUKUI_TELL=1 bundle develop {THERE_OF_APP} --news --fresh --open \
         '{THERE_OF_APP}-open/a note.txt' --release-id"
    );
    let (code, _) = bench.run(Kind::App, &options, &command, script(&[started()], 0));
    assert_eq!(code.unwrap(), None);
    assert_eq!(bench.server.commands(), [command]);
    let sent = bench.server.path(&format!("{THERE_OF_APP}-open/a note.txt"));
    assert_eq!(std::fs::read_to_string(sent).unwrap(), "text");
}

#[test]
fn an_app_that_runs_in_this_terminal_is_given_text_and_no_news_is_asked() {
    let bench = Bench::new("run-text");
    let words = ["big board".to_string()];
    let options = Options { text: true, no_color: true, words: &words, ..Options::default() };
    let command = format!("env NO_COLOR=1 bundle develop {THERE_OF_APP} -- --text 'big board'");
    let (code, _) = bench.run(Kind::App, &options, &command, Script::ok(""));
    assert_eq!(code.unwrap(), None);
    assert_eq!(bench.server.commands(), [command]);
    let options = Options { text: true, ..Options::default() };
    let command = format!("bundle develop {THERE_OF_APP} -- --text");
    let script = Script { out: Vec::new(), err: Vec::new(), code: Some(3) };
    let (code, _) = bench.run(Kind::App, &options, &command, script);
    assert_eq!(code.unwrap(), Some(3));
}

#[test]
fn text_is_refused_where_bundle_toml_does_not_say_the_app_works_in_a_terminal() {
    let bench = Bench::new("run-text-refused");
    let write = |more: &str| {
        let text = format!(
            "id = \"org.example.counter\"\nname = \"Counter\"\nicon = \"x\"\nsdk = \"1.1\"\n{more}"
        );
        std::fs::write(bench.folder.path().join("bundle.toml"), text).unwrap();
        std::fs::write(
            bench.folder.path().join("Cargo.toml"),
            "[package]\nname = \"counter\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
    };
    write("");
    let why = drive(&bench.env, &given("run --text")).unwrap_err();
    assert!(why.message.starts_with("--text runs an app that works in a terminal"), "{why}");
    assert!(why.hint.unwrap().ends_with("[app]\nterminal = true"));
    write("kind = \"command\"\n");
    let why = drive(&bench.env, &given("run --text")).unwrap_err();
    assert!(why.hint.unwrap().starts_with("A command runs in a terminal"));
    let why = drive(&bench.env, &given("run --text --watch")).unwrap_err();
    assert!(why.message.ends_with("does not go with --watch"), "{why}");
    let why = drive(&bench.env, &given("run --text a.dkv")).unwrap_err();
    assert!(why.message.ends_with("is given no file"), "{why}");
}

#[test]
fn an_app_is_asked_for_a_recording_when_its_next_version_follows() {
    let given = |line: &str| {
        let words: Vec<String> = line.split(' ').map(String::from).collect();
        cli::read(COMMANDS, &words).unwrap().1
    };
    let bench = Bench::new("run-asks");
    let asks = |line: &str, kind, goes_on| {
        Options::of(&bench.env, &given(line)).unwrap().asks(kind, goes_on)
    };
    assert_eq!(asks("run --watch", Kind::App, false), ["DUKUI_RECORD=1", "DUKUI_TELL=1"]);
    assert_eq!(asks("run --watch", Kind::App, true), ["DUKUI_RECORD=next", "DUKUI_TELL=1"]);
    assert_eq!(asks("run --watch", Kind::Command, false), [""; 0]);
    assert_eq!(asks("run", Kind::App, false), ["DUKUI_TELL=1"]);
}

#[test]
fn an_app_is_traced_to_its_bad_end_with_the_data_that_was_asked_for() {
    let bench = Bench::new("run-traced");
    let whole = trace_model::sample::bytes();
    let whole = whole.strip_prefix(dkv::trace::HEAD).unwrap();
    let mut out = Vec::new();
    for piece in [&started().line(), "\n"] {
        out.extend_from_slice(piece.as_bytes());
    }
    out.extend(whole.chunks(4096).flat_map(dkv::develop::between_lines));
    out.extend_from_slice(ended(101, Some("it panicked")).line().as_bytes());
    out.push(b'\n');
    let command = format!("{} --trace --data", plain_command());
    bench.server.script(&command, Script { out, err: Vec::new(), code: Some(101) });
    let machine = machine::stand_in(client_of(&bench.server, &bench.folder), "alex@desk");
    let app = App { asked: None, ..bench.app(Kind::App) };
    let watched = Watched { data: true, profile: Profile::Run };
    let options = Options { trace: Some(watched), ..Options::default() };
    let (ran, said) =
        hold(|| develop(&bench.env, machine.as_ref(), &app, &options, bench.making()));
    let Ran { code, trace } = ran.unwrap();
    assert_eq!(code, Some(1));
    assert!(said.iter().any(|line| line.contains("it panicked")), "{said:?}");
    let (file, trace, wrong) = trace.unwrap().finish(None).unwrap();
    assert!(wrong.is_none(), "{wrong:?}");
    assert_eq!(file, bench.kept(crate::trace::FILE));
    assert_eq!(trace.calls_made(), trace_model::sample::notes().calls_made());
}

#[test]
fn an_app_begins_with_the_recording_in_its_folder_or_says_why_not() {
    let bench = Bench::new("run-replay");
    let begins = Begins { recording: "a.recording".into(), to: Some(12) };
    let options = Options { begins: Some(&begins), ..Options::default() };
    let command = format!(
        "env DUKUI_REPLAY=dukovo-replay.jsonl DUKUI_REPLAY_TO=12 DUKUI_TELL=1 bundle develop \
         {THERE_OF_APP} --news"
    );
    let run = |played: &str, code, why| {
        let text = format!("{played}\n");
        let news = [started(), News::Err { text }, ended(code, why)];
        let (ran, said) = bench.run(Kind::App, &options, &command, script(&news, 0));
        (ran.map_err(|why| why.message), without_times(&said)[1].to_owned())
    };
    let (ran, said) = run(r#"dukovo-played: {"steps":12,"of":30}"#, 0, None);
    assert_eq!((ran, said.as_str()), (Ok(None), "played   12 of 30 steps"));
    let (ran, said) =
        run(r#"dukovo-played: {"error":"it is a recording of org.example.mail"}"#, 1, None);
    assert_eq!(ran, Err("the recording was not played".into()));
    assert_eq!(said, "played   nothing: it is a recording of org.example.mail");
    assert!(bench.reports().is_empty(), "the app is not at fault");
    let (ran, said) = run("hello", 0, None);
    assert_eq!(
        (ran, said.as_str()),
        (Err("the app ended and played no recording".into()), "hello")
    );
    // The step that broke the app breaks it again, which is what is wrong.
    let (ran, _) = run("hello", 101, Some("panicked: two numbers are too many"));
    assert_eq!(ran, Ok(Some(1)));
    assert_eq!(bench.reports().len(), 1);
}

#[test]
fn what_an_app_writes_is_its_own_where_nothing_was_asked_of_its_past() {
    let bench = Bench::new("run-not-asked");
    let lines = [
        "dukovo-played: {\"steps\":1,\"of\":1}",
        "dukovo-hears: SIGUSR1",
        "dukovo-test: {\"step\":1,\"recording\":\"\"}",
    ];
    let text = format!("{}\n", lines.join("\n"));
    let news = [started(), News::Err { text }, ended(0, None)];
    let (_, said) = bench.run(Kind::App, &Options::default(), &plain_command(), script(&news, 0));
    assert_eq!(without_times(&said)[1..4], lines);
}

#[test]
fn a_test_that_is_asked_for_in_other_words_is_none_of_the_app_s_lines() {
    let bench = Bench::new("run-asked");
    let text = format!("dukovo-test: {{\"step\":1,{}\nand goes on\n", "a\t".repeat(4_000));
    let news = [started(), News::Err { text }, ended(0, None)];
    let begins = Begins { recording: "a.recording".into(), to: None };
    let options = Options { begins: Some(&begins), ..Options::default() };
    let command = format!(
        "env DUKUI_REPLAY=dukovo-replay.jsonl DUKUI_TELL=1 bundle develop {THERE_OF_APP} --news"
    );
    let (_, said) = bench.run(Kind::App, &options, &command, script(&news, 0));
    assert_eq!(without_times(&said)[1..], ["and goes on"]);
}

#[test]
fn two_files_of_one_name_and_a_folder_cannot_be_opened() {
    let bench = Bench::new("run-open");
    for folder in ["a", "b"] {
        std::fs::create_dir(bench.folder.path().join(folder)).unwrap();
        std::fs::write(bench.folder.path().join(folder).join("note"), "x").unwrap();
    }
    let path = |name: &str| bench.folder.path().join(name);
    for (open, wrong) in [
        (vec![path("a/note"), path("b/note")], "--open has two files called note"),
        (vec![path("a")], "is not a file that can be opened"),
    ] {
        let options = Options { open, ..Options::default() };
        let (result, _) = bench.run(Kind::App, &options, &plain_command(), script(&[started()], 0));
        let error = result.unwrap_err();
        assert!(error.message.contains(wrong), "{error}");
    }
}

/// A machine that is told what happens while the app runs.
struct Scripted {
    news: Vec<News>,
    code: i32,
    interrupted: bool,
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Machine for Scripted {
    fn name(&self) -> &str {
        "the test machine"
    }

    fn is_test_machine(&self) -> bool {
        true
    }

    fn send(&self, _: &Path, _: &str) -> Result<u64> {
        Ok(0)
    }

    fn run(&self, _: &[String], hear: &mut dyn FnMut(Stream, &[u8]), _: &mut Stop) -> Result<i32> {
        for news in &self.news {
            hear(Stream::Out, format!("{}\n", news.line()).as_bytes());
        }
        if let Some(meanwhile) = self.meanwhile.lock().unwrap().take() {
            meanwhile();
        }
        Ok(self.code)
    }

    fn interrupted(&self) -> bool {
        self.interrupted
    }

    fn read(&self, _: &str, _: u64) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }

    fn terminal(&self, _: &[String]) -> Result<i32> {
        Ok(self.code)
    }
}

#[test]
fn ctrl_c_is_no_bad_end() {
    let bench = Bench::new("run-stopped");
    let machine = Scripted {
        news: vec![started(), ended(143, Some("ended by a signal"))],
        code: 143,
        interrupted: true,
        meanwhile: Mutex::new(None),
    };
    let app = bench.app(Kind::App);
    let (ran, _) =
        hold(|| develop(&bench.env, &machine, &app, &Options::default(), bench.making()));
    assert_eq!(ran.unwrap().code, None);
    assert!(bench.reports().is_empty());
}

#[test]
fn a_run_whose_place_a_later_one_took_says_so_and_exits_with_0() {
    let bench = Bench::new("run-twice");
    let turn = bench.kept("latest-run-the-test-machine");
    let machine = Scripted {
        news: vec![started(), ended(143, None)],
        code: 143,
        interrupted: false,
        meanwhile: Mutex::new(Some(Box::new(move || {
            std::fs::write(turn, "another run").unwrap();
        }))),
    };
    let app = bench.app(Kind::App);
    let (ran, said) =
        hold(|| develop(&bench.env, &machine, &app, &Options::default(), bench.making()));
    assert_eq!(ran.unwrap().code, None);
    let said = said.join("\n");
    assert!(said.contains("another `dukovo run` of this app started it again"), "{said}");
}

#[test]
fn a_run_that_loses_the_app_without_word_of_its_end_is_a_bad_end() {
    let bench = Bench::new("run-lost");
    let (code, _) =
        bench.run(Kind::App, &Options::default(), &plain_command(), script(&[started()], 137));
    assert_eq!(code.unwrap(), Some(1));
    assert_eq!(bench.reports().len(), 1);
    assert!(!bench.kept("advice.json").exists(), "nothing was learned about its permissions");
}

fn given(line: &str) -> Given {
    let line: Vec<String> = line.split_whitespace().map(String::from).collect();
    cli::read(COMMANDS, &line).unwrap().1
}

#[test]
fn a_run_goes_to_the_test_machine_unless_the_line_or_the_system_says_otherwise() {
    let bench = Bench::new("run-where");
    let env = &bench.env;
    let of = |line: &str, system: &str| Where::of(env, &given(line), "1.1", system);
    let Where::TestMachine(wanted) = of("run --headless --memory 4096", "linux").unwrap() else {
        panic!("the test machine");
    };
    assert_eq!((wanted.headless, wanted.memory, wanted.name), (true, Some(4096), None));
    assert_eq!(of("run", "radix").unwrap(), Where::Here);
    assert_eq!(of("run --here", "linux").unwrap(), Where::Here);
    assert_eq!(of("run", "macos").unwrap().name(), "the test machine");
    assert_eq!(of("run --name two", "linux").unwrap().name(), "the test machine two");
}

#[test]
fn what_only_a_test_machine_does_is_refused_elsewhere() {
    let bench = Bench::new("run-refuses");
    let env = &bench.env;
    let why = |line: &str| Where::of(env, &given(line), "1.1", "linux").unwrap_err().message;
    for flag in ["--release-id", "--headless", "--memory 4096", "--cpus 2", "--name x"] {
        let message = why(&format!("run --here {flag}"));
        assert!(message.ends_with("works on the test machine only"), "{message}");
    }
    assert!(why("run --here --on desk").starts_with("--here and --on"));
    assert_eq!(why("run --on desk"), "there is no machine `desk`");
    assert!(why("run --memory 1").starts_with("--memory is a number"));
    std::fs::create_dir_all(env.home.config()).unwrap();
    std::fs::write(
        env.home.config().join("machines.toml"),
        "[machines.desk]\naddress = \"alex@desk\"\n",
    )
    .unwrap();
    assert_eq!(why("run --name desk --release-id"), "desk is a computer, not a test machine");
    assert!(why("run --on desk --release-id").ends_with("works on the test machine only"));
}

#[test]
fn files_have_nothing_to_run_and_a_word_that_is_no_package_is_named() {
    let bench = Bench::new("run-words");
    let why = drive(&bench.env, &given("run notes")).unwrap_err();
    assert_eq!(why.message, "`notes` is not a .dkv file");
    let why = drive(&bench.env, &given("run --watch a.dkv")).unwrap_err();
    assert!(why.message.starts_with("--watch follows the code"), "{why}");
    let why = drive(&bench.env, &given("run a.dkv b.dkv")).unwrap_err();
    assert_eq!(why.message, "`b.dkv` is one word too many");
    std::fs::write(
        bench.folder.path().join("bundle.toml"),
        "id = \"org.example.pictures\"\nname = \"Pictures\"\nkind = \"files\"\nsdk = \"1.1\"\n",
    )
    .unwrap();
    let why = drive(&bench.env, &given("run")).unwrap_err();
    assert_eq!(why.message, "a bundle of files has nothing to run");
}

#[test]
fn only_a_command_keeps_its_exit_code() {
    assert_eq!(exit_code(true, 3), 3);
    assert_eq!(exit_code(true, 0), 1);
    assert_eq!(exit_code(true, 300), 1);
    assert_eq!(exit_code(false, 3), 1);
}
