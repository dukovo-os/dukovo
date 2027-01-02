// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a command line does, part by part, with a warning for what cannot
//! be taken back: deleting, overwriting, changing permissions, running as
//! the administrator, or sending data off this computer.
//!
//! [`explain`] answers with the parts of each command, each with the bytes
//! of the line it stands in, so a shell can list them and an app can show
//! them beside the words. Git's commands, options and arguments have words
//! of their own (`git.txt`); what other programs are and what their options
//! do comes from the caller's [`Sources`].
//!
//! ```
//! use explain::{Sources, explain};
//!
//! /// Words for Git alone.
//! struct NoOther;
//!
//! impl Sources for NoOther {
//!     fn summary(&mut self, _command: &str) -> Option<String> {
//!         None
//!     }
//!     fn option(&mut self, _command: &str, _option: &str) -> Option<(String, bool)> {
//!         None
//!     }
//! }
//!
//! let answer = explain("git merge harbor-search", &mut NoOther);
//! let merge = &answer.commands[0].parts[0];
//! assert_eq!(merge.text, "git merge");
//! assert_eq!(merge.says, "Brings another branch into the one you are on");
//! assert!(answer.warnings.is_empty());
//! ```
//!
//! Nothing is run. Secrets are masked before anything is made from the
//! line. When a part reads wrongly, look first at `lex.rs` (where words
//! begin and end), then at `git.txt`.

#![forbid(unsafe_code)]

mod git;
mod lex;
mod manual;
mod mask;
mod warn;

use std::collections::HashSet;
use std::ops::Range;

use lex::{Kind, Lexeme};

pub use git::{Documented, documented, subcommand_words};
pub use manual::manual_summary;
pub use mask::{holds_secret, mask};

/// What an explanation is made from.
pub trait Sources {
    /// What a program or builtin is, in a line.
    fn summary(&mut self, command: &str) -> Option<String>;
    /// What `option` of `command` does, and whether it takes an argument.
    fn option(&mut self, command: &str, option: &str) -> Option<(String, bool)>;
}

/// What a command line does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Explanation {
    /// What deserves care, each said once.
    pub warnings: Vec<Warning>,
    /// The line's commands in order.
    pub commands: Vec<Command>,
}

/// Something that cannot be taken back, or that others feel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// The sentence to show.
    pub says: String,
    /// What of a Git repository is at stake. A caller that knows the
    /// repository may say so with its numbers in this sentence's place.
    pub stake: Option<Stake>,
}

/// What a Git command may lose, or change for others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stake {
    /// Changes to tracked files that are in no commit.
    Uncommitted,
    /// Files Git does not track.
    Untracked,
    /// A branch here, with the commits only it leads to.
    Branch,
    /// Branches or tags on the remote.
    RemoteBranches,
    /// The history of a branch on the remote.
    RemoteHistory,
    /// Changes put aside.
    Stash,
    /// Commits that are written anew.
    Rewritten,
    /// Commits no branch leads to, and the record of where they were.
    Unreachable,
}

/// One command of a line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    /// Its parts; the joint to the command before it comes first.
    pub parts: Vec<Part>,
}

/// A part of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The part as it reads, without quotes and with secrets masked. An
    /// option has its value with it: `-m fix`, `--depth=1`.
    pub text: String,
    /// The bytes of the line it stands in. Show `text`, not these bytes,
    /// which may hold a secret.
    pub range: Range<usize>,
    /// What the part is.
    pub kind: PartKind,
    /// What it does. Empty for an [`PartKind::Operand`] and for a
    /// redirection there is nothing to say of.
    pub says: String,
}

/// What a part is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// `NAME=value` before a command.
    Assignment,
    /// `elevate`, `sudo`, `doas`.
    Elevation,
    /// The program, with its subcommand: `git merge`.
    Command,
    /// An option, with its value.
    Option,
    /// An argument whose role is known.
    Argument,
    /// An argument of a program that has no words for it.
    Operand,
    /// A redirection and what it names.
    Redirect,
    /// `&&`, `||`, `|`, `;`, `&`.
    Joint,
}

/// A simple command's words and redirections.
#[derive(Default)]
struct Simple<'a> {
    joint: Option<(&'a Lexeme, &'a str)>,
    words: Vec<&'a Lexeme>,
    redirects: Vec<(&'a Lexeme, &'a str)>,
}

/// What a joining operator does.
fn joint(op: &str) -> &'static str {
    match op {
        "|" => "and its output goes to:",
        "||" => "and if it fails:",
        "&&" => "and if it works:",
        "&" => "in the background, and then:",
        _ => "then:",
    }
}

/// Explains `line`.
pub fn explain(line: &str, sources: &mut dyn Sources) -> Explanation {
    let lexemes = mask::masked_lexemes(line);
    let mut simples = vec![Simple::default()];
    for lexeme in &lexemes {
        match &lexeme.kind {
            Kind::Op(op) => simples.push(Simple { joint: Some((lexeme, op)), ..Simple::default() }),
            Kind::Word => {
                if let Some(simple) = simples.last_mut() {
                    simple.words.push(lexeme);
                }
            }
            Kind::Redirect(op) => {
                if let Some(simple) = simples.last_mut() {
                    simple.redirects.push((lexeme, op));
                }
            }
        }
    }
    let mut warnings = Vec::new();
    warn::scripts_from_the_internet(&simples, &mut warnings);
    let mut out = Explanation::default();
    for simple in &simples {
        let mut command = Command::default();
        if let Some((lexeme, op)) = simple.joint {
            command.parts.push(Part {
                text: op.to_string(),
                range: lexeme.range.clone(),
                kind: PartKind::Joint,
                says: joint(op).to_string(),
            });
        }
        explain_simple(simple, sources, &mut warnings, &mut command.parts);
        out.commands.push(command);
    }
    let mut said = HashSet::new();
    warnings.retain(|warning| said.insert(warning.says.clone()));
    out.warnings = warnings;
    out
}

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Whether `word` only stands before a program: `NAME=value`, `elevate`.
fn runs_another(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| mask::is_name(name))
        || matches!(word, "elevate" | "sudo" | "doas" | "time" | "command" | "exec" | "nohup")
}

/// The program a simple command runs and where it stands, past assignments,
/// `elevate` and the like.
fn command_name<'a>(words: &[&'a Lexeme]) -> Option<(&'a str, usize)> {
    let at = words.iter().position(|word| !runs_another(&word.value))?;
    Some((base(&words[at].value), at))
}

fn explain_simple(
    simple: &Simple<'_>,
    sources: &mut dyn Sources,
    warnings: &mut Vec<Warning>,
    parts: &mut Vec<Part>,
) {
    for word in &simple.words {
        let part =
            |kind, says| Part { text: word.value.clone(), range: word.range.clone(), kind, says };
        if let Some((name, _)) = word.value.split_once('=')
            && mask::is_name(name)
        {
            parts.push(part(PartKind::Assignment, format!("sets {name} for this command")));
        } else if matches!(word.value.as_str(), "elevate" | "sudo" | "doas") {
            warnings.push(warn::warning(
                "Runs as the administrator, who can change anything on this computer",
            ));
            parts.push(part(PartKind::Elevation, "runs what follows as the administrator".into()));
        } else {
            break;
        }
    }
    let program = command_name(&simple.words).map(|(name, at)| {
        let (word, args) = (simple.words[at], &simple.words[at + 1..]);
        if name == "git" {
            return (name, git::explain(word, args, sources, parts));
        }
        parts.push(Part {
            text: name.to_string(),
            range: word.range.clone(),
            kind: PartKind::Command,
            says: sources
                .summary(name)
                .unwrap_or_else(|| "not in the manual on this computer".into()),
        });
        (name, git::arguments(name, None, args, sources, parts))
    });
    // A redirection works without a program too: `> log` empties the file.
    for &(lexeme, op) in &simple.redirects {
        let target = &lexeme.value;
        let says = match op.trim_start_matches(char::is_numeric) {
            ">" | ">|" | "&>" | ">&" if target != "/dev/null" => {
                warnings.push(warn::warning(format!("Replaces what is in {target}")));
                format!("writes the output to {target}, replacing what is there")
            }
            ">" | ">|" | "&>" | ">&" => "throws the output away".into(),
            ">>" | "&>>" => format!("adds the output to the end of {target}"),
            "<" => format!("reads the input from {target}"),
            "<<" => format!("reads the input from the lines below, up to {target}"),
            "<<<" => "gives this text as the input".into(),
            _ => String::new(),
        };
        parts.push(Part {
            text: format!("{op} {target}"),
            range: lexeme.range.clone(),
            kind: PartKind::Redirect,
            says,
        });
    }
    if let Some((name, seen)) = program {
        warn::program(name, &seen, warnings);
    }
}
