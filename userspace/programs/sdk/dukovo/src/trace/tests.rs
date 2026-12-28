// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo trace` on traces that are written here.

use dkv::trace::HEAD;
use trace_model::sample;

use super::*;
use crate::cli;
use crate::commands::COMMANDS;
use crate::home::Home;
use crate::outside::Scratch;
use crate::say::{Form, Say, hold};

fn env(folder: &Scratch, form: Form) -> Env {
    Env {
        say: Say::uncolored(form),
        home: Home::in_folder(&folder.0.join("home")),
        here: folder.0.clone(),
        package: None,
        confined: None,
    }
}

/// What typing `line` in `env` gives and says.
fn typed(env: &Env, line: &str) -> (Result<()>, Vec<String>) {
    let line: Vec<String> = line.split_whitespace().map(String::from).collect();
    let given = cli::read(COMMANDS, &line).unwrap().1;
    hold(|| trace(env, &given))
}

/// A folder with the trace of the notes in it.
fn with_notes(name: &str) -> Scratch {
    let folder = Scratch::new(name);
    std::fs::write(folder.0.join("notes.dktrace"), sample::bytes()).unwrap();
    folder
}

#[test]
fn a_summary_has_the_costliest_calls_and_each_late_frame_with_what_to_do() {
    let folder = with_notes("trace-summary");
    let (done, said) = typed(&env(&folder, Form::Lines), "trace notes.dktrace --summary");
    done.unwrap();
    let said = said.join("\n");
    let expected = "
Notes 1.3.0, 6.2 s
373 frames, 1 late
8,214 calls, none lost
The app ran 6 percent slower for being watched

What took longest
";
    assert!(said.starts_with(expected), "{said}");
    assert!(said.contains("  18.6 ms      2 ×  file.read             401 kB /users/"), "{said}");
    assert!(said.contains("notes.db  src/store.rs:44\n"), "{said}");
    assert!(said.contains("src/library.rs:131"), "{said}");
    let late = said.split("Late frames\n").nth(1).unwrap();
    assert_eq!(
        late,
        "  at 2.133 s, 31 ms, 2 pictures missed, after Library: Sort: read notes.db 19.2 ms, \
         src/library.rs:131
      A file was read in run, which holds up the window. cx.spawn does it beside."
    );
}

#[test]
fn a_script_reads_a_summary_as_one_object() {
    let folder = with_notes("trace-object");
    let (done, said) = typed(&env(&folder, Form::Json), "trace notes.dktrace --summary --json");
    done.unwrap();
    let [line] = said.as_slice() else { panic!("{said:?}") };
    let object: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(object["calls"], 8214);
    assert_eq!(object["slower_percent"], 6);
    assert_eq!(object["costliest"].as_array().unwrap().len(), 7);
    assert_eq!(object["late"][0]["missed"], 2);
    assert_eq!(object["late"][0]["from"], "src/library.rs:131");
}

#[test]
fn a_trace_of_nothing_says_that_the_app_ended_before_its_window() {
    let folder = Scratch::new("trace-nothing");
    std::fs::write(folder.0.join("none.dktrace"), sample::nothing()).unwrap();
    let (done, said) = typed(&env(&folder, Form::Lines), "trace none.dktrace --summary");
    done.unwrap();
    assert_eq!(said.join("\n").trim(), summary::NOTHING);
}

#[test]
fn a_trace_is_saved_whole_and_exported_beside_the_folder_at_hand() {
    let folder = with_notes("trace-saved");
    let env = env(&folder, Form::Lines);
    typed(&env, "trace notes.dktrace --save other.dktrace").0.unwrap();
    assert_eq!(std::fs::read(folder.0.join("other.dktrace")).unwrap(), sample::bytes());
    // One saved over itself is not emptied.
    typed(&env, "trace notes.dktrace --save ./notes.dktrace").0.unwrap();
    assert_eq!(std::fs::read(folder.0.join("notes.dktrace")).unwrap(), sample::bytes());

    let (done, said) = typed(&env, "trace notes.dktrace --export chrome");
    done.unwrap();
    assert!(said[0].ends_with("notes-trace.json. https://ui.perfetto.dev opens it"), "{said:?}");
    let exported: serde_json::Value =
        serde_json::from_str(&folder.text("notes-trace.json")).unwrap();
    assert!(exported["traceEvents"].as_array().unwrap().len() > 8214);
    typed(&env, "trace notes.dktrace --export chrome --save for-perfetto.json").0.unwrap();
    assert_eq!(folder.text("for-perfetto.json"), folder.text("notes-trace.json"));
}

#[test]
fn an_export_of_the_run_at_hand_is_called_as_the_app_is() {
    let mut trace = sample::notes();
    let of_a_run = Path::new("/notes/target/dukovo").join(FILE);
    assert_eq!(name_of(&of_a_run, &trace), "notes-trace.json");
    trace.about.name = "../Ärger & Co.".into();
    assert_eq!(name_of(&of_a_run, &trace), "---ärger---co--trace.json");
    trace.about.name = String::new();
    assert_eq!(name_of(&of_a_run, &trace), "app-trace.json");
}

#[test]
fn what_has_no_use_for_a_file_or_is_no_format_is_said() {
    let folder = with_notes("trace-wrong");
    let env = env(&folder, Form::Lines);
    let wrong = |line: &str| typed(&env, line).0.unwrap_err().message;
    let of_a_run = "--fresh says how the app is run, and a file is of a run that is over";
    assert_eq!(wrong("trace notes.dktrace --fresh"), of_a_run);
    assert_eq!(wrong("trace notes.dktrace --export pdf"), "a trace is not exported as `pdf`");
    assert_eq!(wrong("trace one two"), "`two` is one word too many");
    assert!(wrong("trace none.dktrace --summary").starts_with("reading "));
    folder.write("text.dktrace", "Dear diary");
    assert!(wrong("trace text.dktrace --summary").contains("text.dktrace"));
    let given = cli::read(COMMANDS, &["trace", "--profile", "fast"].map(String::from)).unwrap().1;
    let error = Watched::of(&given).unwrap_err().message;
    assert_eq!(error, "there is no profile `fast` to trace");
}

#[cfg(target_os = "linux")]
#[test]
fn the_lines_of_the_code_are_put_into_the_file_of_a_run() {
    use dkv::trace::{About, Call, Part, Writer};

    use crate::run::frames;

    let folder = Scratch::new("trace-lines");
    let program = frames::tests::build(&folder, &[]);
    let (stack, places) = frames::tests::said(&program);
    let mut writer = Writer::default();
    writer.put(&Part::About(&About { name: "Notes".into(), ..About::default() }.text()));
    writer.put(&Part::Text("file.read"));
    let call = Call { took_ns: 7, name: 1, ..Call::default() };
    writer.put(&Part::Stack(stack));
    writer.put(&Part::Call(Call { stack: 1, ..call }));

    let path = folder.0.join("target").join(FILE);
    let mut kept = Kept::begin(&path, false).unwrap();
    kept.put(&writer.take());
    let (file, trace, wrong) = kept.finish(Some(&program)).unwrap();
    assert!(wrong.is_none(), "{wrong:?}");
    assert_eq!(file, path);
    let first = &places[0];
    let cost = &trace.costliest(1)[0];
    let place = cost.place.unwrap();
    assert_eq!((place.file, place.line), (&*first.file, first.line));
    // Whoever is given the file has no program to look into.
    assert_eq!(read(&path).unwrap().costliest(1)[0].place, Some(place));
}

/// The folder of the test below, in the process that may write short files
/// alone.
#[cfg(target_os = "linux")]
const FULL_IN: &str = "DUKOVO_TEST_FULL_IN";

#[cfg(target_os = "linux")]
#[test]
fn a_disk_without_room_for_a_piece_costs_that_piece_and_not_the_lines_after_it() {
    use dkv::trace::{Call, Part, Writer};

    use crate::run::frames;

    let Some(folder) = std::env::var_os(FULL_IN).map(PathBuf::from) else {
        let folder = Scratch::new("trace-full");
        frames::tests::build(&folder, &[]);
        // A write past the limit is cut there, as on a full disk, once its
        // signal is ignored.
        let limited = "trap '' XFSZ; ulimit -f 64; exec \"$0\" \"$@\"";
        let name = std::thread::current().name().unwrap().to_string();
        let mut again = std::process::Command::new("sh");
        again.args(["-c", limited]).arg(std::env::current_exe().unwrap()).args(["--exact", &name]);
        let ran = again.env(FULL_IN, &folder.0).output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
        return;
    };
    let program = folder.join("notes");
    let (stack, places) = frames::tests::said(&program);
    let mut writer = Writer::default();
    writer.put(&Part::Text("file.read"));
    writer.put(&Part::Stack(stack));
    writer.put(&Part::Call(Call { took_ns: 7, name: 1, stack: 1, ..Call::default() }));
    let path = folder.join(FILE);
    let mut kept = Kept::begin(&path, false).unwrap();
    kept.put(&writer.take());
    (0..100_000).for_each(|_| writer.put(&Part::Text("a file with a name")));
    kept.put(&writer.take());
    let (_, trace, wrong) = kept.finish(Some(&program)).unwrap();
    assert!(wrong.is_some());
    let kept = read(&path).unwrap();
    for trace in [&trace, &kept] {
        let place = trace.costliest(1)[0].place.unwrap();
        assert_eq!((place.file, place.line), (&*places[0].file, places[0].line));
    }
}

#[test]
fn a_new_trace_leaves_the_file_of_the_one_a_window_shows() {
    let folder = Scratch::new("trace-anew");
    let path = folder.0.join(FILE);
    let mut kept = Kept::begin(&path, false).unwrap();
    kept.put(&sample::bytes()[HEAD.len()..]);
    kept.finish(None).unwrap();
    let shown = File::open(&path).unwrap();
    Kept::begin(&path, false).unwrap();
    assert_eq!(trace_model::read(shown).unwrap().calls_made(), 8214);
    assert_eq!(std::fs::read(&path).unwrap_or_default().len(), HEAD.len());
}

#[test]
fn times_are_as_short_as_they_are_read() {
    let ms = |tenths: u64| tenths * 100_000;
    for (ns, said) in [
        (0, "0 µs"),
        (1, "1 µs"),
        (420_000, "420 µs"),
        (ms(192), "19.2 ms"),
        (ms(310), "31 ms"),
        (ms(1_234), "123 ms"),
        (ms(62_400), "6.2 s"),
        (ms(600_000), "60 s"),
        (u64::MAX, "18446744073 s"),
    ] {
        assert_eq!(words::time(ns), said);
    }
    assert_eq!(words::number(1_234_567), "1,234,567");
    assert_eq!(words::count(1, "call", "calls"), "1 call");
}

/// A stand-in for the window: it writes what it is told, asks once for the
/// app to be traced again, writes where Dukovo's fonts are, and ends as
/// `code` says.
#[cfg(unix)]
fn stand_in(folder: &Scratch, code: u8) -> window::Ready {
    let program = folder.0.join("dukovo-trace");
    let told = folder.0.join("told");
    let text = format!(
        "read -r one\necho '\"again\"'\nread -r two\nprintf '%s\\n' \"$one\" \"$two\" \
         \"$DUKUI_RESOURCES\" > {}\nexit {code}\n",
        told.display()
    );
    crate::machine::testing::script(&program, &text);
    window::Ready { program, resources: "/sdk/dev".into() }
}

#[cfg(unix)]
#[test]
fn the_window_is_told_of_the_trace_and_of_the_one_it_asks_for() {
    use trace_model::window::Told;

    let folder = Scratch::new("trace-window");
    let env = env(&folder, Form::Lines);
    let taken = |file: &str| Taken {
        file: file.into(),
        trace: Trace::default(),
        project: Some("/notes".into()),
    };
    let ready = stand_in(&folder, 0);
    let mut again = || Ok(taken("/notes/second"));
    hold(|| window::show(&env, &ready, taken("/notes/first"), Some(&mut again))).0.unwrap();
    let told = folder.text("told");
    let mut told = told.lines();
    let one = told.next().unwrap();
    let opening: serde_json::Value = serde_json::from_str(one).unwrap();
    assert_eq!(opening["trace"], "/notes/first");
    assert_eq!(opening["again"], true);
    let two: Told = serde_json::from_str(told.next().unwrap()).unwrap();
    assert_eq!(two, Told::Traced("/notes/second".into()));
    assert_eq!(told.next(), Some("/sdk/dev"), "its fonts, icons and time zones");

    let mut again = || Err(Error::new("the app does not build"));
    let shown = hold(|| window::show(&env, &ready, taken("/notes/first"), Some(&mut again))).0;
    shown.unwrap();
    assert!(folder.text("told").contains("the app does not build"));

    // One that has nothing to run again closes, and says how it ended.
    let ready = stand_in(&folder, 3);
    let ended = hold(|| window::show(&env, &ready, taken("/a.dktrace"), None)).0;
    assert!(ended.unwrap_err().message.contains("exit status: 3"));
}
