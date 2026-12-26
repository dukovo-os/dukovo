// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the command line is read, from one table of commands.
//!
//! [`COMMANDS`] says what each command is called, takes and does. The
//! reader here, `--help`, the list `dukovo` alone prints and the shells'
//! completions are all made from it, so none of them can say otherwise
//! than another.
//!
//! An option is `--name`, `--name VALUE` or `--name=VALUE`, before or
//! after a command's words; a value that begins with `--` takes the last
//! form. `--` ends the options, and what follows it is for the program that
//! `run` starts.

use std::collections::BTreeMap;

use app_build::Error;

use crate::Env;

/// Why the command line cannot be read: the command ends with 2.
#[derive(Debug, PartialEq, Eq)]
pub struct Wrong(pub Error);

/// The groups of the list, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// The first things a developer types.
    Begin,
    /// While the app is written.
    Write,
    /// What a run does not show.
    LookCloser,
    /// To give it to others.
    HandItOut,
    /// The kit itself.
    TheKit,
}

/// An option of a command.
#[derive(Clone, Copy, Debug)]
pub struct Flag {
    /// Its name, without the hyphens.
    pub name: &'static str,
    /// What its value is, in capitals, if it takes one.
    pub value: Option<&'static str>,
    /// What it does, for `--help`.
    pub help: &'static str,
}

/// A command, or a word that follows one.
#[derive(Clone, Copy)]
pub struct Command {
    /// Its name.
    pub name: &'static str,
    /// Where the list has it. None for one it leaves out.
    pub group: Option<Group>,
    /// Its operands as `--help` writes them: `NAME`, `[NAME]` for one that
    /// may be left out, `[WORDS...]` for any number of them, `NUMBER|--all`
    /// where an option may stand for it.
    pub operands: &'static str,
    /// What it does, in the few words of the list.
    pub brief: &'static str,
    /// The rest of what `--help` says.
    pub help: &'static str,
    /// Its options, besides [`EVERYWHERE`].
    pub flags: &'static [Flag],
    /// The words that may follow it, each a command of its own.
    pub words: &'static [Command],
    /// What does it. A command that only has [`Self::words`] says which.
    pub run: Option<Run>,
}

/// What does a command.
pub type Run = fn(&Env, &Given) -> Result<(), Error>;

/// The options every command takes.
pub const EVERYWHERE: &[Flag] = &[
    flag("package", Some("NAME"), "the app, in a workspace that has several"),
    flag("yes", None, "ask nothing, and take what would have been asked as agreed"),
    flag("json", None, "write each line of news as an object of JSON"),
    flag("quiet", None, "write errors only"),
    flag("help", None, "say what the command does and takes"),
];

/// The option `dukovo` alone takes besides those.
pub const VERSION: Flag = flag("version", None, "say which dukovo this is");

/// An option.
pub const fn flag(name: &'static str, value: Option<&'static str>, help: &'static str) -> Flag {
    Flag { name, value, help }
}

/// What the command line gave a command.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Given {
    options: BTreeMap<&'static str, Vec<String>>,
    /// The words that are no options.
    pub operands: Vec<String>,
    /// What followed `--`.
    pub rest: Vec<String>,
}

impl Given {
    /// Whether the option `name` was given.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.options.contains_key(name)
    }

    /// The value of the option `name`, the last if it was given twice.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<&str> {
        self.options.get(name)?.last().map(String::as_str)
    }

    /// Every value the option `name` was given, in the order of the line.
    #[must_use]
    pub fn values(&self, name: &str) -> &[String] {
        self.options.get(name).map_or(&[], Vec::as_slice)
    }

    /// The one operand, called `what` in the message when it is missing
    /// or there are more.
    ///
    /// # Errors
    ///
    /// If there is none or more than one.
    pub fn only_operand(&self, what: &str) -> Result<&str, Error> {
        match self.operands.as_slice() {
            [one] => Ok(one),
            [] => Err(Error::new(format!("{what} is missing"))),
            [_, more, ..] => Err(Error::new(format!("`{more}` is one word too many"))),
        }
    }
}

/// The command `line` names among `commands`, by its name and those of
/// the words after it, and what it is given.
///
/// # Errors
///
/// If there is no such command, or it does not take an option.
pub fn read(
    commands: &'static [Command],
    line: &[String],
) -> Result<(Vec<&'static Command>, Given), Wrong> {
    let mut path: Vec<&'static Command> = Vec::new();
    let mut given = Given::default();
    let mut words = line.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            given.rest = words.cloned().collect();
            break;
        }
        let known = path.last().map_or(commands, |command| command.words);
        if let Some(option) = option_name(word) {
            let (name, value) =
                option.split_once('=').map_or((option, None), |(n, v)| (n, Some(v)));
            let flag = find_flag(&path, name).ok_or_else(|| unknown_option(&path, word))?;
            let value = match (flag.value, value) {
                (None, None) => String::new(),
                (None, Some(_)) => return Err(wrong(format!("--{name} takes no value"))),
                (Some(_), Some(value)) => value.to_string(),
                (Some(what), None) => words
                    .next()
                    .filter(|value| !value.starts_with("--"))
                    .cloned()
                    .ok_or_else(|| wrong(format!("--{name} needs a value: --{name} {what}")))?,
            };
            given.options.entry(flag.name).or_default().push(value);
        } else if given.operands.is_empty()
            && let Some(command) = known.iter().find(|command| command.name == word)
        {
            path.push(command);
        } else if path.is_empty() {
            let near = nearest(word, commands.iter().map(|command| command.name));
            let mut error = Error::new(format!("there is no command `{word}`"));
            error.hint = Some(match near {
                Some(name) => format!("Is it `dukovo {name}`? `dukovo` alone lists them all."),
                None => "`dukovo` alone lists them all.".to_string(),
            });
            return Err(Wrong(error));
        } else {
            given.operands.push(word.clone());
        }
    }
    if let Some(command) = path.last()
        && command.operands.is_empty()
        && let Some(word) = given.operands.first()
    {
        return Err(no_operand(&path, command, word));
    }
    Ok((path, given))
}

/// Why `word` cannot follow the command `path`, which takes no operand: a
/// word of its own that is misspelled, or one too many.
fn no_operand(path: &[&'static Command], command: &Command, word: &str) -> Wrong {
    let line = typed(path);
    let mut error = if command.words.is_empty() {
        Error::new(format!("`{word}` is one word too many"))
    } else {
        Error::new(format!("there is no command `{line} {word}`"))
    };
    let near = nearest(word, command.words.iter().map(|word| word.name));
    error.hint = Some(match near {
        Some(near) => format!("Is it `{line} {near}`?"),
        None => format!("`{line} --help` says what it takes."),
    });
    Wrong(error)
}

/// Whether as many words as the command `path` takes were given. A command
/// says in words of its own what is missing or one too many; that its line
/// was wrong, and not its work, is seen here.
#[must_use]
pub fn takes_as_many(path: &[&'static Command], given: &Given) -> bool {
    let Some(command) = path.last() else { return true };
    if any_number(command.operands).is_some() {
        return true;
    }
    // `NUMBER|--all` takes no word where `--all` is given, and `[NAME]` may
    // be left out.
    let stands_for = |word: &str| {
        word.split('|').filter_map(|other| other.strip_prefix("--")).any(|name| given.has(name))
    };
    let words = || command.operands.split_whitespace().filter(|word| !stands_for(word));
    let least = words().filter(|word| !word.starts_with('[')).count();
    (least..=words().count()).contains(&given.operands.len())
}

/// What the operands of a command are called that takes any number of them:
/// `WORDS` for `[WORDS...]`.
#[must_use]
pub fn any_number(operands: &'static str) -> Option<&'static str> {
    operands.strip_prefix('[')?.strip_suffix("...]")
}

/// The command `path` as it is typed.
pub fn typed(path: &[&'static Command]) -> String {
    path.iter().fold("dukovo".to_string(), |line, command| format!("{line} {}", command.name))
}

/// The option `word` is: `-p` is short for `--package`, `-y` for `--yes`,
/// `-h` for `--help` and `-V` for `--version`. One hyphen before anything
/// else is kept, so that no option is found for it.
fn option_name(word: &str) -> Option<&str> {
    match word {
        "-p" => Some("package"),
        "-y" => Some("yes"),
        "-h" => Some("help"),
        "-V" => Some("version"),
        "-" => None,
        _ if word.starts_with('-') => Some(word.strip_prefix("--").unwrap_or(word)),
        _ => None,
    }
}

/// The options that may stand after the command `path`.
fn flags(path: &[&'static Command]) -> impl Iterator<Item = &'static Flag> {
    let version = path.is_empty().then_some(&VERSION);
    path.iter().rev().flat_map(|command| command.flags).chain(EVERYWHERE).chain(version)
}

fn find_flag(path: &[&'static Command], name: &str) -> Option<&'static Flag> {
    flags(path).find(|flag| flag.name == name)
}

fn wrong(message: String) -> Wrong {
    Wrong(Error::new(message))
}

fn unknown_option(path: &[&'static Command], word: &str) -> Wrong {
    let command = typed(path);
    let name = word.trim_start_matches('-').split('=').next().unwrap_or_default();
    let known = || flags(path).map(|flag| flag.name);
    // A whole name after one hyphen lacks the other.
    let near = known().find(|known| *known == name).or_else(|| nearest(name, known()));
    let near = near.map_or_default(|near| format!("Is it --{near}? "));
    Wrong(
        Error::new(format!("`{command}` has no option {word}"))
            .hint(format!("{near}`{command} --help` lists what it takes.")),
    )
}

/// The one of `names` that `word` is one or two letters away from, if one
/// is.
pub fn nearest<'a>(word: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let far = |name: &str| dev_pages::distance(word, name);
    names
        .into_iter()
        .map(|name| (far(name), name))
        .filter(|(far, name)| *far <= 2 && *far < name.len().min(word.len()))
        .min()
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &[Command] = &[
        Command {
            name: "run",
            group: Some(Group::Write),
            operands: "[FILE]",
            brief: "run it",
            help: "",
            flags: &[flag("on", Some("MACHINE"), "where"), flag("fresh", None, "no data")],
            words: &[],
            run: None,
        },
        Command {
            name: "machine",
            group: Some(Group::TheKit),
            operands: "",
            brief: "machines",
            help: "",
            flags: &[],
            words: &[Command {
                name: "add",
                group: None,
                operands: "ADDRESS|--all",
                brief: "one more",
                help: "",
                flags: &[flag("all", None, "every one")],
                words: &[],
                run: None,
            }],
            run: None,
        },
        Command {
            name: "docs",
            group: Some(Group::TheKit),
            operands: "[WORDS...]",
            brief: "pages",
            help: "",
            flags: &[],
            words: &[],
            run: None,
        },
    ];

    fn line(text: &str) -> Vec<String> {
        text.split_whitespace().map(ToString::to_string).collect()
    }

    fn names(path: &[&Command]) -> Vec<&'static str> {
        path.iter().map(|command| command.name).collect()
    }

    #[test]
    fn options_stand_before_and_after_words_and_a_line_of_two_hyphens_ends_them() {
        let (path, given) =
            read(TABLE, &line("--json run notes.dkv --on=desk --fresh -- --fresh a")).unwrap();
        assert_eq!(names(&path), ["run"]);
        assert!(given.has("json") && given.has("fresh") && !given.has("quiet"));
        assert_eq!(given.value("on"), Some("desk"));
        assert_eq!(given.only_operand("a file").unwrap(), "notes.dkv");
        assert_eq!(given.rest, ["--fresh", "a"]);
        let (path, given) = read(TABLE, &line("machine add run -p notes")).unwrap();
        assert_eq!(names(&path), ["machine", "add"]);
        assert_eq!(given.operands, ["run"], "a word after a command's last is no command");
        assert_eq!(given.value("package"), Some("notes"));
        let (_, given) = read(TABLE, &line("run --on a --on=b")).unwrap();
        assert_eq!((given.values("on"), given.values("fresh")), (&line("a b")[..], &[][..]));
    }

    #[test]
    fn a_line_that_cannot_be_read_says_what_would_do() {
        for (text, message, hint) in [
            ("rnu", "there is no command `rnu`", "dukovo run"),
            ("bake", "there is no command `bake`", "lists them all"),
            ("run --onn desk", "`dukovo run` has no option --onn", "dukovo run --help"),
            ("run --frehs", "`dukovo run` has no option --frehs", "Is it --fresh? "),
            ("run -fresh", "`dukovo run` has no option -fresh", "Is it --fresh? "),
            ("run --version", "`dukovo run` has no option --version", "dukovo run --help"),
        ] {
            let Wrong(error) = read(TABLE, &line(text)).err().unwrap();
            assert_eq!(error.message, message);
            assert!(error.hint.unwrap().contains(hint), "{text}");
        }
        let why = |text: &str| read(TABLE, &line(text)).err().unwrap().0.message;
        assert_eq!(why("run --on"), "--on needs a value: --on MACHINE");
        assert_eq!(why("run --on --fresh"), "--on needs a value: --on MACHINE");
        assert_eq!(why("run --fresh=1"), "--fresh takes no value");
        assert_eq!(read(TABLE, &line("run --on=--fresh")).unwrap().1.value("on"), Some("--fresh"));
    }

    #[test]
    fn dukovo_alone_says_its_version() {
        for text in ["--version", "-V"] {
            let (path, given) = read(TABLE, &line(text)).unwrap();
            assert!(path.is_empty() && given.has("version"), "{text}");
        }
    }

    #[test]
    fn a_line_with_a_word_missing_or_too_many_is_told_from_work_that_failed() {
        for (text, right) in [
            ("run", true),
            ("run a.dkv", true),
            ("run a.dkv b.dkv", false),
            ("machine add", false),
            ("machine add ADDRESS", true),
            ("machine add --all", true),
            ("machine add --all ADDRESS", false),
            ("machine add ADDRESS more", false),
            ("docs", true),
            ("docs save a file", true),
        ] {
            let (path, given) = read(TABLE, &line(text)).unwrap();
            assert_eq!(takes_as_many(&path, &given), right, "{text}");
        }
    }

    #[test]
    fn a_word_no_command_takes_is_refused() {
        for (text, message, hint) in [
            ("machine ad", "there is no command `dukovo machine ad`", "dukovo machine add`?"),
            ("machine xyz", "there is no command `dukovo machine xyz`", "dukovo machine --help"),
        ] {
            let Wrong(error) = read(TABLE, &line(text)).err().unwrap();
            assert_eq!(error.message, message);
            assert!(error.hint.unwrap().contains(hint), "{text}");
        }
    }

    #[test]
    fn a_name_is_near_when_a_letter_or_two_are_wrong() {
        let names = ["run", "preview", "pack"];
        assert_eq!(nearest("preveiw", names), Some("preview"));
        assert_eq!(nearest("pakc", names), Some("pack"));
        assert_eq!(nearest("xyz", names), None);
        assert_eq!(nearest("a", names), None);
    }
}
