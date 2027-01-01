// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo new NAME`: writes a project that builds, runs and passes its
//! test, in a folder of its own.
//!
//! Everything that can be wrong with the line is found before anything is
//! written, and the project is written beside its place and moved there
//! whole, so that a failure leaves nothing behind.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Program;

use app_build::{Context, Error, Result};
use serde_json::json;

use super::templates::{self, SAMPLES, Words};
use super::{
    EDITOR, Extras, GITHUB, ID, KIND, Kind, SDK, check_name, free_command, id_of, sdk_number,
};
use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::packages;
use crate::say::{self, Say, Tone};
use crate::work;

/// `dukovo new`.
pub const NEW: Command = Command {
    name: "new",
    group: Some(Group::Begin),
    operands: "NAME",
    brief: "write a project that runs",
    help: "Writes a project in the folder NAME, which builds, runs and passes its test.\n\
           With no --kind it is an app with a window. --from begins with a sample:\n\
           clock, comet, counter, greenhouse, hello-http, markdown, notes, pictures,\n\
           preferences, tasks or wordcount. `dukovo new --list` says what each is.",
    flags: &[
        KIND,
        flag("from", Some("SAMPLE"), "begin with a copy of a sample"),
        flag(LIST, None, "say what each kind and each sample is, and write nothing"),
        EDITOR,
        GITHUB,
        ID,
        SDK,
    ],
    words: &[],
    run: Some(run),
};

/// The option that lists what a project can begin as.
const LIST: &str = "list";

/// What a line of `new` asks for, checked.
#[derive(Debug)]
struct Asked {
    words: Words,
    kind: Kind,
    /// The sample it begins with.
    from: Option<&'static templates::Sample>,
    extras: Extras,
}

/// What the line asks for, with `chosen` for the SDK where it names none.
fn asked(given: &Given, chosen: &str) -> Result<Asked> {
    let name = given.only_operand("the project's name")?.to_string();
    check_name(&name)?;
    let from = given.value("from").map(templates::sample).transpose()?;
    let kind = given.value(KIND.name).map(Kind::named).transpose()?;
    let kind = match (from, kind) {
        (Some(_), Some(_)) => {
            return Err(
                Error::new("a sample has a kind of its own").hint("Leave out --kind, or --from.")
            );
        }
        (Some(sample), None) => sample.kind()?,
        (None, kind) => kind.unwrap_or_default(),
    };
    let id = id_of(&name, given.value(ID.name))?;
    if kind.has_program() {
        free_command(&id)?;
    }
    let sdk = match given.value(SDK.name) {
        Some(number) => sdk_number(Some(number))?,
        None => chosen.to_string(),
    };
    Ok(Asked { words: Words { name, id, sdk }, kind, from, extras: Extras::given(given)? })
}

/// Every file of the project `asked` for.
fn files(asked: &Asked) -> Result<Vec<(String, String)>> {
    let mut files = match asked.from {
        Some(sample) => {
            let mut files = sample.files_as(&asked.words)?;
            let toolchain = templates::toolchain_file(&asked.words.sdk);
            files.push(("rust-toolchain.toml".to_string(), toolchain));
            files
        }
        None => templates::files(asked.kind, &asked.words)?,
    };
    files.extend(asked.extras.files(asked.kind));
    Ok(files)
}

fn run(env: &Env, given: &Given) -> Result<()> {
    if given.has(LIST) {
        return list(env.say, given);
    }
    let asked = asked(given, &packages::chosen(env)?)?;
    let name = &asked.words.name;
    let folder = env.here.join(name);
    refuse_taken(&env.here, name)?;
    let in_repository = in_repository(&env.here);
    asked.extras.check_github(in_repository == Some(true))?;
    let files = files(&asked)?;
    if asked.kind.has_program() {
        work::toolchain(env, &asked.words.sdk)?;
    }
    create(&folder, &files, templates::pictures(asked.kind, asked.from)?)?;
    if in_repository == Some(false) {
        start_repository(env.say, &folder);
    }
    said(env.say, &asked, &folder, &files);
    Ok(())
}

/// Says what a project can begin as.
fn list(say: Say, given: &Given) -> Result<()> {
    if let Some(word) = given.operands.first() {
        return Err(Error::new("--list writes no project")
            .hint(format!("To write it: dukovo new {}", word.escape_debug())));
    }
    let kinds = Kind::ALL.map(|kind| (kind.name(), kind.what().to_string()));
    let samples: Vec<_> = SAMPLES.iter().map(|sample| (sample.name, sample.what())).collect();
    say.lines(&listed(&kinds, &samples, say.columns()));
    for (list, entries) in [("kind", &kinds[..]), ("sample", &samples)] {
        for (name, what) in entries {
            say.object(&json!({ "kind": "begins-as", "option": list, "name": name, "text": what }));
        }
    }
    Ok(())
}

/// The lines of [`list`], at most `columns` wide.
fn listed(kinds: &[(&str, String)], samples: &[(&str, String)], columns: usize) -> String {
    let longest = kinds.iter().chain(samples).map(|(name, _)| name.len()).max().unwrap_or(0);
    let mut text = String::new();
    for (title, entries) in [
        ("Kinds of project, for dukovo new NAME --kind KIND", kinds),
        ("Samples to begin with, for dukovo new NAME --from SAMPLE", samples),
    ] {
        text.push_str(&format!("{title}\n\n"));
        for (name, what) in entries {
            let lines = say::wrap(what, columns.saturating_sub(longest + 4).max(20));
            for (at, line) in lines.iter().enumerate() {
                let name = if at == 0 { name } else { "" };
                text.push_str(&format!("  {name:longest$}  {line}\n"));
            }
        }
        text.push('\n');
    }
    text.push_str("`dukovo docs` has a page on which to choose, What to build.");
    text
}

/// Refuses a name whose folder holds something, or is a file.
fn refuse_taken(here: &Path, name: &str) -> Result<()> {
    let folder = here.join(name);
    let what = match fs::symlink_metadata(&folder) {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(why) => return Err(why).context(|| format!("reading {}", folder.display())),
        Ok(found) if !found.is_dir() => format!("{name} exists already and is no folder"),
        Ok(_) => {
            let mut entries =
                fs::read_dir(&folder).context(|| format!("reading {}", folder.display()))?;
            if entries.next().is_none() {
                return Ok(());
            }
            format!("the folder {name} exists already and is not empty")
        }
    };
    let other = (2..100).map(|n| format!("{name}-{n}")).find(|other| !here.join(other).exists());
    let hint = other.map_or_else(
        || "Nothing was written. Choose another name.".to_string(),
        |other| format!("Nothing was written. Another name, or: dukovo new {other}"),
    );
    Err(Error::new(what).hint(hint))
}

/// Writes `files` and `pictures` into the folder `folder`, which is absent or
/// empty: all of them, or none. They are written into a folder beside it,
/// which then takes its name.
fn create(folder: &Path, files: &[(String, String)], pictures: &[(&str, &[u8])]) -> Result<()> {
    let beside = Beside::make(folder)?;
    for (path, text) in files {
        super::write_file(&beside.folder, path, text)?;
    }
    for (path, bytes) in pictures {
        super::write_file(&beside.folder, path, bytes)?;
    }
    // An empty folder of the name goes first, since Windows moves onto none.
    // Removing one that holds something fails, and so does the move.
    let _ = fs::remove_dir(folder);
    fs::rename(&beside.folder, folder)
        .context(|| format!("moving the project to {}", folder.display()))
}

/// A folder beside another, removed with what it holds unless it was moved
/// away.
struct Beside {
    folder: PathBuf,
}

impl Beside {
    fn make(target: &Path) -> Result<Beside> {
        let name = target.file_name().map(|name| name.to_string_lossy().into_owned());
        let folder = target.with_file_name(format!(
            ".{}.partial-{}",
            name.unwrap_or_default(),
            std::process::id()
        ));
        fs::create_dir(&folder).context(|| format!("making {}", folder.display()))?;
        Ok(Beside { folder })
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        // What cannot be removed stays, under a name that says what it was.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// `git` in `folder`, without what would point it elsewhere.
pub(super) fn git(folder: &Path) -> Program {
    let mut git = Program::new("git");
    git.arg("-C").arg(folder).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    git
}

/// Whether `folder` is in a repository of git's, or `None` when there is no
/// git to ask.
fn in_repository(folder: &Path) -> Option<bool> {
    let said = git(folder).args(["rev-parse", "--is-inside-work-tree"]).output().ok()?;
    Some(said.status.success())
}

/// Makes `folder` a repository. A project is whole without one, so a failure
/// is said and no more.
fn start_repository(say: Say, folder: &Path) {
    let why = match git(folder).args(["init", "--quiet"]).output() {
        Ok(said) if said.status.success() => return,
        Ok(said) => String::from_utf8_lossy(&said.stderr).trim().to_string(),
        Err(why) => why.to_string(),
    };
    say.news(Tone::Notice, "skipped", &format!("git init: {why}"), &[]);
}

/// The lines that end `new`: what is where, and what to type next.
fn said(say: Say, asked: &Asked, folder: &Path, files: &[(String, String)]) {
    say.lines(&ending(say, asked, files));
    say.object(&json!({
        "kind": "ready",
        "text": format!("{} is ready", asked.words.name),
        "folder": folder.display().to_string(),
        "id": asked.words.id,
        "sdk": asked.words.sdk,
        "project": asked.kind.name(),
    }));
}

/// The column in which the files' descriptions stand, and the next
/// commands', unless one of them is longer.
const FILE_COLUMN: usize = 30;
const NEXT_COLUMN: usize = 25;

fn ending(say: Say, asked: &Asked, files: &[(String, String)]) -> String {
    let (name, kind) = (&asked.words.name, asked.kind);
    if asked.from.is_none() {
        match kind {
            Kind::Tool => return whole_ending(say, name, &TOOL),
            Kind::Game => return whole_ending(say, name, &GAME),
            _ => {}
        }
    }
    let run_line = templates::run_line(kind, asked.from);
    let main = match kind {
        // A new tool and a new game end with words of their own, above.
        Kind::App | Kind::Tool | Kind::Game => "the app, and its first test",
        Kind::Command => "the command, and its tests",
        Kind::Service => "the service, and its tests",
        Kind::Files => "",
    };
    let told: &[(&str, &str)] = &[
        ("src/main.rs", main),
        ("i18n/en-US/main.ftl", "the words it shows"),
        ("files/wallpaper.svg", "one of the files it carries"),
        ("bundle.toml", "its name, icon and permissions"),
    ];
    let mut text = format!("\n{} is ready:\n", say.tone(Tone::Good, name));
    let told: Vec<(String, &str)> = told
        .iter()
        .filter(|(path, _)| files.iter().any(|(known, _)| known == path))
        .map(|(path, what)| (format!("{name}/{path}"), *what))
        .collect();
    let longest = told.iter().map(|(shown, _)| shown.len() + 2).max().unwrap_or(0);
    let column = FILE_COLUMN.max(longest);
    for (shown, what) in &told {
        text.push_str(&format!("  {shown:column$}{what}\n"));
    }
    let (line, what) = match kind {
        Kind::Files => ("dukovo pack", "put it in one signed file"),
        _ => (run_line, "run it on a Dukovo"),
    };
    let column = NEXT_COLUMN.max(line.len() + 2);
    text.push_str(&format!("\nNext:  cd {name}\n       {line:column$}{what}"));
    text
}

/// What `new` says of a program that is whole from the start: what it is,
/// how it is cut, and what to type next.
struct Whole {
    what: &'static str,
    parts: &'static [(&'static str, &'static str)],
    next: &'static str,
}

const TOOL: Whole = Whole {
    what: "a tool with pages beside a list",
    parts: &[
        ("src/house.rs", "what it is about: your own goes here"),
        ("src/main.rs", "the window and its pages"),
        ("src/prefs.rs", "the settings"),
        ("previews/", "the made-up rows it shows"),
        ("src/tests.rs", "presses the buttons, also as an AI client"),
        ("bundle.toml", "its name, icon and permissions"),
    ],
    next: "dukovo preview",
};

const GAME: Whole = Whole {
    what: "a game in a window",
    parts: &[
        ("src/rules.rs", "what happens, with no window in it"),
        ("src/world.rs", "draws it, 60 times a second"),
        ("src/main.rs", "the home page, the strip, the commands"),
        ("src/tests.rs", "plays 1,000 games in a second"),
        ("bundle.toml", "needs: Show windows"),
    ],
    next: "dukovo run --watch",
};

fn whole_ending(say: Say, name: &str, whole: &Whole) -> String {
    let made = say.tone(Tone::Good, &format!("Made {name}"));
    let mut text = format!("\n{made}, {}.\n", whole.what);
    for (file, what) in whole.parts {
        text.push_str(&format!("  {file:17}{what}\n"));
    }
    text.push_str(&format!("\n  cd {name} && {}", whole.next));
    text
}

#[cfg(test)]
mod tests {
    use super::templates::SAMPLES;
    use super::*;
    use crate::cli;
    use crate::project::tests::{listing, scratch};
    use crate::say::Form;

    fn line(text: &str) -> Given {
        const TABLE: &[Command] = &[NEW];
        let words: Vec<String> = text.split_whitespace().map(ToString::to_string).collect();
        cli::read(TABLE, &words).unwrap().1
    }

    /// The project `text` asks for, written into `here`.
    fn written(here: &Path, text: &str) -> PathBuf {
        let asked = asked(&line(text), &sdk_number(None).unwrap()).unwrap();
        let folder = here.join(&asked.words.name);
        refuse_taken(here, &asked.words.name).unwrap();
        let pictures = templates::pictures(asked.kind, asked.from).unwrap();
        create(&folder, &files(&asked).unwrap(), pictures).unwrap();
        folder
    }

    #[test]
    fn each_kind_of_project_is_written_whole() {
        let here = scratch("kinds");
        let folders: Vec<Vec<String>> = ["app", "command", "service", "files", "tool"]
            .iter()
            .map(|kind| listing(&written(&here, &format!("new {kind}-one --kind {kind}"))))
            .collect();
        let left = listing(&here);
        let _ = fs::remove_dir_all(&here);
        assert_eq!(
            folders[0],
            [
                ".gitignore",
                "Cargo.toml",
                "README.md",
                "bundle.toml",
                "commands/",
                "commands/counter.toml",
                "i18n/",
                "i18n/en-US/",
                "i18n/en-US/main.ftl",
                "rust-toolchain.toml",
                "src/",
                "src/main.rs",
            ]
        );
        for program in &folders[1..3] {
            for path in ["Cargo.toml", "bundle.toml", "rust-toolchain.toml", "src/main.rs"] {
                assert!(program.iter().any(|known| known == path), "{program:?} lacks {path}");
            }
        }
        assert_eq!(folders[3], ["README.md", "bundle.toml", "files/", "files/wallpaper.svg"]);
        assert!(!left.iter().any(|path| path.contains("partial")), "{left:?}");
    }

    /// A developer's `cargo fmt` finds no settings of this tree's, and has
    /// nothing to change, however long the project's name and ID are.
    #[test]
    fn a_new_project_is_as_cargo_fmt_writes_it() {
        let here = scratch("formatted");
        fs::write(here.join("rustfmt.toml"), "").unwrap();
        let kinds = Kind::ALL.iter().filter(|kind| kind.has_program());
        let mut lines: Vec<String> = kinds.map(|kind| format!("--kind {}", kind.name())).collect();
        lines.extend(SAMPLES.iter().map(|sample| format!("--from {}", sample.name)));
        let mut rustfmt = Program::new("rustfmt");
        rustfmt.args(["--check", "--edition", "2024"]);
        for (at, line) in lines.iter().enumerate() {
            for (name, id) in [
                ("a", "me.a"),
                ("an-app-with-a-long-name", "org.example.publisher.with.a.long.name"),
            ] {
                let line = format!("new {name}{at} {line} --id {id}{at}");
                rustfmt.arg(written(&here, &line).join("src/main.rs"));
            }
        }
        let said = rustfmt.output().unwrap();
        let _ = fs::remove_dir_all(&here);
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stdout));
    }

    #[test]
    fn a_game_is_written_with_its_parts_and_its_pictures_and_takes_its_name() {
        let here = scratch("game");
        let folder = written(&here, "new my-game --kind game");
        let files = listing(&folder);
        let read = |path: &str| fs::read_to_string(folder.join(path)).unwrap();
        let (main, bundle, words) =
            (read("src/main.rs"), read("bundle.toml"), read("i18n/en-US/main.ftl"));
        let pictures = ["tests/golden/sky.png", "tests/golden/sky-in-high-contrast.png"]
            .map(|path| fs::read(folder.join(path)).unwrap());
        // What the project is known by. Its rules may speak of comets.
        let known_by = ["Cargo.toml", "bundle.toml", "commands/kept.toml", "commands/play.toml"]
            .map(|path| (path, read(path)));
        let _ = fs::remove_dir_all(&here);
        for path in ["src/rules.rs", "src/look.rs", "src/world.rs", "src/tests.rs", "icon.svg"] {
            assert!(files.iter().any(|known| known == path), "{path} is missing: {files:?}");
        }
        assert!(pictures.iter().all(|picture| picture.starts_with(b"\x89PNG")));
        assert!(main.contains("App::new(\"org.example.my-game\")"), "{main}");
        assert!(bundle.contains("name = \"My Game\""), "{bundle}");
        assert!(words.starts_with("app-name = My Game\n"), "{words}");
        for (path, text) in &known_by {
            assert!(!text.to_lowercase().contains("comet"), "{path}: {text}");
        }
        assert!(!files.iter().any(|path| path.contains("comet")), "{files:?}");
        assert!(!main.contains("struct Comet") && !main.contains("enum Comet"), "{main}");
    }

    #[test]
    fn the_help_names_every_sample() {
        for sample in SAMPLES {
            assert!(NEW.help.contains(sample.name), "{} is not in the help", sample.name);
        }
    }

    #[test]
    fn a_tool_is_written_with_its_rows_and_its_help_and_takes_its_name() {
        let here = scratch("tool");
        let folder = written(&here, "new my-tool --kind tool");
        let files = listing(&folder);
        let read = |path: &str| fs::read_to_string(folder.join(path)).unwrap();
        let (main, bundle, words) =
            (read("src/main.rs"), read("bundle.toml"), read("i18n/en-US/main.ftl"));
        let said = ending(
            Say::new(Form::Json, false),
            &asked(&line("new my-tool --kind tool"), "1.0").unwrap(),
            &[],
        );
        let _ = fs::remove_dir_all(&here);
        assert!(main.contains("App::new(\"org.example.my-tool\")"), "{main}");
        assert!(bundle.contains("name = \"My Tool\""), "{bundle}");
        assert!(words.starts_with("app-name = My Tool\n"), "{words}");
        for (path, _) in TOOL.parts {
            assert!(files.iter().any(|known| known == path), "{path} is missing: {files:?}");
        }
        assert!(files.iter().any(|known| known == "help/en-US.md"), "{files:?}");
        assert!(said.starts_with("\nMade my-tool, a tool with pages beside a list.\n"), "{said}");
        assert!(said.ends_with("\n  cd my-tool && dukovo preview"), "{said}");
    }

    #[test]
    fn what_a_project_can_begin_as_is_listed_with_a_line_for_each() {
        let entries = [("app", "A window.".to_string()), ("hello-http", "It answers.".to_string())];
        let text = listed(&entries[..1], &entries[1..], 80);
        assert!(text.contains("\n  app         A window.\n"), "{text}");
        assert!(text.contains("\n  hello-http  It answers.\n"), "{text}");
        let long = [("app", "A window with buttons and shortcuts of its own.".to_string())];
        let narrow = listed(&long, &[], 40);
        assert!(
            narrow.contains("\n  app  A window with buttons and\n       shortcuts of its own.\n")
        );
        let env = crate::project::tests::env(&scratch("list"));
        run(&env, &line("new --list")).unwrap();
        let why = run(&env, &line("new notes --list")).unwrap_err();
        assert!(why.message.contains("writes no project") && !env.here.join("notes").exists());
        let _ = fs::remove_dir_all(&env.here);
    }

    #[test]
    fn the_sdk_is_the_chosen_one_unless_the_line_names_another() {
        assert_eq!(asked(&line("new notes"), "1.4").unwrap().words.sdk, "1.4");
        assert_eq!(asked(&line("new notes --sdk 1.2"), "1.4").unwrap().words.sdk, "1.2");
    }

    #[test]
    fn a_sample_is_copied_with_its_toolchain_and_the_extras_asked_for() {
        let here = scratch("from");
        let folder = written(&here, "new list --from notes --editor zed --github --sdk 1.4");
        let files = listing(&folder);
        let toolchain = fs::read_to_string(folder.join("rust-toolchain.toml")).unwrap();
        let _ = fs::remove_dir_all(&here);
        for path in [
            "src/store.rs",
            "commands/notes.toml",
            ".zed/tasks.json",
            ".github/workflows/dukovo.yml",
            ".github/dependabot.yml",
        ] {
            assert!(files.iter().any(|known| known == path), "{path} is missing: {files:?}");
        }
        assert!(toolchain.contains("channel = \"dukovo-1.4\""), "{toolchain}");
    }

    #[test]
    fn the_workflow_is_for_an_app_at_the_top_of_its_repository() {
        let here = scratch("new-github-below");
        let env = crate::project::tests::env(&here);
        let made = || run(&env, &line("new notes --kind files --github"));
        assert!(git(&here).args(["init", "--quiet"]).status().unwrap().success());
        let why = made().unwrap_err();
        assert!(why.message.contains("at the top of its repository"), "{why}");
        assert!(!here.join("notes").exists());
        fs::remove_dir_all(here.join(".git")).unwrap();
        made().unwrap();
        assert!(here.join("notes/.github/workflows/dukovo.yml").is_file());
        let _ = fs::remove_dir_all(&here);
    }

    #[test]
    fn a_line_that_is_wrong_asks_for_nothing() {
        for (text, message) in [
            ("new", "the project's name is missing"),
            ("new a b", "`b` is one word too many"),
            ("new Notes", "cannot name a project"),
            ("new notes --kind gadget", "no kind of project `gadget`"),
            ("new notes --from gadget", "no sample `gadget`"),
            ("new notes --from notes --kind app", "a kind of its own"),
            ("new notes --id notes", "reverse DNS"),
            ("new notes --sdk one", "no number of an SDK"),
            ("new notes --editor vi", "no editor `vi`"),
        ] {
            let why = asked(&line(text), &sdk_number(None).unwrap()).unwrap_err();
            assert!(why.message.contains(message), "{text}: {why}");
        }
    }

    #[test]
    fn a_folder_that_holds_something_is_left_alone_and_another_name_offered() {
        let here = scratch("taken");
        fs::create_dir_all(here.join("notes")).unwrap();
        fs::write(here.join("notes/mine.txt"), "mine").unwrap();
        fs::create_dir_all(here.join("notes-2")).unwrap();
        fs::write(here.join("file"), "mine").unwrap();
        let why = refuse_taken(&here, "notes").unwrap_err();
        let file = refuse_taken(&here, "file").unwrap_err();
        let left = listing(&here);
        let _ = fs::remove_dir_all(&here);
        assert_eq!(why.message, "the folder notes exists already and is not empty");
        assert_eq!(
            why.hint.as_deref(),
            Some("Nothing was written. Another name, or: dukovo new notes-3")
        );
        assert!(file.message.contains("no folder"), "{file}");
        assert_eq!(left, ["file", "notes-2/", "notes/", "notes/mine.txt"]);
    }

    #[test]
    fn an_empty_folder_of_the_name_is_filled() {
        let here = scratch("empty");
        fs::create_dir_all(here.join("notes")).unwrap();
        let folder = written(&here, "new notes");
        let holds = folder.join("src").join("main.rs").is_file();
        let _ = fs::remove_dir_all(&here);
        assert!(holds);
    }

    #[test]
    fn a_failure_half_way_leaves_nothing_behind() {
        let here = scratch("half");
        // A file where a folder must be fails the second write.
        let files = [("a".to_string(), "1".to_string()), ("a/b".to_string(), "2".to_string())];
        let done = create(&here.join("notes"), &files, &[]);
        let left = listing(&here);
        let _ = fs::remove_dir_all(&here);
        assert!(done.is_err());
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn it_ends_with_the_files_and_what_to_type_next() {
        let say = Say::new(Form::Json, false);
        let ends = |text: &str| {
            let asked = asked(&line(text), &sdk_number(None).unwrap()).unwrap();
            ending(say, &asked, &files(&asked).unwrap())
        };
        assert_eq!(
            ends("new notes"),
            "\nnotes is ready:\n  \
             notes/src/main.rs             the app, and its first test\n  \
             notes/i18n/en-US/main.ftl     the words it shows\n  \
             notes/bundle.toml             its name, icon and permissions\n\
             \nNext:  cd notes\n       dukovo run               run it on a Dukovo"
        );
        assert_eq!(
            ends("new comet --kind game"),
            "\nMade comet, a game in a window.\n  \
             src/rules.rs     what happens, with no window in it\n  \
             src/world.rs     draws it, 60 times a second\n  \
             src/main.rs      the home page, the strip, the commands\n  \
             src/tests.rs     plays 1,000 games in a second\n  \
             bundle.toml      needs: Show windows\n\n  \
             cd comet && dukovo run --watch"
        );
        let text = ends("new fonts --kind files");
        assert!(text.contains("dukovo pack") && !text.contains("dukovo run"), "{text}");
        let text = ends("new greet --kind command");
        assert!(text.contains("dukovo run -- Ada "), "bare, it says whom to greet: {text}");
        let text = ends("new count --from wordcount");
        assert!(text.contains("dukovo run --open README.md  run it"), "{text}");
    }

    #[test]
    fn what_a_long_name_s_files_are_still_stands_in_one_column() {
        let asked = asked(&line("new a-name-of-some-length"), "1.0").unwrap();
        let text = ending(Say::new(Form::Json, false), &asked, &files(&asked).unwrap());
        let columns: Vec<Option<usize>> = text
            .lines()
            .filter(|line| line.starts_with("  a-name"))
            .map(|line| line.rfind("  "))
            .collect();
        assert_eq!(columns.len(), 3, "{text}");
        assert!(columns.iter().all(|column| *column == columns[0]), "{text}");
    }

    #[test]
    fn a_folder_in_a_repository_is_seen_to_be() {
        let here = scratch("git");
        if in_repository(&here).is_none() {
            let _ = fs::remove_dir_all(&here);
            return;
        }
        assert_eq!(in_repository(&here), Some(false));
        start_repository(Say::new(Form::Quiet, false), &here);
        let folder = here.join("sub");
        fs::create_dir_all(&folder).unwrap();
        let inside = in_repository(&folder);
        let _ = fs::remove_dir_all(&here);
        assert_eq!(inside, Some(true));
    }

    #[test]
    fn a_name_that_is_one_of_the_systems_commands_writes_nothing() {
        for text in ["new search", "new terminal --kind command"] {
            let why = asked(&line(text), "1.1").unwrap_err();
            assert!(why.message.contains("one of the system's"), "{text}: {why}");
        }
        asked(&line("new search --kind files"), "1.1").unwrap();
    }
}
