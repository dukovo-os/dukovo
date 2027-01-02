// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's own launchers, a file `NAME.toml` each in [`DIR`]
//! (launchers(5)): the keys of a launcher in a manifest, with `program` a
//! command of the system's, `listed`, `opens`, whose items are those of a
//! manifest's `entries.opens`, `app`, the ID of a program that AI clients
//! use, `starts`, false for one that runs with the session by itself, and
//! `administrator`, the work of an administrator that a program may
//! ask for.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use manifest::bundle::launchers::Launcher as Keys;
use manifest::bundle::opens::Opens;
use manifest::bundle::{check_command_name, check_id};

use crate::{Launcher, Task, check_launcher_id};

/// Where the system's launchers are, in the sealed image.
pub const DIR: &str = "/system/resources/launchers";

/// Where the programs they start are.
const COMMANDS: &str = "/system/commands/";

/// The most files read: the system has a handful of launchers.
pub const FILES_MAX: usize = 64;

/// The most bytes of a file, which every key at its longest fits in.
pub const FILE_MAX: u64 = 32 * 1024;

/// The most pages of a launcher.
const PAGES_MAX: usize = 64;

/// The most kinds of an administrator's work that one program asks for.
const KINDS_MAX: usize = 8;

/// A launcher of the system's and what it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct System {
    /// What menus show of it. Its ID is the file's name.
    pub launcher: Launcher,
    /// The command it starts, a path in `/system/commands`.
    pub program: String,
    /// The command's arguments.
    pub arguments: Vec<String>,
    /// The arguments of each of the launcher's tasks, by the task's ID.
    pub task_arguments: BTreeMap<String, Vec<String>>,
    /// The pages its program opens at when one is its only argument. The
    /// desktop's own menus lead to them; the launcher's does not list them.
    pub pages: Vec<String>,
    /// The scheme of the links that its pages are given as, for a program
    /// that takes a bare word for a file's name.
    pub links: Option<String>,
    /// The ID that its program gives itself as an app, for one that AI
    /// clients may use (ADR 1266).
    pub app: Option<String>,
    /// Whether it is started by its name. The desktop is not: the window
    /// server starts it with the session, and hands AI clients' calls to it.
    pub starts: bool,
    /// The kinds of an administrator's work that its program may ask authd(8)
    /// for, by their words (ADR 1272). No program that a person or an app
    /// adds has any: only this file, in the sealed image, says it.
    pub administrator: Vec<String>,
}

impl System {
    /// The command that starts it, a path and its arguments: with those of
    /// its task `task`, or at the page of that name, if one is named. A page
    /// may be followed by a slash and one word for the page itself, named as
    /// a launcher is, which the program gets as a second argument, or in the
    /// same link. Nothing when it has neither, or when nobody starts it.
    #[must_use]
    pub fn command(&self, task: Option<&str>) -> Option<Vec<String>> {
        if !self.starts {
            return None;
        }
        let page = |name: &str| -> Option<Vec<String>> {
            let (page, its) = name.split_once('/').map_or((name, None), |(p, w)| (p, Some(w)));
            let known = self.pages.iter().any(|known| known == page);
            let fits = its.is_none_or(|word| check_launcher_id(word).is_ok());
            let words = || match &self.links {
                Some(scheme) => vec![format!("{scheme}://{name}")],
                None => [Some(page), its].into_iter().flatten().map(str::to_owned).collect(),
            };
            (known && fits).then(words)
        };
        let arguments = match task {
            Some(task) => match self.task_arguments.get(task) {
                Some(arguments) => arguments.clone(),
                None => page(task)?,
            },
            None => self.arguments.clone(),
        };
        Some([vec![self.program.clone()], arguments].concat())
    }
}

/// Reads the launcher `id` in `folder`, which is [`DIR`] but in tests.
///
/// # Errors
///
/// When `id` is no launcher's ID, or its file is not there or does not
/// read, saying why.
pub fn system_launcher(folder: &Path, id: &str) -> Result<System, String> {
    check_launcher_id(id)?;
    let path = folder.join(format!("{id}.toml"));
    let read = read_text(&path).and_then(|text| parse(id, &text, folder));
    read.map(|(system, _)| system).map_err(|why| format!("{}: {why}", path.display()))
}

/// Reads the launchers in `folder`, which is [`DIR`] but in tests, in the
/// order of their names, and says each file it passes over and why. A
/// folder that is not there holds none.
#[must_use]
pub fn system(folder: &Path) -> (Vec<System>, Vec<String>) {
    let (all, passed) = system_openers(folder);
    (all.into_iter().map(|(system, _)| system).collect(), passed)
}

/// The launchers as [`system`] reads them, each with the files and links it
/// opens.
#[must_use]
pub fn system_openers(folder: &Path) -> (Vec<(System, Vec<Opens>)>, Vec<String>) {
    let mut passed = Vec::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), passed),
        Err(e) => return (Vec::new(), vec![format!("{}: {e}", folder.display())]),
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter_map(|file| Some(file.strip_suffix(".toml")?.to_string()))
        .collect();
    names.sort();
    if names.len() > FILES_MAX {
        passed.push(format!(
            "{}: {} files after the first {FILES_MAX}",
            folder.display(),
            names.len() - FILES_MAX
        ));
        names.truncate(FILES_MAX);
    }
    let mut launchers = Vec::new();
    for name in names {
        let path = folder.join(format!("{name}.toml"));
        match read_text(&path).and_then(|text| parse(&name, &text, folder)) {
            Ok(launcher) => launchers.push(launcher),
            Err(why) => passed.push(format!("{}: {why}", path.display())),
        }
    }
    (launchers, passed)
}

fn read_text(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    File::open(path)
        .and_then(|file| file.take(FILE_MAX + 1).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > FILE_MAX {
        return Err(format!("it is longer than {FILE_MAX} bytes"));
    }
    Ok(text)
}

/// The launcher that `text`, the file `name.toml` of `folder`, describes, and
/// what it opens.
fn parse(name: &str, text: &str, folder: &Path) -> Result<(System, Vec<Opens>), String> {
    let mut table: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
    let mut flag = |key: &str| match table.remove(key) {
        None => Ok(true),
        Some(toml::Value::Boolean(flag)) => Ok(flag),
        Some(_) => Err(format!("{key} is true or false")),
    };
    let (listed, starts) = (flag("listed")?, flag("starts")?);
    if listed && !starts {
        return Err("a launcher that starts nothing is not listed: starts needs listed".into());
    }
    let pages = match table.remove("pages") {
        None => Vec::new(),
        Some(pages) => pages_of(pages).ok_or("pages is a list of at most 64 names")?,
    };
    let links = match table.remove("links") {
        None => None,
        Some(toml::Value::String(scheme)) if check_launcher_id(&scheme).is_ok() => Some(scheme),
        Some(_) => return Err("links is the scheme of the links that pages are given as".into()),
    };
    let app = match table.remove("app") {
        None => None,
        Some(toml::Value::String(id)) if check_id(&id).is_ok() => Some(id),
        Some(_) => return Err("app is the ID of its program, such as org.dukovo.atlas".into()),
    };
    let administrator = match table.remove("administrator") {
        None => Vec::new(),
        Some(kinds) => kinds_of(kinds).ok_or("administrator is a list of at most 8 words")?,
    };
    let opens = table.remove("opens").map(toml::Value::try_into::<Vec<Opens>>).transpose();
    let opens = opens.map_err(|e| format!("opens: {e}"))?.unwrap_or_default();
    for item in &opens {
        item.check()?;
        if item.launcher.is_some() {
            return Err("what it opens is its own: opens names no launcher".into());
        }
    }
    let keys: Keys = toml::Value::Table(table).try_into().map_err(|e| format!("{e}"))?;
    keys.check()?;
    if keys.id.0 != name {
        return Err(format!("its id is {name}, the file's name, not {}", keys.id));
    }
    let command = keys.program.strip_prefix(COMMANDS);
    if command.is_none_or(|command| check_command_name(command).is_err()) {
        return Err(format!("its program is a command in {COMMANDS}, not {}", keys.program));
    }
    let (Some(title), Some(summary)) = (keys.name, keys.summary) else {
        return Err("it needs a name and a summary".into());
    };
    let icon = keys.icon.map(|icon| folder.join(icon.0).display().to_string());
    let words = |arguments: Vec<manifest::bundle::launchers::Argument>| {
        arguments.into_iter().map(|a| a.0).collect::<Vec<_>>()
    };
    let mut task_arguments = BTreeMap::new();
    let mut tasks = Vec::new();
    for task in keys.tasks {
        task_arguments.insert(task.id.0.clone(), words(task.arguments));
        tasks.push(Task { id: task.id.0, name: task.name.0 });
    }
    let system = System {
        launcher: Launcher {
            id: keys.id.0,
            name: title.0,
            summary: summary.0,
            keywords: keys.keywords.into_iter().map(|k| k.0).collect(),
            icon: icon.unwrap_or_default(),
            terminal: keys.terminal,
            tasks,
            listed,
            update_waits: false,
            everyones: true,
            publisher: String::new(),
            maker: 0,
            version: String::new(),
            developed: None,
            added: false,
            adds: false,
            removed: Vec::new(),
        },
        program: keys.program,
        arguments: words(keys.arguments),
        task_arguments,
        pages,
        links,
        app,
        starts,
        administrator,
    };
    Ok((system, opens))
}

/// The kinds of work that the key `administrator` lists, each once and named
/// as a launcher is.
fn kinds_of(listed: toml::Value) -> Option<Vec<String>> {
    let kinds: Vec<String> = listed.try_into().ok()?;
    let sound = |(at, kind): (usize, &String)| {
        check_launcher_id(kind).is_ok() && !kinds[..at].contains(kind)
    };
    (kinds.len() <= KINDS_MAX && kinds.iter().enumerate().all(sound)).then_some(kinds)
}

/// The pages that the key of that name lists, each named as a launcher is.
fn pages_of(listed: toml::Value) -> Option<Vec<String>> {
    let pages: Vec<String> = listed.try_into().ok()?;
    let read = pages.len() <= PAGES_MAX && pages.iter().all(|page| check_launcher_id(page).is_ok());
    read.then_some(pages)
}

#[cfg(test)]
mod tests {
    use manifest::bundle::opens::Role;

    use super::*;

    const LOGS: &str = r#"id = "logs"
name = "Logs"
summary = "The log, followed live"
program = "/system/commands/log"
arguments = ["-f"]
icon = "icons/logs.svg"
terminal = true
listed = false
tasks = [{ id = "boot", name = "This start", arguments = ["-b"] }]
"#;

    #[test]
    fn the_image_s_own_files_read_with_their_icons_and_eight_are_unlisted() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let (read, passed) = system(&folder);
        assert!(passed.is_empty(), "{passed:?}");
        let shown: Vec<_> =
            read.iter().map(|s| (s.launcher.id.as_str(), s.launcher.listed)).collect();
        assert_eq!(
            shown,
            [
                ("atlas", true),
                ("desktop", false),
                ("disks", false),
                ("help", true),
                ("logs", false),
                ("monitor", true),
                ("nano", false),
                ("network", false),
                ("preview", false),
                ("settings", true),
                ("sign-in", false),
                ("terminal", true),
                ("terminal-pane", false),
                ("text", true),
                ("updates", false),
            ]
        );
        for s in &read {
            assert!(Path::new(&s.launcher.icon).is_file(), "{}", s.launcher.icon);
        }
    }

    #[test]
    fn text_opens_in_three_apps_and_the_preview_only_shows_it() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let (all, _) = system_openers(&folder);
        let opens: Vec<_> = all.iter().filter(|(_, opens)| !opens.is_empty()).collect();
        let [(nano, opens), (preview, _), (text, all)] = opens.as_slice() else {
            panic!("{opens:?}")
        };
        assert!(preview.launcher.id == "preview" && !preview.launcher.terminal);
        // It has a picture of its own, not that of the file manager.
        assert!(preview.launcher.icon.ends_with("/preview.svg"), "{}", preview.launcher.icon);
        assert!(nano.launcher.id == "nano" && nano.launcher.terminal);
        assert!(text.launcher.id == "text" && !text.launcher.terminal);
        assert!(all[0].types.starts_with(&opens[0].types) && all[0].role == Some(Role::Edit));
        let types: Vec<&str> = opens.iter().flat_map(|o| &o.types).map(|t| t.0.as_str()).collect();
        assert_eq!((types, opens[0].role), (vec!["text/plain", "text/*"], Some(Role::Edit)));
    }

    #[test]
    fn what_a_program_opens_is_checked_as_a_bundle_s_is() {
        let with =
            |opens: &str| parse("logs", &format!("{LOGS}opens = [{opens}]\n"), Path::new(DIR));
        let (_, opens) = with("{ types = [\"text/x-log\"], role = \"view\" }").unwrap();
        assert_eq!(opens[0].types[0].0, "text/x-log");
        for wrong in [
            "{ types = [\"text/x-log\"] }",
            "{ types = [\"log\"], role = \"view\" }",
            "{ types = [\"text/x-log\"], role = \"view\", launcher = \"logs\" }",
            "{ schemes = [\"file\"] }",
        ] {
            assert!(with(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_file_reads_with_what_it_starts() {
        let (logs, _) = parse("logs", LOGS, Path::new(DIR)).unwrap();
        assert!(!logs.launcher.listed && logs.launcher.terminal && logs.launcher.everyones);
        assert_eq!(logs.launcher.icon, "/system/resources/launchers/icons/logs.svg");
        assert_eq!(
            (logs.program.as_str(), logs.arguments),
            ("/system/commands/log", vec!["-f".into()])
        );
        assert_eq!(logs.task_arguments["boot"], ["-b"]);
    }

    #[test]
    fn a_launcher_s_command_is_its_own_or_one_of_its_tasks() {
        let (logs, _) = parse("logs", LOGS, Path::new(DIR)).unwrap();
        assert_eq!(logs.command(None).unwrap(), ["/system/commands/log", "-f"]);
        assert_eq!(logs.command(Some("boot")).unwrap(), ["/system/commands/log", "-b"]);
        assert_eq!(logs.command(Some("week")), None);
    }

    #[test]
    fn what_nobody_starts_has_no_command_and_is_in_no_menu() {
        let read = |keys: &str| parse("logs", &format!("{LOGS}{keys}"), Path::new(DIR));
        let (desktop, _) = read("starts = false\npages = [\"week\"]\n").unwrap();
        assert!(!desktop.starts && !desktop.launcher.listed);
        for task in [None, Some("boot"), Some("week")] {
            assert_eq!(desktop.command(task), None, "{task:?}");
        }
        assert!(read("").unwrap().0.starts);
        let shown = LOGS.replace("listed = false", "listed = true");
        assert!(parse("logs", &format!("{shown}starts = false\n"), Path::new(DIR)).is_err());
        assert!(read("starts = 0\n").is_err());
    }

    #[test]
    fn a_page_is_the_only_argument_and_no_task_of_the_menus() {
        let text = format!("{LOGS}pages = [\"boot\", \"this-week\"]\n");
        let (logs, _) = parse("logs", &text, Path::new(DIR)).unwrap();
        assert_eq!(logs.launcher.tasks.len(), 1);
        assert_eq!(logs.command(Some("this-week")).unwrap(), ["/system/commands/log", "this-week"]);
        assert_eq!(logs.command(Some("boot")).unwrap(), ["/system/commands/log", "-b"]);
        for wrong in ["[\"--since\"]", "[\"\"]", "[1]", "\"boot\"", "[\"a b\"]"] {
            let text = format!("{LOGS}pages = {wrong}\n");
            assert!(parse("logs", &text, Path::new(DIR)).is_err(), "{wrong}");
        }
        let many = vec!["\"a\""; PAGES_MAX + 1].join(", ");
        assert!(parse("logs", &format!("{LOGS}pages = [{many}]\n"), Path::new(DIR)).is_err());
    }

    #[test]
    fn one_launcher_reads_by_its_id_and_no_other_file_does() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        assert_eq!(system_launcher(&folder, "terminal").unwrap().launcher.id, "terminal");
        assert!(system_launcher(&folder, "editor").unwrap_err().contains("editor.toml"));
        for no_id in ["", "../launchers/terminal", "/etc/passwd", "Terminal"] {
            assert!(system_launcher(&folder, no_id).is_err(), "{no_id}");
        }
    }

    #[test]
    fn a_file_that_does_not_read_is_passed_over_and_named() {
        let folder = std::env::temp_dir().join(format!("launchers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("logs.toml"), LOGS).unwrap();
        let wrong = [
            ("other", LOGS.to_string()),
            ("menu", "id = \"menu\"\nmenu = 1\n".into()),
            (
                "shell",
                LOGS.replace("\"logs\"", "\"shell\"").replace("/system/commands/log", "/bin/sh"),
            ),
            ("up", LOGS.replace("\"logs\"", "\"up\"").replace("commands/log", "commands/../x")),
            ("bare", "id = \"bare\"\nprogram = \"/system/commands/log\"\n".into()),
            ("big", "#".repeat(usize::try_from(FILE_MAX).unwrap() + 1)),
        ];
        for (name, text) in &wrong {
            fs::write(folder.join(format!("{name}.toml")), text).unwrap();
        }
        fs::write(folder.join("note.txt"), "not a launcher").unwrap();
        let (read, passed) = system(&folder);
        assert_eq!(read.iter().map(|s| s.launcher.id.as_str()).collect::<Vec<_>>(), ["logs"]);
        assert_eq!(passed.len(), wrong.len(), "{passed:?}");
        for (name, _) in &wrong {
            assert!(passed.iter().any(|why| why.contains(&format!("{name}.toml: "))), "{name}");
        }
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(system(&folder), (Vec::new(), Vec::new()));
    }

    #[test]
    fn a_page_takes_one_word_of_its_own_after_a_slash_named_as_a_launcher_is() {
        let text = format!("{LOGS}pages = [\"boot\"]\n");
        let (logs, _) = parse("logs", &text, Path::new(DIR)).unwrap();
        let command = |task| logs.command(Some(task));
        let program = "/system/commands/log".to_owned();
        assert_eq!(command("boot/a-b"), Some(vec![program, "boot".into(), "a-b".into()]));
        for wrong in ["boot/", "boot/A b", "boot/a/b", "boot/-x", "gone/a", "boot/../x"] {
            assert_eq!(command(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_page_is_one_link_for_a_program_that_takes_words_for_files() {
        let text = format!("{LOGS}pages = [\"boot\"]\nlinks = \"logs\"\n");
        let (logs, _) = parse("logs", &text, Path::new(DIR)).unwrap();
        let link = |link: &str| Some(vec!["/system/commands/log".to_owned(), link.into()]);
        assert_eq!(logs.command(Some("boot/12")), link("logs://boot/12"));
        assert_eq!(logs.command(Some("gone")), None);
        for wrong in ["\"a b\"", "\"logs:\"", "1"] {
            let text = format!("{LOGS}links = {wrong}\n");
            assert!(parse("logs", &text, Path::new(DIR)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_program_asks_for_an_administrators_work_only_as_its_launcher_lists_it() {
        let of = |key: &str| {
            let read = parse("logs", &format!("{LOGS}{key}\n"), Path::new(DIR));
            read.map(|(logs, _)| logs.administrator)
        };
        assert_eq!(of(""), Ok(Vec::new()));
        assert_eq!(of("administrator = [\"services\"]"), Ok(vec!["services".into()]));
        let many: Vec<String> = (0..=KINDS_MAX).map(|n| format!("k{n}")).collect();
        for wrong in ["true", "\"services\"", "[1]", "[\"a b\"]", "[\"a\", \"a\"]"] {
            assert!(of(&format!("administrator = {wrong}")).is_err(), "{wrong}");
        }
        assert!(of(&format!("administrator = {many:?}")).is_err());
    }

    #[test]
    fn a_program_that_ai_clients_use_is_named_by_its_id_as_an_app() {
        let app = |id: &str| {
            let text = format!("{LOGS}app = {id}\n");
            parse("logs", &text, Path::new(DIR)).map(|(logs, _)| logs.app)
        };
        assert_eq!(app("\"org.dukovo.logs\""), Ok(Some("org.dukovo.logs".into())));
        for wrong in ["\"logs\"", "\"org.dukovo.Logs\"", "\"org.dukovo.logs/main\"", "1"] {
            assert!(app(wrong).is_err(), "{wrong}");
        }
    }
}
