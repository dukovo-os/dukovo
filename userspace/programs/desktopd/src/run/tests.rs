// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;

use dukui::t;
use launchers::Launcher;

use super::*;
use crate::scratch;
use crate::text::english;

/// A launcher of the system's for `program` with `arguments`.
fn system(id: &str, name: &str, program: &str, arguments: &[&str], terminal: bool) -> System {
    let launcher = Launcher {
        id: id.into(),
        name: name.into(),
        listed: true,
        terminal,
        ..Launcher::default()
    };
    System {
        launcher,
        program: format!("/system/commands/{program}"),
        arguments: arguments.iter().map(|&word| word.into()).collect(),
        task_arguments: BTreeMap::new(),
        pages: Vec::new(),
        links: None,
        app: None,
        starts: true,
        administrator: Vec::new(),
    }
}

fn systems() -> [System; 3] {
    let watched = ["-n", "5", "/system/commands/network", "show"];
    [
        system("terminal", "Terminal", "terminal", &[], false),
        system("network", "Network cards", "watch", &watched, true),
        system("logs", "Logs", "log", &["-f"], true),
    ]
}

/// What a test's box offers from: the system's three apps, its commands and
/// a program of the person's own.
struct There {
    runs: Runs,
    apps: Apps,
    language: Language,
    paths: Vec<String>,
}

impl There {
    fn new() -> There {
        let home = scratch::folder("there");
        let mut runs = Runs::new(&home, Path::new("/system/commands")).0;
        let _ = fs::remove_dir_all(home);
        runs.list(&systems());
        let system = ["terminal", "log", "network", "networkd", "watch"];
        let programs = system.map(|name| (name.to_owned(), true));
        let programs = programs.into_iter().chain([("backup".to_owned(), false)]).collect();
        runs.programs = Some(Arc::new(Programs(programs)));
        let language = Language::new("en");
        let apps = Apps::join(&[], &systems(), &[], &language);
        There { runs, apps, language, paths: Vec::new() }
    }

    fn known(&self) -> Known<'_> {
        Known {
            ran: self.runs.history.ran(),
            apps: &self.apps,
            programs: self.runs.programs.as_deref(),
            paths: &self.paths,
            home: Path::new("/users/ana"),
            language: &self.language,
        }
    }

    fn wanted(&self, line: &str) -> Wanted {
        self.runs.wanted(line, &self.known())
    }

    /// What is offered for `line`, by its words, an app in brackets.
    fn offers(&self, line: &str) -> Vec<String> {
        let words = |offer: &Offer| match offer {
            Offer::App { name, .. } => format!("[{name}]"),
            Offer::Ran(_) | Offer::Line(_) => offer.words().to_owned(),
        };
        self.known().offers(line).iter().map(words).collect()
    }
}

/// The words of `line` as a command, with whether it only prints.
fn command(line: &[&str], prints: bool) -> Wanted {
    let words = line.iter().map(|&word| word.to_owned()).collect();
    Wanted::Command(Command { folder: String::new(), words }, prints)
}

fn asked(number: u64, line: &str) -> Asked {
    let command = Command { folder: String::new(), words: vec![line.into()] };
    Asked {
        number,
        line: line.into(),
        command,
        terminal: false,
        how: How::Person,
        asker: Asker::default(),
    }
}

#[test]
fn twenty_commands_are_kept_each_once_with_the_last_first() {
    let mut there = There::new();
    let history = &mut there.runs.history;
    for at in 0..25 {
        assert!(history.add(&format!("command {at}"), at));
    }
    assert!(history.add("command 9  ", 30));
    let lines: Vec<&str> = history.ran().iter().map(|ran| ran.line.as_str()).collect();
    assert_eq!(lines.len(), RAN_MOST);
    assert_eq!(lines[..3], ["command 9", "command 24", "command 23"]);
    assert_eq!(history.ran()[0].at, 30);
    history.forget(Some("command 24"));
    assert_eq!(history.ran()[1].line, "command 23");
    history.forget(None);
    assert!(history.ran().is_empty());
}

#[test]
fn a_command_typed_with_a_space_before_it_is_not_kept() {
    let mut there = There::new();
    there.runs.starts(1, asked(1, " secret"));
    assert_eq!(there.runs.answered(1, None, 5), (true, false));
    assert_eq!(there.runs.came, Some(Ok(())));
    assert!(there.runs.history.ran().is_empty());
}

#[test]
fn what_was_refused_is_not_kept_and_the_last_answer_is_the_boxs() {
    let mut there = There::new();
    there.runs.starts(1, asked(1, "gone"));
    assert_eq!(there.runs.came, None);
    assert_eq!(there.runs.answered(1, Some("No."), 5), (true, false));
    assert_eq!(there.runs.came, Some(Err(Text::data("No."))));
    assert!(there.runs.history.ran().is_empty());
    // An answer to one before the last says nothing of the last.
    there.runs.starts(2, asked(2, "slow"));
    there.runs.starts(3, asked(3, "quick"));
    assert_eq!(there.runs.answered(2, Some("No."), 6), (true, false));
    assert_eq!(there.runs.came, None);
    assert_eq!(there.runs.answered(3, None, 7), (true, true));
    assert_eq!(there.runs.answered(3, None, 7), (false, false));
}

#[test]
fn the_history_reads_as_it_was_written_for_the_person_alone() {
    let home = scratch::folder("history");
    let file = home.join(PERSONAL);
    let mut history = History::load(file.clone()).0;
    history.add("network show", 7);
    let older = history.save();
    history.add("./backup photos.sh", 9);
    history.save().write().unwrap();
    // One that was made before is not written over a later one.
    older.write().unwrap();
    let (read, wrong) = History::load(file.clone());
    assert_eq!((read.ran(), wrong), (history.ran(), None));
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    // What cannot be typed is passed over, and what is no history is said.
    fs::write(&file, r#"{"ran": [{"line": "a\nb", "at": 1}, {"line": "c", "at": 2}]}"#).unwrap();
    assert_eq!(History::load(file.clone()).0.ran(), [Ran { line: "c".into(), at: 2 }]);
    fs::write(&file, "[").unwrap();
    let (read, wrong) = History::load(file);
    assert!(read.ran().is_empty() && wrong.is_some());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn the_history_at_its_longest_is_read_again() {
    let home = scratch::folder("longest");
    let file = home.join(PERSONAL);
    let mut history = History::load(file.clone()).0;
    for at in 0..RAN_MOST {
        let line = format!("{at} {}", "\u{1F4BE}".repeat(LINE_MOST - 3));
        assert!(history.add(&line, u64::MAX));
    }
    history.save().write().unwrap();
    assert_eq!(History::load(file).0.ran(), history.ran());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_command_that_only_prints_runs_in_a_terminal() {
    let there = There::new();
    assert_eq!(there.wanted("network show"), command(&["network", "show"], true));
    // This one of the system's opens a window, and of the person's own
    // nobody knows.
    assert_eq!(there.wanted("terminal"), command(&["terminal"], false));
    assert_eq!(there.wanted("backup 'a b'"), command(&["backup", "a b"], false));
    assert_eq!(there.wanted("log $x"), Wanted::Wrong(t!("run-shell")));
}

#[test]
fn a_command_of_the_systems_by_its_path_runs_in_a_terminal_if_it_only_prints() {
    let there = There::new();
    let path = "/system/commands/log";
    assert_eq!(there.wanted(path), command(&[path], true));
    // One elsewhere with the same name is not the system's.
    let other = "/users/ana/log";
    assert_eq!(there.wanted(other), command(&[other], false));
    let under = "/system/commands/log/x";
    assert_eq!(there.wanted(under), command(&[under], false));
}

#[test]
fn what_no_program_is_called_is_said_and_a_path_is_not_judged() {
    let mut there = There::new();
    let Wanted::Wrong(why) = there.wanted("nettwork show") else { panic!() };
    assert_eq!(english(&why), "There is no program called nettwork.");
    assert_eq!(there.wanted("./b.sh"), command(&["./b.sh"], false));
    assert_eq!(there.wanted("network cards"), command(&["network", "cards"], true));
    assert_eq!(there.wanted("LOGS"), Wanted::App("logs".into()));
    assert_eq!(there.wanted("  "), Wanted::Nothing);
    // Before the programs are listed nobody knows whether one is missing, or
    // only prints: the line waits for them.
    there.runs.programs = None;
    assert_eq!(there.wanted("nettwork show"), Wanted::Unlisted);
    assert_eq!(there.wanted("log -f"), Wanted::Unlisted);
    assert_eq!(there.wanted("  "), Wanted::Nothing);
}

#[test]
fn a_line_that_is_one_path_says_whose() {
    let there = There::new();
    let path = |line: &str| {
        let Wanted::Command(command, _) = there.wanted(line) else { panic!("{line}") };
        Asked { command, ..asked(1, line) }.path(Path::new("/users/ana"))
    };
    let is = |path: &str| Some(PathBuf::from(path));
    assert_eq!(path("/shared/plans"), is("/shared/plans"));
    assert_eq!(path("music/"), is("/users/ana/music/"));
    assert_eq!(path("'~/My files'"), is("/users/ana/My files"));
    assert_eq!(path("~"), is("/users/ana"));
    assert_eq!(path("~bo/music"), is("/users/ana/~bo/music"));
    assert_eq!(path("./b.sh fast"), None);
    assert_eq!(path("log"), None);
}

#[test]
fn what_only_a_shell_does_is_refused_in_words() {
    let there = There::new();
    for line in ["log | head", "log > a", "log $HOME", "A=1 log"] {
        assert_eq!(there.wanted(line), Wanted::Wrong(t!("run-shell")), "{line}");
    }
    let Wanted::Wrong(why) = there.wanted("log 'a") else { panic!() };
    assert_eq!(english(&why), "A ' is not closed.");
    let long = format!("log {}", "a ".repeat(launchers::run::WORDS_MAX));
    assert!(matches!(there.wanted(&long), Wanted::Wrong(_)));
}

#[test]
fn a_command_that_a_launcher_starts_as_well_is_started_by_it() {
    let mut there = There::new();
    let mut settings = system("settings", "Settings", "settings", &[], false);
    settings.pages = vec!["display".into(), "drives".into()];
    there.runs.list(&[systems().to_vec(), vec![settings]].concat());
    let listed = there.runs.programs.as_deref().map(|programs| programs.0.clone());
    let with = |own: bool| {
        let programs = listed.clone().into_iter().flatten();
        Some(Arc::new(Programs(programs.chain([("settings".to_owned(), !own)]).collect())))
    };
    there.runs.programs = with(false);
    let asks = |there: &There, line: &str| {
        let Wanted::Command(command, terminal) = there.wanted(line) else { panic!("{line}") };
        Asked { command, terminal, ..asked(1, line) }
    };
    let by = |page: Option<&str>| Some(("settings".to_owned(), page.map(str::to_owned)));
    for (line, launch) in [
        ("settings", by(None)),
        ("settings display", by(Some("display"))),
        ("/system/commands/settings drives sda", by(Some("drives/sda"))),
        // What the launcher does not start, or starts in a terminal.
        ("settings --list", None),
        ("settings drives sda now", None),
        ("log -f", None),
    ] {
        assert_eq!(there.runs.launch_of(&asks(&there, line)), launch, "{line}");
    }
    let display = asks(&there, "settings display");
    for other in
        [Asked { terminal: true, ..display.clone() }, Asked { how: How::Administrator, ..display }]
    {
        assert_eq!(there.runs.launch_of(&other), None, "{other:?}");
    }
    // One of the person's own by that name is not the system's.
    there.runs.programs = with(true);
    assert_eq!(there.runs.launch_of(&asks(&there, "settings display")), None);
}

#[test]
fn a_command_has_the_icon_of_the_launcher_that_is_for_it() {
    let there = There::new();
    assert_eq!(there.runs.launcher_of("network show"), Some("network"));
    assert_eq!(there.runs.launcher_of("/system/commands/log -f"), Some("logs"));
    assert_eq!(there.runs.launcher_of("terminal"), Some("terminal"));
    assert_eq!(there.runs.launcher_of("backup"), None);
}

#[test]
fn what_ran_is_offered_before_apps_programs_and_paths() {
    let mut there = There::new();
    there.runs.history.add("network show", 1);
    there.runs.history.add("log -f", 2);
    assert_eq!(there.offers(""), ["log -f", "network show"]);
    assert_eq!(there.offers("net"), ["network show", "[Network cards]", "network", "networkd"]);
    assert_eq!(there.offers("CARD"), ["[Network cards]"]);
    assert_eq!(there.offers("network "), ["network show", "[Network cards]"]);
    there.paths = vec!["log /users/ana/a/".into(), "log /users/ana/b/".into()];
    assert_eq!(there.offers("log ~/b"), ["log /users/ana/b/"]);
    assert_eq!(there.offers("log /users/ana/a/"), Vec::<String>::new());
}

#[test]
fn no_more_is_offered_than_the_box_holds() {
    let mut there = There::new();
    let many = (0..100).map(|n| (format!("p{n}"), true)).collect();
    there.runs.programs = Some(Arc::new(Programs(many)));
    assert_eq!(there.offers("p").len(), OFFERS_MOST);
}

#[test]
fn tab_completes_until_nothing_goes_on() {
    let mut there = There::new();
    there.runs.history.add("network show", 1);
    let mut field = Field::default();
    field.typed("", &there.known());
    assert_eq!(field.completed(), None);
    field.typed(" net", &there.known());
    assert_eq!(field.completed().as_deref(), Some(" network show"));
    field.typed(" network show", &there.known());
    assert_eq!(field.completed(), None);
}

#[test]
fn the_arrows_go_from_the_field_through_the_offers_and_back() {
    let mut there = There::new();
    there.runs.history.add("b", 1);
    there.runs.history.add("a", 2);
    let mut field = Field::default();
    field.step(true);
    assert_eq!(field.chosen(), None);
    field.typed("", &there.known());
    let mut to = |down| {
        field.step(down);
        field.picked().map(|offer| offer.words().to_owned())
    };
    assert_eq!([to(true), to(true), to(true)], ["a", "b", "b"].map(|line| Some(line.into())));
    assert_eq!([to(false), to(false)], [Some("a".into()), None]);
    assert_eq!(to(false), Some("b".into()));
    // What is chosen stays so when another comes before it, and goes when
    // it does.
    there.runs.history.add("c", 3);
    field.refresh(&there.known());
    assert_eq!(field.picked().map(Offer::words), Some("b"));
    there.runs.history.forget(Some("b"));
    field.refresh(&there.known());
    assert_eq!(field.picked(), None);
}

#[test]
fn a_text_of_several_lines_is_one_line_in_the_field() {
    let there = There::new();
    let mut field = Field::default();
    field.typed("log\n-f", &there.known());
    assert_eq!(field.line(), "log -f");
}

fn executable(path: &Path) {
    fs::write(path, "").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_first_folder_of_the_path_that_has_a_program_counts() {
    let home = scratch::folder("programs");
    let [system, own] = ["system", "own"].map(|name| home.join(name));
    for folder in [&system, &own] {
        fs::create_dir_all(folder.join("a-folder")).unwrap();
        fs::write(folder.join("no-program"), "").unwrap();
        executable(&folder.join("both"));
    }
    executable(&own.join("mine"));
    executable(&system.join("network"));
    let folders = [home.join("nowhere"), own.clone(), system.clone()];
    let programs = Programs::read(&folders, &system);
    let there = [("both", false), ("mine", false), ("network", true)];
    assert_eq!(programs.0, there.map(|(name, system)| (name.to_owned(), system)).into());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_path_is_completed_with_folders_and_with_programs_where_one_is_started() {
    let home = scratch::folder("paths");
    fs::create_dir_all(home.join("My Files")).unwrap();
    fs::create_dir_all(home.join(".hidden")).unwrap();
    fs::write(home.join("notes.txt"), "").unwrap();
    executable(&home.join("backup.sh"));
    let at = home.to_str().unwrap();
    let read = |line: &str| Folder::of(line, &home).map(|(folder, start)| (folder.read(), start));
    let own = |end: &str| format!("{}{end}", written(&format!("{at}/")));
    assert_eq!(
        read("./ba"),
        Some((vec!["./My\\ Files/".into(), "./backup.sh".into()], "./ba".into()))
    );
    // Nothing in a line is expanded, so the home folder has its path.
    assert_eq!(read("~/My\\ F"), Some((vec![own("My\\ Files/"), own("backup.sh")], own("My\\ F"))));
    // Behind the program only folders are offered.
    assert_eq!(read("log ./").unwrap().0, ["log ./My\\ Files/"]);
    assert_eq!(read("log ./.h").unwrap().0, ["log ./.hidden/"]);
    // A name alone is no path, and a quote is the person's to close.
    for line in ["", "log", "log 'a/", "log a/ b"] {
        assert_eq!(read(line), None, "{line}");
    }
    assert_eq!(read("nowhere/").unwrap().0, Vec::<String>::new());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_completed_path_splits_into_what_it_names() {
    for name in ["My Files", "a'b\"c", "x$y;z", "caf\u{e9}", "a\\b", "~"] {
        let line = format!("log ./{}", written(name));
        assert_eq!(
            nukesh::words(&line).as_deref(),
            Ok(&["log".to_owned(), format!("./{name}")][..])
        );
    }
}
