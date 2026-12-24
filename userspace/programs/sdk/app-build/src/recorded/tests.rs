// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const CARGO: &str = "[package]\nname = \"notes\"\n";
/// The start of an app, before its tests.
const MAIN: &str = "\
use dukui::prelude::*;

#[dukui::preview(golden)]
fn long_titles() -> App {
    notes().model(sample())
}

fn title(words: &str) -> App {
    unreachable!()
}

pub(crate) fn notes() -> App {
    App::new(\"org.example.notes\").window(Notes::default)
}

fn main() -> dukui::Result {
    notes().launch()
}
";

/// A project of a test's own, gone when the test ends.
struct Notes(PathBuf);

impl Notes {
    fn new(name: &str, files: &[(&str, &str)]) -> Notes {
        let folder = format!("app-build-recorded-{name}-{}", std::process::id());
        let notes = Notes(std::env::temp_dir().join(folder));
        for (file, text) in [("Cargo.toml", CARGO)].iter().chain(files) {
            let file = notes.0.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        notes
    }

    fn holds(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    /// The names of the files in `folder`.
    fn has(&self, folder: &str) -> Vec<String> {
        let Ok(files) = fs::read_dir(self.0.join(folder)) else { return Vec::new() };
        let name = |file: std::io::Result<fs::DirEntry>| file.unwrap().file_name();
        let mut names: Vec<_> =
            files.map(|file| name(file).to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// The line that the developer is to write, by where it is said to be.
    fn line(&self, written: &Written) -> String {
        let text = fs::read_to_string(self.0.join(&written.file)).unwrap();
        text.lines().nth(written.line - 1).unwrap().to_owned()
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const TEST: &str = "\
#[test]
fn after_step_12() {
    use dukui::Recording;
    use dukui::access::Role;
    use dukui::testing::TestApp;

    let recording = Recording::read(\"tests/recordings/step-12.jsonl\").unwrap();
    let mut app = TestApp::new(super::notes());
    let played = app.replay(&recording);
    assert!(played.is_whole(), \"{played}\");
    // What does the window show now?
    app.expect(Role::Label, \"\");
}
";

#[test]
fn a_test_goes_to_the_file_with_the_others() {
    let main = format!("#[cfg(test)]\nmod tests;\n{MAIN}");
    let others = "use super::*;\n\n#[test]\nfn one() {}\n";
    let notes = Notes::new("file", &[("src/main.rs", &main), ("src/tests.rs", others)]);
    let written = write(&notes.0, "notes", 12, "{}\n").unwrap();
    assert_eq!(notes.holds("src/tests.rs"), format!("{others}\n{TEST}"));
    assert_eq!(notes.holds("src/main.rs"), main);
    assert_eq!(notes.holds("tests/recordings/step-12.jsonl"), "{}\n");
    assert_eq!(notes.has("src"), ["main.rs", "tests.rs"], "nothing is left beside them");
    let file = Path::new("src").join("tests.rs");
    assert_eq!(written, Written { name: "after_step_12".into(), file, line: 17 });
    assert!(notes.line(&written).ends_with("app.expect(Role::Label, \"\");"));
}

#[test]
fn a_second_test_of_a_step_has_a_name_of_its_own() {
    let main = format!("{MAIN}\n#[cfg(test)]\nmod tests;\n");
    let notes = Notes::new("second", &[("src/main.rs", &main), ("src/tests/mod.rs", "")]);
    let name = |recording: &str| write(&notes.0, "notes", 7, recording).unwrap().name;
    assert_eq!(name("{}"), "after_step_7");
    assert!(notes.holds("src/tests/mod.rs").starts_with("#[test]\nfn after_step_7() {\n"));
    assert_eq!(name("{\"other\":1}"), "after_step_7_2");
    // The same recording is kept once.
    assert_eq!(name("{}"), "after_step_7_3");
    assert_eq!(notes.has("tests/recordings"), ["step-7-2.jsonl", "step-7.jsonl"]);
    let tests = notes.holds("src/tests/mod.rs");
    assert_eq!(tests.matches("(\"tests/recordings/step-7.jsonl\")").count(), 2);
    assert_eq!(tests.matches("(\"tests/recordings/step-7-2.jsonl\")").count(), 1);
    // That of a test that was renamed is not written over.
    let renamed = tests.replace("fn after_step_7_2()", "fn mine()");
    fs::write(notes.0.join("src/tests/mod.rs"), renamed).unwrap();
    assert_eq!(name("{\"third\":1}"), "after_step_7_2");
    assert_eq!(notes.holds("tests/recordings/step-7-2.jsonl"), "{\"other\":1}");
    assert_eq!(notes.holds("tests/recordings/step-7-3.jsonl"), "{\"third\":1}");
}

#[test]
fn a_module_in_the_file_gets_the_test_as_its_last() {
    let others = "\n#[cfg(test)]\nmod tests {\n    // Größe }\n    #[test]\n    fn one() {}\n}\n";
    let main = format!("{MAIN}{others}\nfn after() {{}}\n");
    let notes = Notes::new("inside", &[("src/main.rs", &main)]);
    let written = write(&notes.0, "notes", 12, "{}").unwrap();
    let start = others.strip_suffix("}\n").unwrap();
    let test = indented(TEST, "    ");
    let whole = format!("{MAIN}{start}\n{test}}}\n\nfn after() {{}}\n");
    assert_eq!(notes.holds("src/main.rs"), whole);
    assert!(notes.line(&written).ends_with("app.expect(Role::Label, \"\");"));
}

#[test]
fn an_app_without_tests_gets_their_module() {
    let notes = Notes::new("none", &[("src/main.rs", MAIN.trim_end())]);
    let written = write(&notes.0, "notes", 12, "{}").unwrap();
    let test = indented(TEST, "    ");
    let whole = format!("{MAIN}\n#[cfg(test)]\nmod tests {{\n{test}}}\n");
    assert_eq!(notes.holds("src/main.rs"), whole);
    assert!(notes.line(&written).ends_with("app.expect(Role::Label, \"\");"));
}

#[test]
fn the_line_ends_of_the_file_stay() {
    let main = format!("{MAIN}\n#[cfg(test)]\nmod tests {{\n}}\n").replace('\n', "\r\n");
    let notes = Notes::new("ends", &[("src/main.rs", &main)]);
    let written = write(&notes.0, "notes", 12, "{}").unwrap();
    let whole = notes.holds("src/main.rs");
    assert_eq!(whole.matches('\n').count(), whole.matches("\r\n").count());
    assert!(whole.ends_with("}\r\n}\r\n"), "{whole}");
    assert!(notes.line(&written).ends_with("app.expect(Role::Label, \"\");"));
}

/// The file and the function that a test of the program `notes` begins with.
fn found(notes: &Notes) -> (String, String) {
    let place = place(&notes.0, "notes").unwrap();
    let file: Vec<_> = place.file.iter().map(|part| part.to_string_lossy()).collect();
    (file.join("/"), place.maker)
}

#[test]
fn the_function_that_makes_the_app_is_found_where_the_program_begins() {
    let app = |name: &str| format!("fn {name}() -> dukui::App {{ App::new(\"a\") }}\n");
    let place = |name: &str, files: &[(&str, &str)]| {
        let (file, maker) = found(&Notes::new(name, files));
        format!("{file} {maker}")
    };
    let bins = "[[bin]]\nname = \"import\"\npath = \"app/import.rs\"\n\
                [[bin]]\nname = \"notes\"\npath = \"app/start.rs\"\n";
    let (one, two) = (app("one"), app("two"));
    let files = [
        ("Cargo.toml", bins),
        ("app/import.rs", &two),
        ("app/start.rs", &one),
        ("src/main.rs", MAIN),
    ];
    assert_eq!(place("start", &files), "app/start.rs one");
    let files = [("src/bin/import.rs", &*two), ("src/bin/notes.rs", &one)];
    assert_eq!(place("bin", &files), "src/bin/notes.rs one");
    let files = [("src/bin/import.rs", &*two), ("src/bin/notes/main.rs", &one)];
    assert_eq!(place("bin-folder", &files), "src/bin/notes/main.rs one");
    let main = format!("{one}{two}fn main() {{ if true {{ two().launch() }} }}\n");
    assert_eq!(place("called", &[("src/main.rs", &main)]), "src/main.rs two");
    assert_eq!(place("not-called", &[("src/main.rs", &(one.clone() + &two))]), "src/main.rs one");
    // A program whose app is in its library.
    let main = format!("{}fn main() {{ notes::two().launch() }}", app("empty"));
    let files = [("src/main.rs", &*main), ("src/lib.rs", &(one + &two))];
    assert_eq!(place("library", &files), "src/lib.rs two");
}

#[test]
fn the_file_that_the_module_of_the_tests_names_gets_the_test() {
    let named = |attribute: &str| format!("{MAIN}\n#[cfg(test)]\n{attribute}\nmod tests;\n");
    let files = [
        ("src/main.rs", &*named("#[path = \"main_tests.rs\"]")),
        ("src/main_tests.rs", ""),
        ("src/tests.rs", ""),
    ];
    let notes = Notes::new("named", &files);
    assert_eq!(found(&notes).0, "src/main_tests.rs");
    // The path of another module is not that of the tests.
    let files = [("src/main.rs", &*named("#[path = \"a.rs\"]\nmod a;")), ("src/tests.rs", "")];
    assert_eq!(found(&Notes::new("other", &files)).0, "src/tests.rs");
    let files =
        [("src/main.rs", &*named("#[cfg_attr(unix, path = \"unix.rs\")]")), ("src/tests.rs", "")];
    let notes = Notes::new("unclear", &files);
    let why = write(&notes.0, "notes", 1, "{}").unwrap_err().message;
    assert!(why.starts_with("the file of `mod tests` in "), "{why}");
    assert_eq!(notes.holds("src/tests.rs"), "");
}

#[test]
fn what_is_saved_while_the_test_is_written_stays() {
    let main = format!("{MAIN}\n#[cfg(test)]\nmod tests;\n");
    let other = "#[test]\nfn mine() {}\n";
    // An editor that writes the file anew has just emptied it.
    let notes = Notes::new("meanwhile", &[("src/main.rs", &main), ("src/tests.rs", "")]);
    let saves = std::cell::Cell::new(1);
    let save = || {
        if saves.replace(0) == 1 {
            fs::write(notes.0.join("src/tests.rs"), other).unwrap();
        }
    };
    write_after(&notes.0, "notes", 12, "{}", &save).unwrap();
    assert_eq!(notes.holds("src/tests.rs"), format!("{other}\n{TEST}"));
    assert_eq!(notes.has("src"), ["main.rs", "tests.rs"]);
    assert_eq!(notes.has("tests/recordings"), ["step-12.jsonl"]);
    // The file with the app is the one that is empty.
    let notes = Notes::new("empty-app", &[("src/main.rs", ""), ("src/tests.rs", other)]);
    let save = || fs::write(notes.0.join("src/main.rs"), &main).unwrap();
    write_after(&notes.0, "notes", 12, "{}", &save).unwrap();
    assert_eq!(notes.holds("src/tests.rs"), format!("{other}\n{TEST}"));
}

#[test]
fn a_file_that_is_always_being_saved_is_left_alone() {
    let main = format!("{MAIN}\n#[cfg(test)]\nmod tests;\n");
    let notes = Notes::new("always", &[("src/main.rs", &main), ("src/tests.rs", "")]);
    let saves = std::cell::Cell::new(0);
    let save = || {
        saves.set(saves.get() + 1);
        fs::write(notes.0.join("src/tests.rs"), format!("// {}\n", saves.get())).unwrap();
    };
    let why = write_after(&notes.0, "notes", 12, "{}", &save).unwrap_err();
    assert_eq!(why.message, "the file for the test is being saved all the time");
    assert_eq!(notes.holds("src/tests.rs"), format!("// {TRIES}\n"));
    assert_eq!(notes.has("src"), ["main.rs", "tests.rs"]);
    assert_eq!(notes.has("tests/recordings"), [""; 0], "no test plays it");
}

#[test]
fn a_recording_that_is_there_is_not_written_again() {
    let recording = "tests/recordings/step-12.jsonl";
    let notes = Notes::new("there", &[("src/main.rs", MAIN), (recording, "{}")]);
    let written = || fs::metadata(notes.0.join(recording)).unwrap().modified().unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
    let file = File::options().write(true).open(notes.0.join(recording)).unwrap();
    file.set_modified(old).unwrap();
    let old = written();
    write(&notes.0, "notes", 12, "{}").unwrap();
    assert_eq!(written(), old);
    assert_eq!(notes.has("tests/recordings"), ["step-12.jsonl"]);
}

#[test]
fn an_app_that_goes_on_asking_does_not_fill_the_disk() {
    let notes = Notes::new("asking", &[("src/main.rs", MAIN)]);
    let long = "a".repeat(RECORDING_MOST + 1);
    let why = write(&notes.0, "notes", 1, &long).unwrap_err().message;
    assert_eq!(why, "the recording is longer than an app sends");
    let recordings = notes.0.join("tests/recordings");
    fs::create_dir_all(&recordings).unwrap();
    for number in 0..RECORDINGS_MOST {
        fs::write(recordings.join(format!("{number}.jsonl")), "").unwrap();
    }
    let why = write(&notes.0, "notes", 1, "{}").unwrap_err().message;
    assert!(why.ends_with("recordings holds 200 files"), "{why}");
    assert_eq!(notes.holds("src/main.rs"), MAIN);
    assert_eq!(notes.has("tests/recordings").len(), RECORDINGS_MOST);
}

#[cfg(unix)]
#[test]
fn a_file_behind_a_link_gets_the_test_and_keeps_its_permissions() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let main = format!("{MAIN}\n#[cfg(test)]\nmod tests;\n");
    let notes = Notes::new("link", &[("src/main.rs", &main), ("shared/all.rs", "")]);
    let (link, file) = (notes.0.join("src/tests.rs"), notes.0.join("shared/all.rs"));
    symlink("../shared/all.rs", &link).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    write(&notes.0, "notes", 12, "{}").unwrap();
    assert_eq!(notes.holds("shared/all.rs"), TEST);
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
    assert_eq!(notes.has("shared"), ["all.rs"]);
}

#[test]
fn a_project_that_no_test_can_be_written_into_stays_as_it_was() {
    let refused = |name: &str, main: &str| {
        let notes = Notes::new(name, &[("src/main.rs", main)]);
        let why = write(&notes.0, "notes", 1, "{}").unwrap_err();
        assert_eq!(notes.holds("src/main.rs"), main);
        assert!(notes.has("tests").is_empty());
        why.message
    };
    let no_maker = "fn main() { App::new(\"a\").launch() }";
    let message = "no function of the app's code makes the app for a test";
    assert_eq!(refused("no-maker", no_maker), message);
    assert!(refused("not-whole", "fn main() {").contains("main.rs is not whole: "));
    let gone = format!("{MAIN}mod tests;");
    assert!(refused("gone", &gone).starts_with("the file of `mod tests` in "));
}
