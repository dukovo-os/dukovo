// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of a command after its name, and Git's own words for them.
//!
//! `git.txt` holds Git's commands, their options and the roles of their
//! arguments; its head says how it reads. What it lacks is asked of the
//! caller's [`Sources`].

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::lex::Lexeme;
use crate::mask::MASK;
use crate::{Part, PartKind, Sources};

const TABLE: &str = include_str!("git.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    None,
    /// Attached or the next word.
    Required,
    /// Only attached: `-S<key>`, `--color=always`.
    Optional,
}

#[derive(Clone, Copy)]
struct Opt {
    says: &'static str,
    value: Value,
}

struct Role {
    /// The argument's place from 1, or any place.
    at: Option<usize>,
    /// The options one of which gives it this role; none: always.
    with: Vec<&'static str>,
    forms: Forms,
    says: &'static str,
}

/// What may stand in an argument's place besides a plain name: only there
/// does `a:b` or `.` mean more than its letters.
#[derive(Clone, Copy, Default)]
struct Forms {
    /// `HEAD~2`, `main..side`, `origin/main`.
    commit: bool,
    /// `.`, `:!docs`.
    file: bool,
    /// `here:there`, `+main`.
    refspec: bool,
}

#[derive(Default)]
pub(crate) struct Entry {
    says: &'static str,
    options: HashMap<&'static str, Opt>,
    roles: Vec<Role>,
    after_dashes: Option<&'static str>,
}

impl Entry {
    /// The roles that arguments may have beside the options `seen`: those
    /// for an option given, then those for any.
    fn roles(&self, seen: &Seen) -> Vec<&Role> {
        let (mut given, rest): (Vec<_>, Vec<_>) = self
            .roles
            .iter()
            .filter(|role| role.with.is_empty() || seen.has(&role.with))
            .partition(|role| !role.with.is_empty());
        given.extend(rest);
        given
    }
}

/// The table: entries by command (`merge`, `stash push`, `git` itself).
static ENTRIES: LazyLock<HashMap<&'static str, Entry>> = LazyLock::new(|| parse(TABLE));

fn parse(table: &'static str) -> HashMap<&'static str, Entry> {
    let mut entries: HashMap<&str, Entry> = HashMap::new();
    let mut groups: HashMap<&str, Vec<(&str, Opt)>> = HashMap::new();
    // The command or `@group` that the lines belong to.
    let mut current = "";
    for line in table.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(group) = line.strip_prefix('@') {
            current = line;
            groups.entry(group).or_default();
        } else if let Some(head) = line.strip_prefix("= ") {
            let (name, says) = head.split_once(" | ").unwrap_or((head, ""));
            current = name;
            entries.entry(name).or_default().says = says;
        } else if let Some(group) = line.strip_prefix("+ ") {
            let shared = groups.get(group).cloned().unwrap_or_default();
            if let Some(into) = current.strip_prefix('@') {
                groups.entry(into).or_default().extend(shared);
                continue;
            }
            let options = &mut entries.entry(current).or_default().options;
            for (form, opt) in shared {
                // A command's own words win over its group's.
                options.entry(form).or_insert(opt);
            }
        } else if let Some((head, says)) = line.split_once(" | ") {
            if let Some(slot) = head.strip_prefix('$') {
                let mut words = slot.split(' ');
                let place = words.next().unwrap_or_default();
                let entry = entries.entry(current).or_default();
                if place == "--" {
                    entry.after_dashes = Some(says);
                } else {
                    let (with, may): (Vec<_>, Vec<_>) = words.partition(|w| w.starts_with('-'));
                    let may = |form| may.contains(&form);
                    let forms =
                        Forms { commit: may("commit"), file: may("file"), refspec: may("refspec") };
                    entry.roles.push(Role { at: place.parse().ok(), with, forms, says });
                }
                continue;
            }
            // A short form takes what the line's last form takes.
            let last = head.rsplit(' ').next().map_or(Value::None, |f| value_of(f).1);
            for form in head.split(' ') {
                let (form, mut value) = value_of(form);
                if value == Value::None && form.len() == 2 {
                    value = last;
                }
                let opt = Opt { says, value };
                match current.strip_prefix('@') {
                    Some(group) => groups.entry(group).or_default().push((form, opt)),
                    None => {
                        entries.entry(current).or_default().options.insert(form, opt);
                    }
                }
            }
        }
    }
    entries
}

/// A form of the table without its mark, and the value the mark gives it.
fn value_of(form: &str) -> (&str, Value) {
    if let Some(form) = form.strip_suffix("[=]") {
        (form, Value::Optional)
    } else if let Some(form) = form.strip_suffix('=') {
        (form, Value::Required)
    } else {
        (form, Value::None)
    }
}

/// A command of the table with the options it has words for.
pub struct Documented {
    /// `merge`, `stash push`; `git` for the options before a command.
    pub command: &'static str,
    /// The forms of its options.
    pub options: Vec<&'static str>,
}

/// Every command that Git's words are given for, in order of name.
#[must_use]
pub fn documented() -> Vec<Documented> {
    let mut all: Vec<Documented> = ENTRIES
        .iter()
        .map(|(command, entry)| {
            let mut options: Vec<&str> = entry.options.keys().copied().collect();
            options.sort_unstable();
            Documented { command, options }
        })
        .collect();
    all.sort_unstable_by_key(|d| d.command);
    all
}

/// Where the subcommand of a Git command line stands, past `git` and its
/// own options (`-C`, `-c` and the rest), and the words from it on.
#[must_use]
pub fn subcommand_words(words: &[String]) -> (usize, Vec<String>) {
    let mut at = 1;
    while let Some(word) = words.get(at) {
        match word.as_str() {
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env"
            | "--attr-source" => at += 2,
            w if w.starts_with('-') => at += 1,
            _ => break,
        }
    }
    (at, words.get(at..).map_or_else(Vec::new, <[String]>::to_vec))
}

/// What the warnings are made from.
#[derive(Default)]
pub(crate) struct Seen {
    /// The program, or `git-merge`.
    pub command: String,
    /// Git's subcommand, with its own where it has one: `stash drop`.
    pub sub: String,
    /// The options by their single forms: `-xf` gives `-x` and `-f`.
    pub options: Vec<String>,
    /// The arguments.
    pub args: Vec<String>,
    /// Every word after the program or subcommand.
    pub raw: Vec<String>,
    /// Whether a file or folder stood after `--`.
    pub files: bool,
}

impl Seen {
    pub(crate) fn has(&self, forms: &[&str]) -> bool {
        self.options.iter().any(|x| forms.contains(&x.as_str()))
    }
}

/// Explains `git ...`.
pub(crate) fn explain(
    program: &Lexeme,
    args: &[&Lexeme],
    sources: &mut dyn Sources,
    parts: &mut Vec<Part>,
) -> Seen {
    let mut words = vec![program.value.clone()];
    words.extend(args.iter().map(|a| a.value.clone()));
    let (at, rest) = subcommand_words(&words);
    let itself = ENTRIES.get("git");
    // `at` counts `git` itself, which `args` does not hold.
    let (global, own) = args.split_at_checked(at - 1).unwrap_or((args, &[]));
    let (Some(sub), Some((word, mut own))) = (rest.first(), own.split_first()) else {
        parts.push(Part {
            text: "git".into(),
            range: program.range.clone(),
            kind: PartKind::Command,
            says: itself.map_or("", |entry| entry.says).to_string(),
        });
        return arguments("git", itself, args, sources, parts);
    };
    let mut name = sub.clone();
    let mut range = program.range.start..word.range.end;
    if let Some(second) = own.first() {
        let both = format!("{sub} {}", second.value);
        if ENTRIES.contains_key(both.as_str()) {
            name = both;
            range.end = second.range.end;
            own = &own[1..];
        }
    }
    let text = format!("git {name}");
    // What `git stash` and `git reflog` do alone.
    let key = match name.as_str() {
        "stash" => "stash push",
        "reflog" if !own.is_empty() => "reflog show",
        name => name,
    };
    let entry = ENTRIES.get(key);
    let says = match entry {
        Some(entry) => entry.says.to_string(),
        None => sources
            .summary(&format!("git-{name}"))
            .unwrap_or_else(|| "a git command not in the manual here, or an alias".into()),
    };
    parts.push(Part { text, range, kind: PartKind::Command, says });
    arguments("git", itself, global, sources, parts);
    let mut seen = arguments(&format!("git-{sub}"), entry, own, sources, parts);
    seen.sub = name;
    seen
}

/// An option's words: the table's first, then the caller's.
fn lookup(
    command: &str,
    entry: Option<&Entry>,
    form: &str,
    sources: &mut dyn Sources,
) -> Option<(String, Value)> {
    if let Some(entry) = entry {
        if let Some(opt) = entry.options.get(form) {
            return Some((opt.says.to_string(), opt.value));
        }
        if let Some(name) = form.strip_prefix("--no-")
            && let Some(opt) = entry.options.get(format!("--{name}").as_str())
        {
            return Some((format!("The opposite of --{name}: {}", lower(opt.says)), Value::None));
        }
    }
    let (says, takes) = sources.option(command, form)?;
    Some((says, if takes { Value::Required } else { Value::None }))
}

fn lower(says: &str) -> String {
    let mut chars = says.chars();
    chars.next().map_or_else(String::new, |c| c.to_lowercase().chain(chars).collect())
}

fn show_option(form: &str, value: Option<&str>) -> String {
    match value {
        Some(v) if form.starts_with("--") => format!("{form}={v}"),
        Some(v) => format!("{form} {v}"),
        None => form.to_string(),
    }
}

/// Explains the words after a command: options, their values and the
/// arguments. With an `entry`, arguments are said by their roles.
pub(crate) fn arguments(
    command: &str,
    entry: Option<&Entry>,
    args: &[&Lexeme],
    sources: &mut dyn Sources,
    parts: &mut Vec<Part>,
) -> Seen {
    let mut seen = Seen {
        command: command.to_string(),
        raw: args.iter().map(|a| a.value.clone()).collect(),
        ..Seen::default()
    };
    // The places in `parts` of the arguments before `--` and after it. Their
    // roles are said when the options, which decide them, are all known.
    let (mut operands, mut files) = (Vec::new(), Vec::new());
    let mut dashes = false;
    let mut i = 0;
    while i < args.len() {
        let word = args[i];
        let arg = word.value.as_str();
        i += 1;
        if dashes || !arg.starts_with('-') || arg == "-" {
            if dashes { &mut files } else { &mut operands }.push(parts.len());
            parts.push(Part {
                text: word.value.clone(),
                range: word.range.clone(),
                kind: PartKind::Operand,
                says: String::new(),
            });
            seen.args.push(word.value.clone());
            continue;
        }
        if arg == "--" {
            dashes = true;
            if entry.is_some() {
                parts.push(Part {
                    text: "--".into(),
                    range: word.range.clone(),
                    kind: PartKind::Option,
                    says: "Ends the options: what follows is a file or folder".into(),
                });
            }
            continue;
        }
        let (form, value) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.to_string(), None),
        };
        let mut range = word.range.clone();
        let push = |parts: &mut Vec<Part>, text, range, says| {
            parts.push(Part { text, range, kind: PartKind::Option, says });
        };
        // `-5`: a count.
        if entry.is_some()
            && form.len() > 1
            && form[1..].bytes().all(|b| b.is_ascii_digit())
            && let Some((says, _)) = lookup(command, entry, "-#", sources)
        {
            push(parts, form.clone(), range, says);
            seen.options.push(form);
            continue;
        }
        if let Some((says, takes)) = lookup(command, entry, &form, sources) {
            let value = value.or_else(|| {
                (takes == Value::Required && i < args.len()).then(|| {
                    range.end = args[i].range.end;
                    i += 1;
                    args[i - 1].value.clone()
                })
            });
            push(parts, show_option(&form, value.as_deref()), range, says);
            seen.options.push(form);
            continue;
        }
        // A group of short options: -xzf archive.
        if !form.starts_with("--") && form.chars().count() > 2 {
            // Each letter has bytes of its own only in an unquoted word: quotes
            // make it longer. What is masked is never parted into letters.
            let plain = word.range.len() == arg.len();
            let letters: Vec<(usize, char)> = arg.char_indices().skip(1).collect();
            let mut k = 0;
            while k < letters.len() {
                let (from, letter) = letters[k];
                let single = format!("-{letter}");
                k += 1;
                let mut range = word.range.clone();
                if plain {
                    let start = if k == 1 { 0 } else { from };
                    range = word.range.start + start..word.range.start + from + letter.len_utf8();
                }
                let (says, takes) = lookup(command, entry, &single, sources)
                    .unwrap_or_else(|| ("not described".into(), Value::None));
                let joined = letters.get(k).map(|&(at, _)| &arg[at..]);
                let mut value = None;
                if let Some(joined) = joined
                    && (takes != Value::None || joined.contains(MASK))
                {
                    value = Some(joined.to_string());
                    range.end = word.range.end;
                    k = letters.len();
                } else if takes == Value::Required && i < args.len() {
                    value = Some(args[i].value.clone());
                    range.end = args[i].range.end;
                    i += 1;
                }
                push(parts, show_option(&single, value.as_deref()), range, says);
                seen.options.push(single);
            }
            continue;
        }
        push(parts, form.clone(), range, "not described".into());
        seen.options.push(form);
    }
    if !files.is_empty() {
        seen.files = true;
        seen.options.push("--".into());
    }
    let Some(entry) = entry else { return seen };
    let roles = entry.roles(&seen);
    for (n, at) in operands.into_iter().enumerate() {
        let role = roles.iter().find(|role| role.at.is_none_or(|place| place == n + 1));
        if let Some(role) = role {
            let part = &mut parts[at];
            part.kind = PartKind::Argument;
            part.says = argument(&seen.command, role.says, role.forms, &part.text);
        }
    }
    let role = entry.after_dashes.unwrap_or("A file or folder to work on");
    for at in files {
        let part = &mut parts[at];
        part.kind = PartKind::Argument;
        part.says =
            argument(&seen.command, role, Forms { file: true, ..Forms::default() }, &part.text);
    }
    seen
}

/// An argument's role, and what its form says when it is more than a name.
fn argument(command: &str, role: &str, forms: Forms, value: &str) -> String {
    if forms.file
        && let Some(path) =
            [":!", ":^", ":(exclude)"].iter().find_map(|mark| value.strip_prefix(mark))
    {
        return format!("Leaves out {path}");
    }
    if forms.refspec
        && command == "git-push"
        && let Some(name) = value.trim_start_matches('+').strip_prefix(':')
        && !name.is_empty()
    {
        return format!("Deletes {name} on the remote");
    }
    let form = None
        .or_else(|| forms.file.then(|| file(value)).flatten())
        .or_else(|| forms.refspec.then(|| refspec(command, value)).flatten())
        .or_else(|| forms.commit.then(|| commit(command, value)).flatten());
    match form {
        Some(form) => format!("{role}: {form}"),
        None => role.to_string(),
    }
}

/// What a path that is more than a name stands for.
fn file(value: &str) -> Option<String> {
    match value {
        "." => Some("everything in this folder".into()),
        ":/" | ":/." => Some("everything in the repository".into()),
        _ => None,
    }
}

/// What `from:to` does, and a `+` before it. A push takes `from` here, a
/// fetch from the remote.
fn refspec(command: &str, value: &str) -> Option<String> {
    let (name, forced) = match value.strip_prefix('+') {
        Some(name) => (name, true),
        None => (value, false),
    };
    let (ours, theirs) = ("here", "on the remote");
    let (source, end) = if command == "git-push" { (ours, theirs) } else { (theirs, ours) };
    let mut said = match name.split_once(':') {
        Some((from, to)) if !from.is_empty() && !to.is_empty() => {
            format!("{from} {source} becomes {to} {end}")
        }
        None if name == "HEAD" && command == "git-push" => "the one you are on".into(),
        None if forced && !name.is_empty() => name.to_string(),
        _ => return None,
    };
    if forced {
        said.push_str(&format!(", even if that drops commits {end}"));
    }
    Some(said)
}

/// What a commit's name that is more than a branch or tag stands for.
fn commit(command: &str, value: &str) -> Option<String> {
    if value == "-" {
        return Some("the branch you were on before".into());
    }
    if let Some(text) = value.strip_prefix(":/") {
        return (!text.is_empty()).then(|| format!("the newest commit whose message has {text}"));
    }
    if let Some((from, path)) = value.split_once(':') {
        return match from {
            _ if path.is_empty() || path.starts_with("//") => None,
            "" if path.starts_with(|c: char| ('0'..='3').contains(&c))
                && path[1..].starts_with(':') =>
            {
                Some(format!("{}, as one side of a conflict has it", &path[2..]))
            }
            "" => Some(format!("{path} as it is staged")),
            "HEAD" | "@" => Some(format!("{path} as it is in the last commit")),
            from => Some(format!("{path} as it is in {from}")),
        };
    }
    if value.starts_with(['/', '.', '$']) {
        return None;
    }
    // Comparing takes the two ends; everything else, the commits between.
    let compares = matches!(command, "git-diff" | "git-diff-tree");
    let range = |dots: &str| {
        let (from, to) = value.split_once(dots)?;
        let path = from.ends_with('/') || to.starts_with('/');
        (!path).then(|| (or_yours(from), or_yours(to)))
    };
    if value.contains("...") {
        let (from, to) = range("...")?;
        return Some(if compares {
            format!("what {to} changed since it and {from} parted")
        } else {
            format!("what only one of {from} and {to} has")
        });
    }
    if value.contains("..") {
        let (from, to) = range("..")?;
        return Some(if compares {
            format!("from {from} to {to}")
        } else {
            format!("what {to} has that {from} does not")
        });
    }
    if let Some(name) = value.strip_prefix('^').filter(|name| !name.is_empty()) {
        return Some(format!("without what {} has", or_yours(name)));
    }
    if let Some((name, at)) = value.strip_suffix('}').and_then(|v| v.split_once("@{")) {
        return Some(at_an_earlier_time(name, at));
    }
    if let Some((name, n)) = value.split_once('~')
        && !name.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        let from = or_current(name);
        return Some(match n {
            "" | "1" => format!("the commit before {from}"),
            n => format!("the commit {n} before {from}"),
        });
    }
    if let Some(name) = value.strip_suffix('^').filter(|name| !name.is_empty()) {
        return Some(format!("the commit before {}", or_current(name)));
    }
    if matches!(value, "HEAD" | "@") {
        return Some("the commit you are on".into());
    }
    if let Some((remote @ ("origin" | "upstream"), branch)) = value.split_once('/') {
        return Some(format!("your copy of {branch} on {remote}, as last fetched"));
    }
    ((7..=64).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_hexdigit())
        && value.bytes().any(|b| b.is_ascii_digit()))
    .then(|| "the one with this id".into())
}

/// What `name@{at}` stands for.
fn at_an_earlier_time(name: &str, at: &str) -> String {
    let whose = if name.is_empty() { "this branch" } else { name };
    let count = (!at.is_empty() && at.bytes().all(|b| b.is_ascii_digit())).then_some(at);
    match (at, count) {
        ("u" | "upstream", _) => format!("the branch on the remote that {whose} follows"),
        ("push", _) => format!("the branch on the remote that {whose} is pushed to"),
        ("-1", _) => "the branch you were on before".into(),
        (_, Some("0")) if name == "stash" => "the newest stash".into(),
        (_, Some(n)) if name == "stash" => {
            format!("stash number {n}, counting from the newest at 0")
        }
        (_, Some("1")) => format!("where {whose} was 1 move ago"),
        (_, Some(n)) => format!("where {whose} was {n} moves ago"),
        (time, None) => format!("where {whose} was at this time: {time}"),
    }
}

/// A side of a range, where one left out is the branch the person is on.
fn or_yours(name: &str) -> &str {
    match name {
        "" | "HEAD" | "@" => "your branch",
        name => name,
    }
}

/// A commit that another is counted from.
fn or_current(name: &str) -> &str {
    match name {
        "HEAD" | "@" => "the one you are on",
        name => name,
    }
}
