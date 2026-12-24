// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's own launchers, a file `NAME.json` each in
//! `~/.local/share/launchers` (launchers(5)): a command of theirs, by the
//! name the menus show, which the desktop and the Settings program both
//! read and write.
//!
//! A mistake in a file costs its key alone, as in the settings' files; a
//! file with no name or no command is passed over. Each is said, for the
//! program to put in its log. A write puts a whole file in the old one's
//! place, so that a reader never finds a part of one. The file of a new
//! launcher never takes another's place ([`write_new`]).

use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use manifest::bundle::launchers::{KEYWORD_MAX, KEYWORDS_MAX, SUMMARY_MAX};
use serde_json::{Map, Value};
use settings_file::Reading;

/// The most characters of a launcher's name.
pub use manifest::bundle::launchers::NAME_MAX;

use crate::run::Command;
use crate::{ICON_MAX, Launcher, check_launcher_id};

/// Where they are, below the home folder.
pub const PERSONAL: &str = ".local/share/launchers";

/// The word before the `/` in the ID of each. No bundle has it: a bundle's
/// ID has a dot.
pub const OWN: &str = "own";

/// The word that asks the Settings program for an empty row where the file of
/// a launcher would be named, and so no file of one made here.
pub const NEW: &str = "new";

/// The most of them: a menu with more is of no use, and a folder that
/// something fills costs no more than this to read.
pub const FILES_MAX: usize = 256;

/// The most entries of the folder whose names are looked at: many times
/// [`FILES_MAX`], so that what a program filled the folder with costs little.
pub const NAMES_MAX: usize = 4096;

/// The most names that are tried for a new launcher's file, past what a
/// person has of one name.
const TRIES_MAX: usize = 4 * FILES_MAX;

/// The most bytes of a file: a command at its longest, written with an
/// escape for every letter, and every other key.
pub const FILE_MAX: u64 = 256 * 1024;

/// A launcher of the person's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// Its file's name without `.json`: one word, as a launcher's ID is.
    pub file: String,
    /// What the menus call it.
    pub name: String,
    /// What it does, in one line, or empty.
    pub summary: String,
    /// What it starts, and the folder that starts in.
    pub command: Command,
    /// Its icon: a name of the system's set, a picture's whole path, or
    /// empty for the terminal's.
    pub icon: String,
    /// The words it is found by besides its name.
    pub keywords: Vec<String>,
    /// Whether it runs in a terminal window.
    pub terminal: bool,
}

/// The name in the launcher ID `id`, if that is one of the person's own.
#[must_use]
pub fn file_of(id: &str) -> Option<&str> {
    let (whose, file) = id.split_once('/')?;
    (whose == OWN && super::check_launcher_id(file).is_ok()).then_some(file)
}

/// `text`, if it is one line of at most `max` characters.
fn line(text: &str, max: usize) -> Option<&str> {
    let fits = text.chars().count() <= max && !text.contains(char::is_control);
    fits.then_some(text)
}

/// The words of the list `value`, if it is one of texts alone.
fn words(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|word| word.as_str().map(str::to_owned)).collect()
}

fn is_icon(icon: &str) -> bool {
    let of_the_set = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    icon.len() <= ICON_MAX
        && !icon.contains(char::is_control)
        && (icon.starts_with('/') || icon.bytes().all(of_the_set))
}

impl Own {
    /// Its launcher's ID.
    #[must_use]
    pub fn id(&self) -> String {
        format!("{OWN}/{}", self.file)
    }

    /// What the menus show of it.
    #[must_use]
    pub fn launcher(&self) -> Launcher {
        Launcher {
            id: self.id(),
            name: self.name.clone(),
            summary: self.summary.clone(),
            keywords: self.keywords.clone(),
            icon: self.icon.clone(),
            terminal: self.terminal,
            listed: true,
            ..Launcher::default()
        }
    }

    /// A launcher of `command`, named by its program, for a person who has
    /// `others`. Nothing is written.
    #[must_use]
    pub fn of(command: Command, terminal: bool, others: &[Own]) -> Own {
        let name = name_of(command.words.first().map_or("", String::as_str));
        let file = free_file(&name, others);
        Own { file, name, command, terminal, ..Own::default() }
    }

    /// Checks it, as a file of it is checked when it is read.
    ///
    /// # Errors
    ///
    /// What is wrong, in words for the person.
    pub fn check(&self) -> Result<(), String> {
        check_launcher_id(&self.file)?;
        if self.name.trim().is_empty() || line(&self.name, NAME_MAX).is_none() {
            return Err(format!("its name is one line of at most {NAME_MAX} characters"));
        }
        if line(&self.summary, SUMMARY_MAX).is_none() {
            return Err(format!("its summary is one line of at most {SUMMARY_MAX} characters"));
        }
        if self.keywords.len() > KEYWORDS_MAX
            || self.keywords.iter().any(|word| line(word, KEYWORD_MAX).is_none())
        {
            return Err(format!(
                "it has at most {KEYWORDS_MAX} keywords, of at most {KEYWORD_MAX} characters each"
            ));
        }
        if !is_icon(&self.icon) {
            return Err("its icon is a name of the system's icons or a picture's path".into());
        }
        self.command.check().map_err(str::to_owned)
    }

    /// The text of its file, with the keys that say something.
    #[must_use]
    pub fn text(&self) -> String {
        let list = |words: &[String]| Value::from(words.to_vec());
        let mut keys = Map::new();
        let mut set = |key: &str, value: Value, said: bool| {
            if said {
                keys.insert(key.to_owned(), value);
            }
        };
        set("name", self.name.clone().into(), true);
        set("summary", self.summary.clone().into(), !self.summary.is_empty());
        set("command", list(&self.command.words), true);
        set("folder", self.command.folder.clone().into(), !self.command.folder.is_empty());
        set("icon", self.icon.clone().into(), !self.icon.is_empty());
        set("keywords", list(&self.keywords), !self.keywords.is_empty());
        set("terminal", true.into(), self.terminal);
        format!("{:#}\n", Value::Object(keys))
    }

    /// The launcher that `text`, the file `file.json`, describes, and what
    /// is wrong in it.
    ///
    /// # Errors
    ///
    /// Why it is none.
    pub fn parse(file: &str, text: &str) -> Result<(Own, Vec<String>), String> {
        let shown = format!("{file}.json");
        let keys = settings_file::object_of(&shown, text)?;
        let mut own = Own { file: file.to_owned(), ..Own::default() };
        let mut reading = Reading::new(&shown);
        for (key, value) in &keys {
            let text = |max| value.as_str().and_then(|text| line(text, max)).map(str::to_owned);
            let put = match &**key {
                "name" => text(NAME_MAX).map(|name| own.name = name),
                "summary" => text(SUMMARY_MAX).map(|summary| own.summary = summary),
                "command" => words(value).map(|words| own.command.words = words),
                "folder" => value.as_str().map(|folder| folder.clone_into(&mut own.command.folder)),
                "icon" => {
                    let icon = value.as_str().filter(|icon| is_icon(icon));
                    icon.map(|icon| icon.clone_into(&mut own.icon))
                }
                "keywords" => {
                    let fits = |words: &Vec<String>| {
                        words.len() <= KEYWORDS_MAX
                            && words.iter().all(|word| line(word, KEYWORD_MAX).is_some())
                    };
                    words(value).filter(fits).map(|words| own.keywords = words)
                }
                "terminal" => value.as_bool().map(|terminal| own.terminal = terminal),
                _ => {
                    reading.complain(key, "there is no such key");
                    continue;
                }
            };
            if put.is_none() {
                reading.complain(key, "it does not take that");
            }
        }
        own.check().map_err(|why| format!("{shown}: {why}"))?;
        Ok((own, reading.into_wrong()))
    }
}

/// The launchers in `folder`, by the names of their files, and what is
/// wrong in them, in words for the log. A folder that is not there holds
/// none.
#[must_use]
pub fn read(folder: &Path) -> (Vec<Own>, Vec<String>) {
    let mut wrong = Vec::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (Vec::new(), wrong),
        Err(e) => return (Vec::new(), vec![format!("{}: {e}", folder.display())]),
    };
    // One that starts with a dot is a file on its way to another's place.
    let mut files: Vec<String> = entries
        .take(NAMES_MAX)
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .filter_map(|name| Some(name.strip_suffix(".json")?.to_owned()))
        .collect();
    files.sort();
    if files.len() > FILES_MAX {
        let beyond = files.len() - FILES_MAX;
        wrong.push(format!("{}: {beyond} files after the first {FILES_MAX}", folder.display()));
        files.truncate(FILES_MAX);
    }
    let mut launchers = Vec::new();
    for file in files {
        let read = settings_file::read_within(&folder.join(format!("{file}.json")), FILE_MAX);
        let text = read.map_err(|e| format!("{file}.json: {e}"));
        // One that is gone since the folder was listed is not wrong.
        let Some(text) = text.transpose() else { continue };
        match text.and_then(|text| Own::parse(&file, &text)) {
            Ok((own, mistakes)) => {
                launchers.push(own);
                wrong.extend(mistakes);
            }
            Err(why) => wrong.push(why),
        }
    }
    (launchers, wrong)
}

/// Writes the file of `own` in `folder`, whole or not at all, for the person
/// alone.
///
/// # Errors
///
/// Why it was not written, for the person to read.
pub fn write(folder: &Path, own: &Own) -> Result<(), String> {
    own.check()?;
    let file = folder.join(format!("{}.json", own.file));
    settings_file::replace(&file, own.text().as_bytes())
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// Writes the file of the new launcher `own` in `folder`, whole or not at
/// all, under the first name that no file has: its own, or that of its name
/// with a number. A file that did not read, or that another program made
/// meanwhile, stays as it is. Returns the launcher with the name it took.
///
/// # Errors
///
/// Why it was not written, for the person to read.
pub fn write_new(folder: &Path, own: &Own) -> Result<Own, String> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    own.check()?;
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    // It starts with a dot, so that no reader takes it for a launcher.
    let beside = folder.join(format!(".new.{}.{write}", std::process::id()));
    let failed = |path: &Path, e: io::Error| format!("{}: {e}", path.display());
    settings_file::replace(&beside, own.text().as_bytes()).map_err(|e| failed(&beside, e))?;
    let others = names_of(&own.name).filter(|file| *file != own.file);
    for file in std::iter::once(own.file.clone()).chain(others).take(TRIES_MAX) {
        let path = folder.join(format!("{file}.json"));
        match rename_to_free(&beside, &path) {
            Ok(()) => return Ok(Own { file, ..own.clone() }),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                // The failure to name it is what the person is told.
                let _ = fs::remove_file(&beside);
                return Err(failed(&path, e));
            }
        }
    }
    // As above.
    let _ = fs::remove_file(&beside);
    Err(format!("{}: every name for {} is taken", folder.display(), own.name))
}

/// Gives the file `from` the name `to`, if no file has it: a second name is
/// never made over one that is there, as a rename is.
fn rename_to_free(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

/// Removes the file `file.json` from `folder`. One that is not there is no
/// fault: it is gone.
///
/// # Errors
///
/// Why it was not removed, for the person to read.
pub fn remove(folder: &Path, file: &str) -> Result<(), String> {
    check_launcher_id(file)?;
    let path = folder.join(format!("{file}.json"));
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// What a program is called whose path or name is `program`: its file's
/// name, without the ending of a script, read as words. `backup-photos.sh`
/// is "Backup photos".
#[must_use]
pub fn name_of(program: &str) -> String {
    let file = program.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    // An ending is of letters: that of `python3.13` is a part of the name.
    let ending =
        |end: &str| (1..=4).contains(&end.len()) && end.bytes().all(|b| b.is_ascii_alphabetic());
    let stem = file.rsplit_once('.').filter(|(stem, end)| !stem.is_empty() && ending(end));
    let stem = stem.map_or(file, |(stem, _)| stem);
    let spaced = stem.replace(|c: char| "-_".contains(c) || c.is_control(), " ");
    let words = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut letters = words.chars();
    let first = letters.next().map(char::to_uppercase);
    let name: String = first.into_iter().flatten().chain(letters).take(NAME_MAX).collect();
    if name.is_empty() {
        program.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect()
    } else {
        name
    }
}

/// The names that the file of a launcher called `name` can have, in the
/// order that they are tried: its words, then those with a number, but never
/// [`NEW`].
fn names_of(name: &str) -> impl Iterator<Item = String> {
    /// The room for the number behind it.
    const NUMBER: usize = 5;
    let of_an_id = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' };
    let word: String = name.chars().map(of_an_id).collect();
    let parts: Vec<&str> = word.split('-').filter(|part| !part.is_empty()).collect();
    let mut word = parts.join("-");
    word.truncate(manifest::bundle::launchers::ID_MAX - NUMBER);
    if word.is_empty() {
        "program".clone_into(&mut word);
    }
    let first = word.clone();
    let numbered = (2..).map(move |number: usize| format!("{word}-{number}"));
    std::iter::once(first).chain(numbered).filter(|file| file != NEW)
}

/// A name for the file of a launcher called `name` that none of `others`
/// has.
fn free_file(name: &str, others: &[Own]) -> String {
    let taken = |file: &String| others.iter().any(|other| other.file == *file);
    // Fewer are taken than there are names.
    names_of(name).find(|file| !taken(file)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use super::*;

    fn photos() -> Own {
        Own {
            file: "backup-photos".into(),
            name: "Back up photos".into(),
            summary: "Copies them to the other disk".into(),
            command: Command {
                folder: "/users/ana/scripts".into(),
                words: vec!["./backup-photos.sh".into(), "a \"b\"\n".into()],
            },
            icon: "drive-backup".into(),
            keywords: vec!["copy".into()],
            terminal: true,
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("own-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_launcher_reads_as_it_was_written_for_the_person_alone_and_goes_when_it_is_removed() {
        let folder = folder("written").join("launchers");
        let least = Own::of(
            Command { folder: String::new(), words: vec!["/bin/x".into()] },
            false,
            &[photos()],
        );
        for own in [&photos(), &least] {
            write(&folder, own).unwrap();
        }
        assert_eq!(read(&folder), (vec![photos(), least], Vec::new()));
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&folder.join("x.json"))), (0o700, 0o600));
        for _ in 0..2 {
            remove(&folder, "x").unwrap();
        }
        assert_eq!(read(&folder).0, [photos()]);
        assert!(remove(&folder, "../x").is_err());
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
        assert_eq!(read(&folder), (Vec::new(), Vec::new()));
    }

    #[test]
    fn a_wrong_key_costs_itself_and_a_file_without_a_name_or_a_command_is_passed_over() {
        let text = r#"{"name": "Notes", "command": ["notes"], "icon": "../x", "color": 3, "terminal": "yes"}"#;
        let (own, wrong) = Own::parse("notes", text).unwrap();
        assert_eq!((&*own.name, &*own.icon, own.terminal), ("Notes", "", false));
        assert_eq!(wrong.len(), 3, "{wrong:?}");
        assert!(wrong.iter().all(|why| why.starts_with("notes.json: ")), "{wrong:?}");
        let long = "n".repeat(NAME_MAX + 1);
        for text in [
            "",
            "[]",
            r#"{"name": "Notes"}"#,
            r#"{"command": ["notes"]}"#,
            r#"{"name": "Notes", "command": []}"#,
            r#"{"name": "Notes", "command": "notes"}"#,
            r#"{"name": "Notes", "command": ["notes", 3]}"#,
            r#"{"name": "Notes", "command": ["notes"], "folder": "scripts"}"#,
            r#"{"name": "No\ntes", "command": ["notes"]}"#,
            &format!(r#"{{"name": "{long}", "command": ["notes"]}}"#),
        ] {
            assert!(Own::parse("notes", text).is_err(), "{text}");
        }
        assert!(Own::parse("My notes", r#"{"name": "Notes", "command": ["notes"]}"#).is_err());
    }

    #[test]
    fn a_new_launcher_takes_the_next_number_where_a_file_has_its_name() {
        let folder = folder("new");
        let first = write_new(&folder, &photos()).unwrap();
        assert_eq!(first, photos());
        // One that does not read, as after a comma that is missing.
        let broken = folder.join("back-up-photos.json");
        fs::write(&broken, "{").unwrap();
        let second = write_new(&folder, &photos()).unwrap();
        assert_eq!(second.file, "back-up-photos-2");
        assert_eq!(fs::read_to_string(&broken).unwrap(), "{");
        // A link that leads nowhere is a file of the person's too.
        std::os::unix::fs::symlink("nowhere", folder.join("back-up-photos-3.json")).unwrap();
        assert_eq!(write_new(&folder, &photos()).unwrap().file, "back-up-photos-4");
        let (launchers, _) = read(&folder);
        assert_eq!(launchers.iter().filter(|own| own.name == photos().name).count(), 3);
        let left = fs::read_dir(&folder)
            .unwrap()
            .filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().starts_with('.'));
        assert_eq!(left.count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_s_other_files_are_passed_over_and_no_more_are_read_than_a_menu_shows() {
        let folder = folder("many");
        write(&folder, &photos()).unwrap();
        fs::write(folder.join(".notes.json"), "{").unwrap();
        fs::write(folder.join("notes.txt"), "{").unwrap();
        fs::write(folder.join("big.json"), " ".repeat(usize::try_from(FILE_MAX).unwrap() + 1))
            .unwrap();
        fs::create_dir(folder.join("folder.json")).unwrap();
        let (launchers, wrong) = read(&folder);
        assert_eq!((launchers.len(), wrong.len()), (1, 2), "{wrong:?}");
        for number in 0..FILES_MAX {
            write(&folder, &Own { file: format!("a{number}"), ..photos() }).unwrap();
        }
        let (launchers, wrong) = read(&folder);
        assert_eq!((launchers.len(), wrong.len()), (FILES_MAX, 1), "{wrong:?}");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_is_called_by_its_file_s_name_read_as_words() {
        for (program, name) in [
            ("backup-photos.sh", "Backup photos"),
            ("./backup-photos.sh", "Backup photos"),
            ("/users/ana/sort_mail.py", "Sort mail"),
            ("network", "Network"),
            ("python3.13", "Python3.13"),
            (".profile", ".profile"),
            ("élan", "Élan"),
            ("--", "--"),
        ] {
            assert_eq!(name_of(program), name, "{program}");
        }
        assert_eq!(name_of(&"a".repeat(90)).chars().count(), NAME_MAX);
    }

    #[test]
    fn the_file_of_a_launcher_is_named_by_it_and_no_other_has_that_name() {
        let own = |program: &str, others: &[Own]| {
            let command = Command { folder: String::new(), words: vec![program.into()] };
            Own::of(command, false, others)
        };
        let first = own("backup-photos.sh", &[]);
        assert_eq!((&*first.id(), &*first.name), ("own/backup-photos", "Backup photos"));
        assert_eq!(file_of(&first.id()), Some("backup-photos"));
        assert_eq!((file_of("terminal"), file_of("org.example.notes/main")), (None, None));
        let second = own("./backup_photos", std::slice::from_ref(&first));
        assert_eq!(second.file, "backup-photos-2");
        assert_eq!(own("写真", &[first, second]).file, "program");
        // The word asks Settings for an empty row, so no file takes it.
        assert_eq!(own("new.sh", &[]).file, "new-2");
        for odd in ["a".repeat(90).as_str(), "--", "写真", "É-", "9 lives"] {
            assert_eq!(own(odd, &[]).check(), Ok(()), "{odd}");
        }
    }
}
