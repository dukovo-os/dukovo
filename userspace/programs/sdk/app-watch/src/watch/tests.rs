// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Watches of small projects: most with a script in Cargo's place, which
//! builds at once or when it is let go, and one with Cargo itself.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use app_build::cargo::Package;

use super::*;
use crate::testing::Scratch;
use crate::{Level, News};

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

fn package(folder: &Scratch) -> Package {
    Package {
        manifest: folder.at("Cargo.toml"),
        name: "notes".into(),
        program: "notes".into(),
        workspace: folder.path().into(),
        target: folder.at("target"),
    }
}

/// Cargo as it is, on a package that needs nothing.
struct Plain(Package);

impl Plain {
    fn cargo(&self, words: &[&str]) -> Result<Command> {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
        let mut cmd = Command::new(cargo);
        cmd.args(words).args(["--offline", "--manifest-path"]).arg(&self.0.manifest);
        cmd.env("CARGO_TARGET_DIR", &self.0.target);
        Ok(cmd)
    }
}

impl Commands for Plain {
    fn package(&self) -> &Package {
        &self.0
    }

    fn kit(&self) -> &Path {
        Path::new("/no-kit")
    }

    fn settle(&self, _: &dyn Fn(&str)) -> Result<Command> {
        self.cargo(&["metadata", "--format-version", "1"])
    }

    fn build(&self, library: bool) -> Result<Command> {
        assert!(library, "Cargo says that there is one");
        self.cargo(&["build", "--message-format", "json"])
    }

    fn builds_tests(&self) -> bool {
        false
    }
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
    let commands = Plain(package(&folder));
    let project = Project::start(folder, commands, false);
    project.begins(&[]);
    let said = |project: &Project| match project.next() {
        News::Built { programs, .. } => Command::new(&programs[0]).output().unwrap().stdout,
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

    project.folder.write("Cargo.toml", "[package]\nname = 5\n");
    project.begins(&["Cargo.toml"]);
    let News::Failed { problems, .. } = project.next() else { panic!("it does not build") };
    assert_eq!(problems[0].file.as_deref(), Some(&*project.folder.at("Cargo.toml")));
    assert_eq!((problems[0].line, problems[0].text.as_str()), (2, "name = 5"));
    drop(project.watch);
    assert!(project.heard.recv().is_err(), "a watch that ended has no more news");
}

#[cfg(unix)]
mod with_a_script {
    use std::fs;

    use super::*;

    /// Builds the program, which is a copy of `src/main.rs`, once there is no
    /// `target/hold`. It is wrong with `wrong` in it.
    const BUILD: &str = r#"
        cd "$1" || exit 1
        echo >> target/builds
        while [ -e target/hold ]; do sleep 0.01; done
        if grep -q wrong src/main.rs; then
            echo '{"reason":"compiler-message","message":{"level":"error","message":"wrong","spans":[]}}'
            exit 101
        fi
        fresh=false
        if cmp -s src/main.rs target/notes; then fresh=true; fi
        cp src/main.rs target/notes
        echo 'target/notes: src/main.rs i18n/en-US/notes.ftl' > target/notes.d
        echo '{"reason":"compiler-artifact","manifest_path":"'"$1"'/Cargo.toml",
               "target":{"name":"notes"},"profile":{"test":false},"fresh":'$fresh',
               "filenames":["'"$1"'/target/notes"],"executable":"'"$1"'/target/notes"}' | tr -d '\n'
        echo
    "#;

    /// Writes the lock, and says that there is one package.
    const SETTLE: &str = r#"
        cd "$1" || exit 1
        echo >> target/settled
        cp Cargo.toml Cargo.lock
        echo '{"packages":[{"id":"notes","source":null,"manifest_path":"'"$1"'/Cargo.toml",
               "targets":[]}],"resolve":{"nodes":[{"id":"notes","dependencies":[]}]}}'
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
        let commands = Script(package(&folder));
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
            let began = Instant::now();
            while self.count("builds") < count {
                assert!(began.elapsed() < COMES, "it starts");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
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
