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
    let written = write(&notes.0, 12, "{}\n").unwrap();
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
    let name = |recording: &str| write(&notes.0, 7, recording).unwrap().name;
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
    let written = write(&notes.0, 12, "{}").unwrap();
    let start = others.strip_suffix("}\n").unwrap();
    let test = indented(TEST, "    ");
    let whole = format!("{MAIN}{start}\n{test}}}\n\nfn after() {{}}\n");
    assert_eq!(notes.holds("src/main.rs"), whole);
    assert!(notes.line(&written).ends_with("app.expect(Role::Label, \"\");"));
}

#[test]
fn an_app_without_tests_gets_their_module() {
    let notes = Notes::new("none", &[("src/main.rs", MAIN.trim_end())]);
    let written = write(&notes.0, 12, "{}").unwrap();
    let test = indented(TEST, "    ");
    let whole = format!("{MAIN}\n#[cfg(test)]\nmod tests {{\n{test}}}\n");
    assert_eq!(notes.holds("src/main.rs"), whole);
    assert!(notes.line(&written).ends_with("app.expect(Role::Label, \"\");"));
}

#[test]
fn the_line_ends_of_the_file_stay() {
    let main = format!("{MAIN}\n#[cfg(test)]\nmod tests {{\n}}\n").replace('\n', "\r\n");
    let notes = Notes::new("ends", &[("src/main.rs", &main)]);
    let written = write(&notes.0, 12, "{}").unwrap();
    let whole = notes.holds("src/main.rs");
    assert_eq!(whole.matches('\n').count(), whole.matches("\r\n").count());
    assert!(whole.ends_with("}\r\n}\r\n"), "{whole}");
    assert!(notes.line(&written).ends_with("app.expect(Role::Label, \"\");"));
}

#[test]
fn the_function_that_makes_the_app_is_found_where_the_program_begins() {
    let bin = "[[bin]]\nname = \"notes\"\npath = \"app/start.rs\"\n";
    let whole = "fn one() -> dukui::App { App::new(\"a\") }\nfn two() -> App { one() }\n";
    let files = [("Cargo.toml", bin), ("app/start.rs", whole), ("src/main.rs", MAIN)];
    let notes = Notes::new("start", &files);
    assert_eq!(place(&notes.0).unwrap().1, "one");
    // A program whose app is in its library.
    let files = [("src/main.rs", "fn main() { notes::app().launch() }"), ("src/lib.rs", whole)];
    let notes = Notes::new("library", &files);
    let (root, maker, _) = place(&notes.0).unwrap();
    assert_eq!((root, maker.as_str()), (Path::new("src").join("lib.rs"), "one"));
    let main = format!("{whole}fn main() {{ if true {{ two().launch() }} }}\n");
    let notes = Notes::new("called", &[("src/main.rs", &main)]);
    assert_eq!(place(&notes.0).unwrap().1, "two");
}

#[test]
fn a_project_that_no_test_can_be_written_into_stays_as_it_was() {
    let refused = |name: &str, main: &str| {
        let notes = Notes::new(name, &[("src/main.rs", main)]);
        let why = write(&notes.0, 1, "{}").unwrap_err();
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
