// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Watches of small projects: most with a script in Cargo's place, which
//! builds at once or when it is let go, and one with Cargo itself.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use app_build::cargo::Package;

use super::*;
use crate::kept;
use crate::testing::{Plain, Scratch, package_of};
use crate::{Level, News, Problem};

/// Any news comes within this time on the slowest computer that tests.
const COMES: Duration = Duration::from_secs(60);
/// No news comes that has not come after this time.
const SILENCE: Duration = Duration::from_millis(400);

/// A project that is followed.
struct Project {
    watch: Option<Watch>,
    heard: Receiver<News>,
    folder: Scratch,
}

impl Project {
    fn start(folder: Scratch, commands: impl Commands, polled: bool) -> Project {
        files_age();
        let (sender, heard) = mpsc::channel();
        let news = move |news| drop(sender.send(news));
        let watch = Watch::with(Arc::new(commands), folder.path(), polled, news).unwrap();
        Project { watch: Some(watch), heard, folder }
    }

    /// The next news, but for what Cargo says.
    fn next(&self) -> News {
        loop {
            match self.heard.recv_timeout(COMES).expect("there is news") {
                News::Said(_) => {}
                news => return news,
            }
        }
    }

    /// That a build begins, and for which files.
    fn begins(&self, files: &[&str]) {
        match self.next() {
            News::Building { files: begun, .. } => assert_eq!(begun, self.at(files)),
            other => panic!("{other:?} and not a build of {files:?}"),
        }
    }

    fn is_silent(&self) {
        if let Ok(news) = self.heard.recv_timeout(SILENCE) {
            panic!("{news:?}");
        }
    }

    fn at(&self, files: &[&str]) -> Vec<PathBuf> {
        files.iter().map(|file| self.folder.at(file)).collect()
    }
}

/// Waits until the files written so far are older than what comes next, as
/// those of a project are: one saved as a build begins may be built again.
fn files_age() {
    std::thread::sleep(2 * files::FINE_TICK);
}

/// What the copy `program` of a build's writes to its standard output.
fn said_by(program: &Path) -> Vec<u8> {
    let program = kept::start(Command::new(program).stdout(Stdio::piped())).unwrap();
    program.wait_with_output().unwrap().stdout
}

#[test]
fn cargo_builds_what_changed_and_says_what_is_wrong_where() {
    let folder = Scratch::new("watch-cargo");
    folder.write(
        "Cargo.toml",
        "[package]\nname = \"notes\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n",
    );
    folder.write("src/lib.rs", "pub const WORDS: &str = include_str!(\"../words\");\n");
    folder.write("src/main.rs", "fn main() { println!(\"{}\", notes::WORDS); }\n");
    folder.write("words", "one");
    folder.write("README.md", "one");
    let commands = Plain(package_of(&folder));
    let project = Project::start(folder, commands, false);
    project.begins(&[]);
    let said = |project: &Project| match project.next() {
        News::Built { programs, .. } => said_by(&programs[0]),
        other => panic!("{other:?}"),
    };
    assert_eq!(said(&project).trim_ascii(), b"one");
    // Cargo wrote its lock and its builds, and neither is a change.
    project.is_silent();
    project.folder.write("words", "two");
    project.begins(&["words"]);
    assert_eq!(said(&project).trim_ascii(), b"two");
    project.folder.write("README.md", "two");
    project.is_silent();
    // A file that no other names changes nothing.
    project.folder.write("src/more.rs", "");
    project.begins(&["src/more.rs"]);
    assert_eq!(project.next(), News::Unchanged);

    project.folder.write("src/main.rs", "fn main() {\n    word();\n}\n");
    project.begins(&["src/main.rs"]);
    let News::Failed { problems, .. } = project.next() else { panic!("it does not build") };
    let problem = &problems[0];
    assert_eq!((problem.level, problem.code.as_deref()), (Level::Error, Some("E0425")));
    assert_eq!(problem.file.as_deref(), Some(&*project.folder.at("src/main.rs")));
    assert_eq!((problem.line, problem.column, problem.marked), (2, 5, (4, 8)));
    assert_eq!(problem.text, "    word();");
    assert!(problem.rendered.contains("not found in this scope"), "{}", problem.rendered);
    assert_eq!(problems.len(), 1, "how many there are is no problem of its own: {problems:?}");

    let manifest = fs::read_to_string(project.folder.at("Cargo.toml")).unwrap();
    project.folder.write("Cargo.toml", &format!("{manifest}[dependecies]\n"));
    project.begins(&["Cargo.toml"]);
    let News::Failed { problems, .. } = project.next() else { panic!("it does not build") };
    let warning = &problems[1];
    assert_eq!((warning.level, warning.file.as_ref()), (Level::Warning, None));
    assert!(warning.message.ends_with("unused manifest key: dependecies"), "{warning:?}");

    project.folder.write("Cargo.toml", "[package]\nname = 5\n");
    project.begins(&["Cargo.toml"]);
    let News::Failed { problems, .. } = project.next() else { panic!("it does not build") };
    assert_eq!(problems[0].file.as_deref(), Some(&*project.folder.at("Cargo.toml")));
    assert_eq!((problems[0].line, problems[0].text.as_str()), (2, "name = 5"));
    drop(project.watch);
    assert!(project.heard.recv().is_err(), "a watch that ended has no more news");
}

/// A workspace with the app `notes` in `app`, which takes the crate
/// `shared` and a file that lie beside it, and with `other`, which it does
/// not take.
fn workspace(name: &str) -> Project {
    let folder = Scratch::new(name);
    let package = |name: &str, more: &str| {
        let head = "version = \"1.0.0\"\nedition = \"2024\"\n[lib]\n[dependencies]\n";
        format!("[package]\nname = \"{name}\"\n{head}{more}")
    };
    folder.write(
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"shared\", \"other\"]\n",
    );
    folder.write("app/Cargo.toml", &package("notes", "shared = { path = \"../shared\" }\n"));
    folder.write("app/src/lib.rs", "pub const WORDS: &str = include_str!(\"../../words\");\n");
    folder.write(
        "app/src/main.rs",
        "fn main() { println!(\"{} {}\", notes::WORDS.trim(), shared::WORDS); }\n",
    );
    folder.write("words", "one");
    folder.write_long_ago("shared/Cargo.toml", &package("shared", ""));
    folder.write("shared/src/lib.rs", "pub const WORDS: &str = \"shared\";\n");
    folder.write_long_ago("other/Cargo.toml", &package("other", ""));
    folder.write("other/src/lib.rs", "");
    let package = Package { manifest: folder.at("app/Cargo.toml"), ..package_of(&folder) };
    Project::start(folder, Plain(package), false)
}

impl Project {
    /// What the program says that the build which runs gives.
    fn says(&self) -> String {
        match self.next() {
            News::Built { programs, .. } => {
                String::from_utf8(said_by(&programs[0])).unwrap().trim().to_string()
            }
            other => panic!("{other:?} and not a program"),
        }
    }

    fn fails(&self) -> Vec<Problem> {
        match self.next() {
            News::Failed { problems, .. } => problems,
            other => panic!("{other:?}, and it does not build"),
        }
    }
}

#[test]
fn a_file_beside_the_package_that_the_program_is_built_from_is_followed() {
    let project = workspace("watch-beside");
    project.begins(&[]);
    assert_eq!(project.says(), "one shared");
    project.is_silent();
    project.folder.write("words", "two");
    project.begins(&["words"]);
    assert_eq!(project.says(), "two shared");
    // Cargo reads the `Cargo.toml` of each member, whoever takes it.
    project.folder.write("other/Cargo.toml", "[package]\nname = 5\n");
    project.begins(&["other/Cargo.toml"]);
    project.fails();
    project.folder.write("other/src/lib.rs", "wrong");
    project.is_silent();
}

#[test]
fn a_file_that_git_ignores_is_followed_once_the_program_is_built_from_it() {
    let project = workspace("watch-ignored");
    project.begins(&[]);
    assert_eq!(project.says(), "one shared");
    project.folder.write("app/.gitignore", "key\n");
    project.folder.write("app/key", "secret");
    project.is_silent();
    let lib = "pub const WORDS: &str = include_str!(\"../key\");\n";
    project.folder.write("app/src/lib.rs", lib);
    project.begins(&["app/src/lib.rs"]);
    assert_eq!(project.says(), "secret shared");
    for words in ["other", "third"] {
        project.folder.write("app/key", words);
        project.begins(&["app/key"]);
        assert_eq!(project.says(), format!("{words} shared"));
    }
    project.folder.write("words", "no more in it");
    project.is_silent();
}

#[test]
fn a_new_crate_that_cargo_cannot_read_is_followed_until_it_can() {
    let project = workspace("watch-new-crate");
    project.begins(&[]);
    assert_eq!(project.says(), "one shared");
    project.folder.write("extra/Cargo.toml", "[package]\nname = 5\n");
    project.folder.write("extra/src/lib.rs", "");
    let manifest = fs::read_to_string(project.folder.at("app/Cargo.toml")).unwrap();
    let manifest = format!("{manifest}extra = {{ path = \"../extra\" }}\n");
    project.folder.write("app/Cargo.toml", &manifest);
    project.begins(&["app/Cargo.toml"]);
    let problem = project.fails().remove(0);
    assert_eq!(problem.file.as_deref(), Some(&*project.folder.at("extra/Cargo.toml")));
    let right = "[package]\nname = \"extra\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\n";
    project.folder.write("extra/Cargo.toml", right);
    project.begins(&["extra/Cargo.toml"]);
    // It takes a crate more and is the same program.
    assert!(matches!(project.next(), News::Unchanged | News::Built { .. }));
    project.folder.write("extra/src/lib.rs", "wrong");
    project.begins(&["extra/src/lib.rs"]);
    project.fails();
}

#[test]
fn what_cargo_does_is_told_from_what_it_warns_of() {
    for (line, does) in [
        ("   Compiling serde v1.0.229", true),
        ("    Finished `dev` profile [unoptimized] target(s) in 0.10s", true),
        ("      Adding errno v0.3.14", true),
        ("warning: unused manifest key: dependecies", false),
        ("  --> Cargo.toml:9:8", false),
        ("9 | [broken in two words", false),
        ("", false),
    ] {
        assert_eq!(is_progress(line), does, "{line}");
    }
}

#[test]
fn a_crate_that_the_app_takes_no_more_can_go_away() {
    let project = workspace("watch-crate-gone");
    project.begins(&[]);
    assert_eq!(project.says(), "one shared");
    // Its files go in one step, and what is saved after them one at a time:
    // a build may begin between any two saves.
    fs::rename(project.folder.at("shared"), project.folder.at("aside")).unwrap();
    project.begins(&["shared/Cargo.toml", "shared/src/lib.rs"]);
    project.fails();
    let manifest = fs::read_to_string(project.folder.at("app/Cargo.toml")).unwrap();
    let manifest = manifest.replace("shared = { path = \"../shared\" }\n", "");
    let members = "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"other\"]\n";
    for (file, text) in [("Cargo.toml", members), ("app/Cargo.toml", &manifest)] {
        project.folder.write(file, text);
        project.begins(&[file]);
        project.fails();
    }
    project.folder.write("app/src/main.rs", "fn main() { println!(\"alone\"); }\n");
    project.begins(&["app/src/main.rs"]);
    assert_eq!(project.says(), "alone");
    project.is_silent();
}

#[test]
fn a_crate_that_goes_away_and_comes_back_is_followed_on() {
    let project = workspace("watch-crate-back");
    project.begins(&[]);
    assert_eq!(project.says(), "one shared");
    let (shared, aside) = (project.folder.at("shared"), project.folder.at("aside"));
    fs::rename(&shared, &aside).unwrap();
    project.begins(&["shared/Cargo.toml", "shared/src/lib.rs"]);
    project.fails();
    fs::rename(&aside, &shared).unwrap();
    assert_eq!(project.next(), News::Unchanged);
    project.folder.write("shared/src/lib.rs", "pub const WORDS: &str = \"back\";\n");
    project.begins(&["shared/src/lib.rs"]);
    assert_eq!(project.says(), "one back");
}

#[cfg(unix)]
#[test]
fn a_file_behind_a_link_is_followed_where_it_is() {
    let folder = Scratch::new("watch-links");
    let project = folder.at("project");
    folder.write(
        "project/Cargo.toml",
        "[package]\nname = \"notes\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\n[workspace]\n",
    );
    folder.write("project/src/lib.rs", "pub mod file;\npub mod common;\n");
    folder.write(
        "project/src/main.rs",
        "fn main() { println!(\"{} {}\", notes::file::WORDS, notes::common::WORDS); }\n",
    );
    folder.write("a/file.rs", "pub const WORDS: &str = \"one\";\n");
    folder.write("b/mod.rs", "pub const WORDS: &str = \"one\";\n");
    std::os::unix::fs::symlink(folder.at("a/file.rs"), project.join("src/file.rs")).unwrap();
    std::os::unix::fs::symlink(folder.at("b"), project.join("src/common")).unwrap();
    let package = Package {
        manifest: project.join("Cargo.toml"),
        workspace: project.clone(),
        target: project.join("target"),
        ..package_of(&folder)
    };
    let project = Project::start(folder, Plain(package), false);
    project.begins(&[]);
    assert_eq!(project.says(), "one one");
    project.is_silent();
    project.folder.write("a/file.rs", "pub const WORDS: &str = \"two\";\n");
    project.begins(&["project/src/file.rs"]);
    assert_eq!(project.says(), "two one");
    project.folder.write("b/mod.rs", "pub const WORDS: &str = \"three\";\n");
    project.begins(&["project/src/common/mod.rs"]);
    assert_eq!(project.says(), "two three");
}

#[cfg(unix)]
mod with_a_script {
    use super::*;

    /// Builds the program, which is a copy of `src/main.rs`, and of `key` if
    /// there is one as the build begins, once there is no `target/hold`. It is
    /// wrong with `wrong` in it.
    const BUILD: &str = r#"
        cd "$1" || exit 1
        : > target/key
        if [ -e key ]; then cp key target/key; fi
        echo >> target/builds
        while [ -e target/hold ]; do sleep 0.01; done
        if grep -q wrong src/main.rs; then
            echo '{"reason":"compiler-message","message":{"level":"error","message":"wrong","spans":[]}}'
            exit 101
        fi
        fresh=false
        cat src/main.rs target/key > target/new
        if cmp -s target/new target/notes; then fresh=true; fi
        mv target/new target/notes
        echo "target/notes: src/main.rs i18n/en-US/notes.ftl $(ls key 2> target/none)" > target/notes.d
        echo '{"reason":"compiler-artifact","manifest_path":"'"$1"'/Cargo.toml",
               "target":{"name":"notes"},"profile":{"test":false},"fresh":'$fresh',
               "filenames":["'"$1"'/target/notes"],"executable":"'"$1"'/target/notes"}' | tr -d '\n'
        echo
    "#;

    /// Writes the lock, and says that there is one package, and the one in the
    /// folder that `target/store` names if that is there.
    const SETTLE: &str = r#"
        cd "$1" || exit 1
        echo >> target/settled
        while [ -e target/hold-crates ]; do sleep 0.01; done
        cp Cargo.toml Cargo.lock
        store=
        node=
        if [ -e target/store ]; then
            store=',{"id":"store","source":null,"manifest_path":"'"$(cat target/store)"'/Cargo.toml",
                    "targets":[]}'
            node='"store"'
        fi
        echo '{"packages":[{"id":"notes","source":null,"manifest_path":"'"$1"'/Cargo.toml",
               "targets":[]}'"$store"'],
               "resolve":{"nodes":[{"id":"notes","dependencies":['"$node"']},
                                   {"id":"store","dependencies":[]}]}}'
    "#;

    struct Script(Package);

    impl Script {
        fn run(&self, script: &str) -> Result<Command> {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", script, "cargo"]).arg(&self.0.workspace);
            Ok(cmd)
        }
    }

    impl Commands for Script {
        fn package(&self) -> &Package {
            &self.0
        }

        fn kit(&self) -> &Path {
            Path::new("/no-kit")
        }

        fn settle(&self, moved: &dyn Fn(&str)) -> Result<Command> {
            moved("libc 0.2.180 to 0.2.186");
            self.run(SETTLE)
        }

        fn build(&self, _: bool) -> Result<Command> {
            self.run(BUILD)
        }

        fn builds_tests(&self) -> bool {
            false
        }
    }

    /// A project whose first build has ended.
    fn project(name: &str, polled: bool) -> Project {
        let folder = Scratch::new(name);
        folder.write("Cargo.toml", "one");
        folder.write("src/main.rs", "one");
        folder.write("i18n/en-US/notes.ftl", "one");
        folder.write("i18n/de/notes.ftl", "one");
        folder.write("target/x", "");
        let commands = Script(package_of(&folder));
        let project = Project::start(folder, commands, polled);
        if polled {
            assert_eq!(project.next(), News::Polled);
        }
        project.begins(&[]);
        assert_eq!(project.next(), News::Moved("libc 0.2.180 to 0.2.186".into()));
        assert_eq!(project.ends(), "one");
        project
    }

    impl Project {
        fn main(&self, text: &str) {
            self.folder.write("src/main.rs", text);
        }

        /// That a build ends well, and the text of the program it gave.
        fn ends(&self) -> String {
            match self.next() {
                News::Built { programs, .. } => fs::read_to_string(&programs[0]).unwrap(),
                other => panic!("{other:?} and not a program"),
            }
        }

        fn assets(&self, files: &[&str]) {
            match self.next() {
                News::Assets { files: changed, .. } => assert_eq!(changed, self.at(files)),
                other => panic!("{other:?} and not assets"),
            }
        }

        /// How many times the script `name` ran.
        fn count(&self, name: &str) -> usize {
            fs::read_to_string(self.folder.at("target").join(name)).unwrap().lines().count()
        }

        /// Has the builds from now on wait.
        fn hold(&self) {
            self.folder.write("target/hold", "");
        }

        fn let_go(&self) {
            fs::remove_file(self.folder.at("target/hold")).unwrap();
        }

        /// Waits until the script `build` has started `count` times.
        fn started(&self, count: usize) {
            self.ran("builds", count);
        }

        /// Waits until the script `name` has started `count` times.
        fn ran(&self, name: &str, count: usize) {
            let began = Instant::now();
            while self.count(name) < count {
                assert!(began.elapsed() < COMES, "it starts");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// A program that has the file `key`, which Git ignores.
    fn with_a_key(name: &str) -> Scratch {
        let folder = Scratch::new(name);
        for (file, text) in [("Cargo.toml", "one"), ("target/builds", ""), ("src/main.rs", "one ")]
        {
            folder.write(file, text);
        }
        folder.write(".gitignore", "key\n");
        folder.write_long_ago("key", "first");
        folder
    }

    #[test]
    fn a_file_that_is_saved_as_a_program_is_told_that_first_has_it_is_built_again() {
        let folder = with_a_key("watch-key-told");
        let (sender, heard) = mpsc::channel();
        let key = folder.at("key");
        let mut saves = Some("second");
        // Whoever is told may save it at once.
        let news = move |news| {
            if let (News::Built { .. }, Some(text)) = (&news, saves) {
                fs::write(&key, text).unwrap();
                saves = None;
            }
            drop(sender.send(news));
        };
        let commands = Arc::new(Script(package_of(&folder)));
        files_age();
        let watch = Watch::with(commands, folder.path(), false, news).unwrap();
        let project = Project { watch: Some(watch), heard, folder };
        project.begins(&[]);
        assert!(matches!(project.next(), News::Moved(_)));
        assert_eq!(project.ends(), "one first");
        project.begins(&["key"]);
        assert_eq!(project.ends(), "one second");
        project.is_silent();
    }

    #[test]
    fn a_file_that_is_saved_while_the_first_program_with_it_is_built_is_built_again() {
        let folder = with_a_key("watch-key-meanwhile");
        folder.write("target/hold", "");
        let commands = Script(package_of(&folder));
        let project = Project::start(folder, commands, false);
        project.begins(&[]);
        assert!(matches!(project.next(), News::Moved(_)));
        project.started(1);
        project.folder.write("key", "second");
        project.let_go();
        assert_eq!(project.ends(), "one first");
        project.begins(&["key"]);
        assert_eq!(project.ends(), "one second");
        project.is_silent();
    }

    #[test]
    fn what_names_the_crates_and_is_saved_while_they_are_settled_settles_them_again() {
        let (folder, store) = (with_a_key("watch-settle"), Scratch::new("watch-store"));
        store.write_long_ago("Cargo.toml", "one");
        store.write("src/lib.rs", "one");
        folder.write("target/store", store.path().to_str().unwrap());
        folder.write("target/hold-crates", "");
        folder.write("target/settled", "");
        let commands = Script(package_of(&folder));
        let project = Project::start(folder, commands, false);
        project.begins(&[]);
        project.ran("settled", 1);
        store.write("Cargo.toml", "two");
        store.write("src/lib.rs", "two");
        fs::remove_file(project.folder.at("target/hold-crates")).unwrap();
        assert!(matches!(project.next(), News::Moved(_)));
        assert_eq!(project.ends(), "one first");
        // The build began after the code was saved, and has it.
        let News::Building { files, .. } = project.next() else { panic!("another begins") };
        assert_eq!(files, [store.at("Cargo.toml")]);
        assert!(matches!(project.next(), News::Moved(_)));
        assert_eq!(project.next(), News::Unchanged);
        assert_eq!((project.count("settled"), project.count("builds")), (2, 2));
        project.is_silent();
    }

    #[test]
    fn a_change_is_built_and_says_when_it_was_saved() {
        let project = project("watch-change", false);
        project.is_silent();
        project.main("two");
        let written = fs::metadata(project.folder.at("src/main.rs")).unwrap().modified().unwrap();
        project.begins(&["src/main.rs"]);
        let News::Built { programs, saved, took, warnings } = project.next() else { panic!() };
        assert_eq!(fs::read_to_string(&programs[0]).unwrap(), "two");
        assert_eq!((saved, warnings), (written, Vec::new()));
        assert!(took < saved.elapsed().unwrap());
        assert_eq!((project.count("builds"), project.count("settled")), (2, 1));
    }

    #[test]
    fn code_that_is_wrong_and_then_as_it_was_is_not_built_again() {
        let project = project("watch-wrong", false);
        project.main("wrong");
        project.begins(&["src/main.rs"]);
        let News::Failed { problems, .. } = project.next() else { panic!() };
        assert_eq!(problems[0].message, "wrong");
        project.main("one");
        assert_eq!(project.next(), News::Unchanged);
        project.is_silent();
        assert_eq!(project.count("builds"), 2);
        project.main("two");
        project.begins(&["src/main.rs"]);
        assert_eq!(project.ends(), "two");
    }

    #[test]
    fn a_save_during_a_build_is_built_when_that_ends() {
        let project = project("watch-during", false);
        project.hold();
        project.main("two");
        project.begins(&["src/main.rs"]);
        project.started(2);
        project.main("three");
        project.is_silent();
        project.let_go();
        assert_eq!(project.ends(), "three", "the script reads the file as late as this");
        project.begins(&["src/main.rs"]);
        assert_eq!(project.next(), News::Unchanged);
    }

    #[test]
    fn what_is_wrong_is_not_said_of_code_that_is_mended_by_then() {
        let project = project("watch-stale", false);
        project.hold();
        project.main("wrong");
        project.begins(&["src/main.rs"]);
        project.started(2);
        project.folder.write("src/more.rs", "");
        project.is_silent();
        project.let_go();
        project.begins(&["src/more.rs"]);
        assert!(matches!(project.next(), News::Failed { .. }), "it is still wrong");
    }

    #[test]
    fn files_that_are_as_they_were_built_stop_the_build() {
        let project = project("watch-back", false);
        project.hold();
        project.main("two");
        project.begins(&["src/main.rs"]);
        project.started(2);
        project.main("one");
        assert_eq!(project.next(), News::Unchanged);
        project.is_silent();
        // The one that was held is gone, or the next would wait for it.
        project.main("three");
        project.begins(&["src/main.rs"]);
        project.started(3);
        project.let_go();
        assert_eq!(project.ends(), "three");
    }

    #[test]
    fn words_are_told_at_once_and_only_what_the_code_reads_is_built() {
        let project = project("watch-assets", false);
        project.folder.write("i18n/de/notes.ftl", "two");
        project.assets(&["i18n/de/notes.ftl"]);
        project.folder.write("README.md", "two");
        project.is_silent();
        project.folder.write("i18n/en-US/notes.ftl", "two");
        project.begins(&["i18n/en-US/notes.ftl"]);
        project.assets(&["i18n/en-US/notes.ftl"]);
        assert_eq!(project.next(), News::Unchanged, "the script's program does not hold them");
        project.folder.write(
            "bundle.toml",
            "id = \"org.example.notes\"\nname = \"Notes\"\nicon = \"x\"\nsdk = \"1.0\"\n\
             kind = \"app\"\n[files]\nfolders = [\"pages\"]\n",
        );
        project.assets(&["bundle.toml"]);
        project.folder.write("pages/index.html", "one");
        project.assets(&["pages/index.html"]);
        assert_eq!(project.count("builds"), 2);
    }

    #[test]
    fn a_change_of_the_crates_settles_them_and_the_lock_cargo_writes_is_none() {
        let project = project("watch-crates", false);
        project.folder.write("Cargo.toml", "two");
        project.begins(&["Cargo.toml"]);
        assert!(matches!(project.next(), News::Moved(_)));
        assert_eq!(project.next(), News::Unchanged);
        project.is_silent();
        assert_eq!((project.count("builds"), project.count("settled")), (2, 2));
        project.folder.write("Cargo.lock", "a hand's");
        project.begins(&["Cargo.lock"]);
        assert!(matches!(project.next(), News::Moved(_)));
        assert_eq!(project.next(), News::Unchanged);
        assert_eq!(project.count("settled"), 3);
    }

    #[test]
    fn crates_that_change_while_they_are_settled_are_settled_again() {
        let project = project("watch-crates-twice", false);
        project.folder.write("target/hold-crates", "");
        project.folder.write("Cargo.toml", "two");
        project.begins(&["Cargo.toml"]);
        assert!(matches!(project.next(), News::Moved(_)));
        project.ran("settled", 2);
        project.folder.write("Cargo.toml", "three");
        project.is_silent();
        fs::remove_file(project.folder.at("target/hold-crates")).unwrap();
        assert_eq!(project.next(), News::Unchanged);
        project.begins(&["Cargo.toml"]);
        assert!(matches!(project.next(), News::Moved(_)), "the crates of the last save");
        assert_eq!(project.next(), News::Unchanged);
        assert_eq!(project.count("settled"), 3);
        project.is_silent();
    }

    #[test]
    fn a_program_that_another_dukovo_built_is_new_to_this_watch() {
        let project = project("watch-two", false);
        // Cargo then has nothing to do, and says so.
        project.folder.write("target/notes", "two");
        project.main("two");
        project.begins(&["src/main.rs"]);
        assert_eq!(project.ends(), "two");
    }

    #[test]
    fn a_program_stays_while_the_builds_after_it_change_nothing() {
        let project = project("watch-stays", false);
        project.main("two");
        project.begins(&["src/main.rs"]);
        let News::Built { programs, .. } = project.next() else { panic!() };
        for text in ["", "1", "2"] {
            project.folder.write("src/more.rs", text);
            project.begins(&["src/more.rs"]);
            assert_eq!(project.next(), News::Unchanged);
        }
        assert_eq!(fs::read_to_string(&programs[0]).unwrap(), "two", "the app runs it still");
    }

    #[test]
    fn a_build_that_is_asked_for_gives_the_program_though_it_is_the_same() {
        let project = project("watch-again", false);
        project.watch.as_ref().unwrap().build_again();
        project.begins(&[]);
        assert_eq!(project.ends(), "one");
    }

    #[test]
    fn files_that_give_no_notices_are_looked_at_each_second() {
        let project = project("watch-polled", true);
        project.is_silent();
        project.main("two");
        project.begins(&["src/main.rs"]);
        assert_eq!(project.ends(), "two");
    }

    #[test]
    fn a_folder_that_goes_away_and_comes_back_is_followed_on() {
        let project = project("watch-gone", false);
        let (src, aside) = (project.folder.path(), project.folder.path().with_extension("aside"));
        fs::rename(src, &aside).unwrap();
        let News::Failed { problems, .. } = project.next() else { panic!() };
        assert!(problems[0].message.starts_with("reading "), "{problems:?}");
        fs::rename(&aside, src).unwrap();
        assert_eq!(project.next(), News::Unchanged);
        project.main("two");
        project.begins(&["src/main.rs"]);
        assert_eq!(project.ends(), "two");
    }

    #[test]
    fn code_that_does_not_build_is_built_again_once_its_folder_is_back() {
        let project = project("watch-gone-wrong", false);
        project.main("wrong");
        project.begins(&["src/main.rs"]);
        assert_eq!(project.fails()[0].message, "wrong");
        let (src, aside) = (project.folder.path(), project.folder.path().with_extension("aside"));
        fs::rename(src, &aside).unwrap();
        project.fails();
        fs::rename(&aside, src).unwrap();
        project.begins(&[]);
        assert_eq!(project.fails()[0].message, "wrong");
        project.is_silent();
    }

    #[test]
    fn a_change_whose_build_failed_while_the_folder_was_gone_is_built_once_it_is_back() {
        let project = project("watch-gone-during", false);
        project.hold();
        project.main("two");
        project.begins(&["src/main.rs"]);
        project.started(2);
        let (src, aside) = (project.folder.path(), project.folder.path().with_extension("aside"));
        fs::rename(src, &aside).unwrap();
        project.fails();
        // The build does not find what was saved.
        let main = aside.join("src/main.rs");
        fs::write(&main, "wrong").unwrap();
        fs::remove_file(aside.join("target/hold")).unwrap();
        project.fails();
        fs::write(&main, "two").unwrap();
        fs::rename(&aside, src).unwrap();
        project.begins(&[]);
        assert_eq!(project.ends(), "two");
        project.is_silent();
    }

    #[test]
    fn a_watch_that_ends_stops_its_build_and_leaves_no_program() {
        let mut project = project("watch-end", false);
        project.hold();
        project.main("two");
        project.begins(&["src/main.rs"]);
        project.started(2);
        let began = Instant::now();
        drop(project.watch.take());
        assert!(began.elapsed() < COMES / 4, "it did not wait for the build");
        let left = fs::read_dir(project.folder.at("target/dukovo/watch/0")).unwrap();
        assert_eq!(left.count(), 1, "the lock");
    }
}
