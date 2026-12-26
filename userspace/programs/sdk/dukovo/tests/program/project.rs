// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo mcp` in an app's folder, with scripts in place of Cargo and
//! rustup: what a call starts, what comes of it, how it ends and what it
//! leaves.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use app_build::{kit::Kit, toolchain};
use dukui_host::report::{Ask, Listed, Seen, Told};
use serde_json::json;

use crate::client::{Client, PATIENCE, text_of};
use crate::computer::{Computer, files};

/// Writes the program `name` into the folder that is searched first. The
/// shell writes it: a file that this process has open for writing would be
/// open in the programs that other tests start, and could not be run.
pub fn program(computer: &Computer, name: &str, script: &str) -> PathBuf {
    let path = computer.at("bin").join(name);
    std::fs::create_dir_all(computer.at("bin")).unwrap();
    let mut sh = std::process::Command::new("sh");
    sh.args(["-c", "cat > \"$0\" && chmod +x \"$0\""]).arg(&path).stdin(Stdio::piped());
    let mut sh = sh.spawn().unwrap();
    let to = sh.stdin.take().unwrap();
    std::io::Write::write_all(&mut { to }, format!("#!/bin/sh\n{script}\n").as_bytes()).unwrap();
    assert!(sh.wait().unwrap().success());
    path
}

const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">\
                    <path d=\"M2 2h12v12H2z\"/></svg>";

/// A computer with the app `notes`, for which `cargo test` does what the
/// script `test` does. Every line that Cargo is started with is in the file
/// `asked`, and its last environment in `environment`.
fn with_app(test: &str) -> Computer {
    let computer = Computer::new();
    computer.write(
        "notes/bundle.toml",
        "id = \"org.example.notes\"\nname = \"Notes\"\nicon = \"icon.svg\"\nsdk = \"1.1\"\n",
    );
    computer.write("notes/icon.svg", ICON);
    computer.write(
        "notes/Cargo.toml",
        "[package]\nname = \"notes\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
    );
    computer.write(
        "notes/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"notes\"\nversion = \"1.0.0\"\n",
    );
    computer.write("notes/src/main.rs", "fn main() {}\n");
    computer.write("notes/i18n/en-US/main.ftl", "app-name = Notes\n");
    write_sdk(&computer);
    write_cargo(&computer);
    computer.write("test.sh", test);
    computer
}

/// The folder of the app as Cargo names it.
fn app(computer: &Computer) -> PathBuf {
    computer.at("notes").canonicalize().unwrap()
}

/// Puts the package for Rust and its toolchain on the computer, and a
/// rustup that knows it.
fn write_sdk(computer: &Computer) {
    let package = "home/sdk/1.1/rust";
    let about = "sdk = \"1.1\"\nrust = \"nightly-2026-10-15\"\ngiven = []\nchanged = []\n";
    let hash = "b".repeat(64);
    for (path, text) in [
        ("kit.toml", about),
        ("target.json", "{}"),
        ("lib/libc.a", ""),
        ("include/stdio.h", ""),
        (".whole", &hash),
    ] {
        computer.write(&format!("{package}/{path}"), text);
    }
    computer.write("rust/bin/rustc", "");
    computer.write("rust/bin/cargo", "");
    let made = computer.at("home/toolchains/dukovo-1.1");
    std::fs::create_dir_all(made.parent().unwrap()).unwrap();
    let kit = Kit::open(&computer.at(package)).unwrap();
    let dukovo = Path::new(env!("CARGO_BIN_EXE_dukovo")).canonicalize().unwrap();
    toolchain::make(&kit, &computer.at("rust"), &dukovo, &made).unwrap();
    let rustup = format!(
        "case \"$*\" in\n\
         'toolchain list') echo dukovo-1.1 ;;\n\
         'run dukovo-1.1 rustc --print sysroot') echo '{}' ;;\n\
         *) echo \"rustup $*\" >> '{}'; exit 1 ;;\n\
         esac",
        made.display(),
        computer.at("asked").display()
    );
    program(computer, "rustup", &rustup);
}

/// A Cargo that knows the app, writes down what it is asked, and does what
/// the files of the computer's folder say.
fn write_cargo(computer: &Computer) {
    let app = app(computer);
    let manifest = app.join("Cargo.toml");
    let package = json!({
        "id": "notes", "name": "notes", "version": "1.0.0", "source": null,
        "license": "MIT", "manifest_path": manifest,
        "targets": [{ "kind": ["bin"], "name": "notes" }],
    });
    let metadata = json!({
        "packages": [package],
        "workspace_members": ["notes"],
        "resolve": { "nodes": [{ "id": "notes", "dependencies": [], "deps": [] }] },
        "workspace_root": app,
        "target_directory": app.join("target"),
    });
    computer.write("metadata.json", &metadata.to_string());
    let artifact = json!({
        "reason": "compiler-artifact", "manifest_path": manifest,
        "target": { "name": "notes" }, "profile": { "test": true },
        "executable": computer.at("bin/previews"), "filenames": [],
    });
    computer.write("built.json", &format!("{artifact}\n"));
    computer.write("build.sh", "cat built.json\n");
    computer.write(
        "build_for_dukovo.sh",
        "to=notes/target/dukovo/cargo/x86_64-unknown-radix/dukovo-run\n\
         mkdir -p $to && echo 'a program' > $to/notes\n",
    );
    previews(computer, &[], b"");
    let root = computer.0.display();
    let cargo = format!(
        "cd '{root}'\n\
         echo \"$*\" >> asked\n\
         env > environment\n\
         case \"$*\" in\n\
         metadata*) cat metadata.json ;;\n\
         *--no-run*) . ./build.sh ;;\n\
         build*) . ./build_for_dukovo.sh ;;\n\
         *) . ./test.sh ;;\n\
         esac"
    );
    program(computer, "cargo", &cargo);
}

/// Has the app's test program list `listed`, and show each as `picture`.
/// What it is asked for is in the file `ask`.
fn previews(computer: &Computer, listed: &[Listed], picture: &[u8]) {
    let lines: Vec<String> = listed.iter().map(|listed| listed.line().unwrap() + "\n").collect();
    computer.write("listed", &lines.concat());
    std::fs::write(computer.at("picture.png"), picture).unwrap();
    let seen = |listed: &Listed| {
        let seen = Seen {
            variant: "picture".into(),
            picture: Some("picture.png".into()),
            findings: Vec::new(),
            failed: None,
            opened: Duration::from_millis(1),
        };
        Told::Seen { test: listed.test.clone(), seen }.line().unwrap() + "\n"
    };
    computer.write("told", &listed.iter().map(seen).collect::<String>());
    let root = computer.0.display();
    let script = format!(
        "cd '{root}'\n\
         test \"$DUKUI_PREVIEW\" = list && exec cat listed\n\
         cp \"$DUKUI_PREVIEW\" ask\n\
         cp picture.png \"$(sed 's/.*\"out\":\"\\([^\"]*\\)\".*/\\1/' ask)\"\n\
         cat told"
    );
    program(computer, "previews", &script);
}

fn listed(name: &str, function: &str, line: u32) -> Listed {
    Listed {
        test: format!("editor::{function}::dukui_preview"),
        name: name.into(),
        file: "src/editor.rs".into(),
        line,
        golden: false,
        page: false,
    }
}

/// Every line that Cargo was started with, but for those that ask what the
/// app is.
fn asked(computer: &Computer) -> Vec<String> {
    let asked = std::fs::read_to_string(computer.at("asked")).unwrap_or_default();
    asked.lines().filter(|line| !line.starts_with("metadata")).map(str::to_string).collect()
}

/// What the variable `name` was for the last Cargo.
fn variable(computer: &Computer, name: &str) -> Option<String> {
    let all = std::fs::read_to_string(computer.at("environment")).unwrap();
    all.lines().find_map(|line| Some(line.strip_prefix(name)?.strip_prefix('=')?.to_string()))
}

/// What harnesses write of two tests, one of which failed.
const ONE_FAILED: &str = "cat <<'END'\n\
    running 3 tests\n\
    test sorts ... ok <0.001s>\n\
    test opens::on_a_dukovo ... ignored\n\
    test saves ... FAILED <0.002s>\n\
    \n\
    failures:\n\
    \n\
    ---- saves stdout ----\n\
    the note is gone\n\
    \n\
    failures:\n    saves\n\
    \n\
    test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out\n\
    END\n\
    exit 101\n";

#[test]
fn in_an_app_s_folder_there_are_tools_for_that_app() {
    let computer = with_app("");
    let mut client = Client::start(&computer, "notes/src");
    let all = ["search_docs", "read_doc", "check", "test", "list_previews", "picture_of_preview"];
    assert_eq!(client.tools(), all);
    assert_eq!(asked(&computer), [""; 0], "nothing is built before it is asked for");
    let (why, is_error) = client.text("check", &json!({ "folder": computer.at("elsewhere") }));
    assert!(is_error && why.contains("unknown field `folder`"), "{why}");
}

#[test]
fn a_test_that_fails_is_an_answer_and_one_for_a_dukovo_is_left_out() {
    let computer = with_app(ONE_FAILED);
    let mut client = Client::start(&computer, "notes");
    let (said, is_error) = client.text("test", &json!({}));
    assert!(is_error, "{said}");
    for part in ["test sorts ... ok", "the note is gone", "1 test for a Dukovo did not run"] {
        assert!(said.contains(part), "no {part} in {said}");
    }
    assert_eq!(client.ask("ping", &json!({}))["result"], json!({}));
    let (status, said) = client.close();
    assert!(status.success() && said.is_empty(), "{status}: {said}");
}

#[test]
fn code_that_does_not_compile_is_an_answer_with_the_errors() {
    let fails = "echo 'error[E0425]: cannot find value `x`' >&2; exit 101";
    let computer = with_app(fails);
    computer.write("build_for_dukovo.sh", fails);
    let mut client = Client::start(&computer, "notes");
    for tool in ["test", "check"] {
        let (said, is_error) = client.text(tool, &json!({}));
        assert!(is_error && said.contains("error[E0425]: cannot find value"), "{tool}: {said}");
    }
    let message = json!({
        "reason": "compiler-message", "manifest_path": app(&computer).join("Cargo.toml"),
        "message": {
            "level": "error", "message": "mismatched types", "code": { "code": "E0308" },
            "spans": [], "children": [], "rendered": "error[E0308]: mismatched types\n",
        },
    });
    computer.write("built.json", &format!("{message}\n"));
    computer.write("build.sh", "cat built.json; exit 101\n");
    for (tool, arguments) in
        [("list_previews", json!({})), ("picture_of_preview", json!({ "name": "Empty" }))]
    {
        let (said, is_error) = client.text(tool, &arguments);
        assert!(is_error && said.contains("mismatched types"), "{tool}: {said}");
    }
}

#[test]
fn a_check_gives_each_finding_with_its_place() {
    let computer = with_app("");
    let mut client = Client::start(&computer, "notes");
    let (said, is_error) = client.text("check", &json!({}));
    assert!(!is_error, "{said}");
    let bundle = std::fs::read_to_string(computer.at("notes/bundle.toml")).unwrap();
    computer.write("notes/bundle.toml", &bundle.replace("icon.svg", "no-such-icon"));
    let (said, is_error) = client.text("check", &json!({}));
    assert!(is_error && said.contains("error[icon]") && said.contains("bundle.toml:3"), "{said}");
}

#[test]
fn a_filter_goes_to_cargo_before_its_options_and_one_that_is_an_option_starts_nothing() {
    let computer = with_app("echo 'test result: ok. 0 passed; 0 failed; 0 ignored'");
    let mut client = Client::start(&computer, "notes");
    for filter in ["--config=x", "-Zhelp", "--", " -q"] {
        let (why, is_error) = client.text("test", &json!({ "filter": filter }));
        assert!(is_error && why.contains("begins with a hyphen"), "{why}");
    }
    assert!(!computer.at("asked").exists());
    client.text("test", &json!({ "filter": "$(touch x); `y`" }));
    let [line] = &asked(&computer)[..] else { panic!("one Cargo") };
    assert!(line.contains(" $(touch x); `y` -- "), "{line}");
}

#[test]
fn one_call_builds_at_a_time_and_the_next_waits() {
    let computer = with_app("echo begins >> times; sleep 0.3; echo ends >> times");
    let mut client = Client::start(&computer, "notes");
    let calls = [(); 3].map(|()| client.begin_call("test", &json!({})));
    // The pages are read meanwhile.
    let page = client.begin_call("read_doc", &json!({ "page": "index" }));
    client.answer(page);
    assert!(calls.iter().all(|call| !client.has_answer(*call)));
    for call in calls {
        client.answer(call);
    }
    assert_eq!(client.progress(calls[1])[0], "waiting for the call before this one");
    let times = std::fs::read_to_string(computer.at("times")).unwrap();
    assert_eq!(times, "begins\nends\n".repeat(3));
}

/// A test that runs until it is ended, and a program it started, which
/// writes to the file `alive` for as long as it runs.
const RUNS_ON: &str = "(while :; do echo alive >> alive; sleep 0.02; done) &\n\
                       echo '   Compiling notes v1.0.0' >&2\nsleep 600";

/// Waits until the file `alive` grows.
fn begins(computer: &Computer) {
    let by = Instant::now() + PATIENCE;
    while !computer.at("alive").exists() {
        assert!(Instant::now() < by, "it does not begin");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until nothing writes to the file `alive` any more.
fn ends(computer: &Computer) {
    let size = || std::fs::metadata(computer.at("alive")).unwrap().len();
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        let before = size();
        thread::sleep(Duration::from_millis(500));
        if size() == before {
            return;
        }
        assert!(Instant::now() < by, "what the call started runs on");
    }
}

#[test]
fn a_canceled_call_ends_with_all_it_started_and_the_next_begins() {
    let computer = with_app(RUNS_ON);
    let mut client = Client::start(&computer, "notes");
    let call = client.begin_call("test", &json!({}));
    let waits = client.begin_call("test", &json!({}));
    client.wait(|message| message["params"]["message"] == "Compiling notes v1.0.0");
    begins(&computer);
    computer.write("test.sh", "echo 'the next one'");
    for id in [waits, call] {
        client.tell("notifications/cancelled", &json!({ "requestId": id }));
    }
    let (said, _) = client.text("test", &json!({}));
    assert!(said.contains("the next one"), "{said}");
    ends(&computer);
    assert!(!client.has_answer(call) && !client.has_answer(waits));
    assert_eq!(asked(&computer).len(), 2, "the one that waited did not begin");
}

/// Builds of previews and their programs have process groups of their own.
#[test]
fn a_canceled_picture_ends_the_build_or_the_app_that_draws_it() {
    let computer = with_app("");
    let runs_on = format!("cd '{}'\n{RUNS_ON}", computer.0.display());
    computer.write("build.sh", RUNS_ON);
    for what in ["the build", "the app"] {
        let mut client = Client::start(&computer, "notes");
        let call = client.begin_call("picture_of_preview", &json!({ "name": "Empty" }));
        begins(&computer);
        client.tell("notifications/cancelled", &json!({ "requestId": call }));
        ends(&computer);
        // The next call waits for the one that ends.
        client.text("test", &json!({}));
        assert!(!client.has_answer(call), "{what} was not canceled");
        std::fs::remove_file(computer.at("alive")).unwrap();
        computer.write("build.sh", "cat built.json");
        program(&computer, "previews", &runs_on);
    }
}

#[test]
fn what_a_call_started_ends_with_the_client() {
    let computer = with_app(RUNS_ON);
    let mut client = Client::start(&computer, "notes");
    client.begin_call("test", &json!({}));
    begins(&computer);
    let (status, said) = client.close();
    assert!(status.success() && said.is_empty(), "{status}: {said}");
    ends(&computer);
    assert!(!computer.at("notes/target/dukovo/mcp").exists());
}

#[test]
fn what_a_call_started_ends_when_the_server_is_killed() {
    let computer = with_app(RUNS_ON);
    let mut client = Client::start(&computer, "notes");
    client.begin_call("test", &json!({}));
    begins(&computer);
    client.kill();
    ends(&computer);
}

#[test]
fn a_long_answer_has_its_start_and_its_end_and_says_that_the_middle_is_left_out() {
    let computer = with_app("seq -f 'line %.0f of what a test writes' 1 100000");
    let mut client = Client::start(&computer, "notes");
    let (said, _) = client.text("test", &json!({}));
    assert!(said.len() < 66 * 1024, "{} bytes", said.len());
    assert!(said.starts_with("line 1 of "), "{}", &said[..200]);
    for part in ["\nline 100000 of ", "[the middle is left out]"] {
        assert!(said.contains(part), "no {part}");
    }
}

#[test]
fn the_previews_are_listed_and_shown_as_pictures() {
    let computer = with_app("");
    let picture = b"\x89PNG\r\n\x1a\nas the app drew it";
    previews(&computer, &[listed("Long titles", "long_titles", 12)], picture);
    computer.write("notes/i18n/de/main.ftl", "app-name = Notizen\n");
    let mut client = Client::start(&computer, "notes");
    let (names, is_error) = client.text("list_previews", &json!({}));
    assert!(!is_error && names.contains("Long titles  src/editor.rs:12\n"), "{names}");
    assert!(names.contains("Languages: de, en-US"), "{names}");

    let look =
        json!({ "name": "Long titles", "scheme": "light", "text_size": 200, "narrow": true });
    let result = client.call("picture_of_preview", &look);
    assert!(!text_of(&result).1, "{result}");
    let image = &result["content"][1];
    assert_eq!((&image["type"], &image["mimeType"]), (&"image".into(), &"image/png".into()));
    assert_eq!(image["data"], "iVBORw0KGgphcyB0aGUgYXBwIGRyZXcgaXQ=");
    let ask: Ask = serde_json::from_slice(&std::fs::read(computer.at("ask")).unwrap()).unwrap();
    let shown = &ask.variants[0].shown;
    assert_eq!((shown.scheme, shown.text), (dukui_platform::Scheme::Light, 200));
    assert!(shown.size.is_some() && ask.pictures && !ask.findings);

    let (why, is_error) = client.text("picture_of_preview", &json!({ "name": "Short" }));
    assert!(is_error && why.contains("no preview is called `Short`"), "{why}");
}

#[test]
fn it_writes_only_in_the_app_s_folder_for_builds() {
    let computer = with_app("echo 'test sorts ... ok'");
    previews(&computer, &[listed("Empty", "empty", 3)], b"png");
    let app = app(&computer);
    let left_out = [app.join("target")];
    let before = || (files(&app, &left_out), files(&computer.at("home"), &[]));
    let was = before();
    let mut client = Client::start(&computer, "notes");
    client.text("test", &json!({}));
    let lock = PathBuf::from(variable(&computer, "CARGO_RESOLVER_LOCKFILE_PATH").unwrap());
    for name in ["TMPDIR", "TMP", "TEMP"] {
        let folder = PathBuf::from(variable(&computer, name).unwrap());
        assert!(folder.starts_with(app.join("target")), "{name} is {folder:?}");
    }
    assert!(lock.starts_with(app.join("target")), "{lock:?}");
    assert_eq!(variable(&computer, "CARGO_NET_OFFLINE").as_deref(), Some("true"));
    assert_eq!(variable(&computer, "RUSTUP_AUTO_INSTALL").as_deref(), Some("0"));
    for (tool, arguments) in [
        ("list_previews", json!({})),
        ("picture_of_preview", json!({ "name": "Empty" })),
        ("check", json!({})),
        ("search_docs", json!({ "words": "button" })),
        ("read_doc", json!({ "page": "index" })),
    ] {
        let (said, is_error) = client.text(tool, &arguments);
        assert!(!is_error || tool == "check", "{tool}: {said}");
    }
    client.close();
    assert!(before() == was, "something of the app or of the SDK is another");
    assert!(!app.join("target/dukovo/mcp").exists());
}

/// Calls each tool that builds, and holds that it fails with the words
/// `hint` and starts nothing but what only asks.
fn is_refused(computer: &Computer, hint: &str) {
    let home = files(&computer.at("home"), &[]);
    let mut client = Client::start(computer, "notes");
    for tool in ["test", "check", "list_previews"] {
        let (why, is_error) = client.text(tool, &json!({}));
        assert!(is_error && why.contains(hint), "{tool}: {why}");
    }
    client.close();
    assert_eq!(asked(computer), [""; 0]);
    assert!(files(&computer.at("home"), &[]) == home, "something of the SDK is another");
}

#[test]
fn what_is_missing_of_the_sdk_is_not_fetched_or_made() {
    let computer = with_app("");
    std::fs::remove_dir_all(computer.at("home/toolchains")).unwrap();
    is_refused(&computer, "`dukovo sdk install 1.1`");
    std::fs::remove_dir_all(computer.at("home/sdk/1.1/rust")).unwrap();
    is_refused(&computer, "`dukovo sdk install 1.1`");
}

#[test]
fn an_app_whose_lock_a_build_would_change_is_left_as_it_is() {
    let computer = with_app("");
    std::fs::remove_file(computer.at("notes/Cargo.lock")).unwrap();
    is_refused(&computer, "`dukovo build`");
    assert!(!computer.at("notes/Cargo.lock").exists());
}

/// The program that does the work of a call is told what to do by the server
/// alone.
#[test]
fn the_program_of_a_call_does_nothing_without_an_order() {
    let computer = with_app("");
    let mut work = computer.dukovo("notes");
    let said = work.args(["mcp", "work"]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(said.status.code(), Some(1));
    assert_eq!(asked(&computer), [""; 0]);
    let help = computer.dukovo("notes").args(["mcp", "--help"]).output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(!help.lines().any(|line| line.trim_start().starts_with("work")), "{help}");
}
