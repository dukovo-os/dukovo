// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Explain this command" (ADR 0268): Alt+E at the prompt, and the
//! `explain` builtin, say what a command line does, part by part, with a
//! bold warning first for what cannot be taken back.
//!
//! What the parts of a line are and do comes from the crate `explain`,
//! which has words of its own for Git. Here are the shell's sources for
//! the rest (builtins, aliases, completion files and manual pages), the
//! text the terminal shows, and what a Git repository adds. When Nebix,
//! the local assistant, is running, it is asked as well, over its socket
//! and nowhere else; until then the plain answer is the whole answer.
//!
//! Nothing is ever run, and explanations are not kept in the history.

use std::io::{Read, Write};

use ::explain::{Explanation, PartKind, Sources, Stake, manual_summary, mask};

/// Where the manual pages are.
const MAN_DIR: &str = "/system/resources/man";

/// A line of an explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// A warning, shown first and in bold.
    pub warning: bool,
    /// What a warning is about that the repository's own numbers replace.
    pub stake: Option<Stake>,
    pub text: String,
}

impl Line {
    fn plain(text: String) -> Self {
        Self { warning: false, stake: None, text }
    }
}

/// The lines of an explanation, warnings first.
fn shown(explanation: &Explanation) -> Vec<Line> {
    let mut out: Vec<Line> = explanation
        .warnings
        .iter()
        .map(|w| Line { warning: true, stake: w.stake, text: w.says.clone() })
        .collect();
    for command in &explanation.commands {
        // Arguments without words of their own, said together.
        let mut operands: Vec<&str> = Vec::new();
        let flush = |operands: &mut Vec<&str>, out: &mut Vec<Line>| {
            if !operands.is_empty() {
                out.push(Line::plain(format!("  on: {}", operands.join(" "))));
                operands.clear();
            }
        };
        for part in &command.parts {
            let (text, says) = (&part.text, &part.says);
            let line = match part.kind {
                PartKind::Operand => {
                    operands.push(text);
                    continue;
                }
                PartKind::Joint => says.clone(),
                PartKind::Assignment => {
                    let name = text.split_once('=').map_or(text.as_str(), |(name, _)| name);
                    format!("{name}=…  {says}")
                }
                PartKind::Elevation | PartKind::Command => format!("{text}  {says}"),
                PartKind::Option | PartKind::Argument => format!("  {text}  {says}"),
                PartKind::Redirect => {
                    flush(&mut operands, &mut out);
                    if says.is_empty() { format!("  {text}") } else { format!("  {text}  {says}") }
                }
            };
            out.push(Line::plain(line));
        }
        flush(&mut operands, &mut out);
    }
    out
}

/// What the meaning of an exit status usually is.
pub fn status_meaning(status: i32) -> String {
    match status {
        0 => "it worked".into(),
        1 => "it failed; the program's message above says why".into(),
        2 => "it was used wrongly, often a wrong option or a missing argument".into(),
        126 => "the file is there but cannot be run: it is not marked executable, or is a folder"
            .into(),
        127 => "there is no such command: a typo, or it is not installed".into(),
        130 => "it was stopped with Ctrl+C".into(),
        s if s > 128 && s < 160 => format!(
            "it was stopped by signal {}",
            crate::trap::SIGNALS
                .iter()
                .find(|(_, n)| *n == s - 128)
                .map_or_else(|| (s - 128).to_string(), |(name, _)| format!("SIG{name}"))
        ),
        _ => "it failed; the program's manual page says what this number means".into(),
    }
}

/// The shell's own sources: builtins, completion files and manual pages.
struct ShellSources<'a> {
    shell: &'a mut crate::shell::Shell,
    /// Whether any of them was asked.
    asked: bool,
}

impl Sources for ShellSources<'_> {
    fn summary(&mut self, command: &str) -> Option<String> {
        self.asked = true;
        if let Some(builtin) = crate::builtins::lookup(command) {
            let about = builtin.summary.trim_end_matches('.');
            return Some(format!("{about} (a Nukesh builtin)"));
        }
        let dir = self.shell.get("NUKESH_MAN_DIR").unwrap_or_else(|| MAN_DIR.into());
        if let Some(alias) = self.shell.aliases.get(command).cloned() {
            let first = alias.split_whitespace().next().unwrap_or_default();
            let about = (first != command)
                .then(|| self.summary(first))
                .flatten()
                .or_else(|| manual_summary(&dir, first));
            return Some(match about {
                Some(about) => format!("{about} (as the alias {command}='{alias}')"),
                None => format!("the alias {command}='{alias}'"),
            });
        }
        manual_summary(&dir, command)
    }

    fn option(&mut self, command: &str, option: &str) -> Option<(String, bool)> {
        self.asked = true;
        let file = self.shell.completion_file(command)?;
        let found = file.options.iter().find(|o| o.forms.iter().any(|f| f == option))?;
        let about = if found.description.is_empty() {
            "not described".into()
        } else {
            found.description.clone()
        };
        Some((about, found.argument.is_some()))
    }
}

/// What a line does, and where the words for it are from.
struct Answer {
    lines: Vec<Line>,
    note: &'static str,
}

fn answer(shell: &mut crate::shell::Shell, line: &str) -> Answer {
    let mut sources = ShellSources { shell, asked: false };
    let explanation = ::explain::explain(line, &mut sources);
    Answer { note: note(&explanation, sources.asked), lines: shown(&explanation) }
}

/// Where the words of an explanation are from: Git's commands have words of
/// Nukesh's own, and only what those lack is `asked` of the manual.
fn note(explanation: &Explanation, asked: bool) -> &'static str {
    let git =
        explanation.commands.iter().flat_map(|command| &command.parts).any(|part| {
            part.kind == PartKind::Command && part.text.split(' ').next() == Some("git")
        });
    match (git, asked) {
        (true, true) => "From the manual on this computer, and Nukesh's own words for Git.",
        (true, false) => "From Nukesh's own words for Git.",
        (false, _) => "From the manual on this computer.",
    }
}

/// The explanation as the terminal shows it.
fn render(answer: &Answer, nebix: Option<&str>, paint: bool) -> String {
    let mut out = String::new();
    for part in &answer.lines {
        if part.warning {
            // The console's font has no ⚠.
            let mark = if std::env::var("TERM").is_ok_and(|t| t == "linux") { "!" } else { "⚠" };
            let text = format!("{mark} {}", part.text);
            out.push_str(&if paint {
                nu_ansi_term::Style::new().bold().paint(text).to_string()
            } else {
                text
            });
        } else {
            out.push_str(&part.text);
        }
        out.push('\n');
    }
    if let Some(nebix) = nebix {
        out.push_str(&if paint {
            nu_ansi_term::Style::new().bold().paint("Nebix:").to_string()
        } else {
            "Nebix:".into()
        });
        out.push('\n');
        out.push_str(nebix);
        out.push('\n');
    } else if !answer.lines.is_empty() {
        out.push_str(&if paint {
            nu_ansi_term::Style::new().dimmed().paint(answer.note).to_string()
        } else {
            answer.note.into()
        });
        out.push('\n');
    }
    out
}

/// Puts what the repository says first, in place of the general warnings
/// about the same. The others stay: a push may replace one branch and
/// delete another.
fn with_losses(lines: &mut Vec<Line>, losses: crate::git::Losses) {
    lines.retain(|line| line.stake.is_none_or(|stake| !losses.settled.contains(&stake)));
    let says = losses.says.into_iter().map(|text| Line { warning: true, stake: None, text });
    lines.splice(0..0, says);
}

/// What Alt+E shows for `line`; with an empty line, why the last command
/// failed.
pub fn for_prompt(shell: &mut crate::shell::Shell, line: &str, paint: bool) -> String {
    let here = std::path::PathBuf::from(shell.get("PWD").unwrap_or_default());
    let (line, status) = if line.trim().is_empty() {
        if shell.status == 0 || shell.last_command.is_empty() {
            // In a repository: what state it is in, and the next step.
            return crate::git::describe(&here).map_or_default(|d| format!("{d}\n"));
        }
        (shell.last_command.clone(), Some(shell.status))
    } else {
        (line.to_string(), None)
    };
    let mut answer = answer(shell, &line);
    // A git command's warnings with this repository's numbers, in place
    // of the general ones about the same, and how to undo it.
    let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    if words.first().is_some_and(|w| w == "git") && !line.contains(['|', ';', '&']) {
        with_losses(&mut answer.lines, crate::git::losses(&here, &words));
        if let Some(undo) = crate::git::undo(&here, &words) {
            answer.lines.push(Line::plain(format!("Undo: {undo}")));
        }
    }
    let mut out = String::new();
    if let Some(status) = status {
        let head =
            format!("{} ended with status {status}: {}", mask(&line), status_meaning(status));
        out.push_str(&head);
        out.push('\n');
    }
    let nebix = crate::nebix::explain(&mask(&line), status);
    out.push_str(&render(&answer, nebix.as_deref(), paint));
    out
}

/// `explain [command ...]`: explains the command given, or each line of
/// the input.
pub fn builtin(shell: &mut crate::shell::Shell, args: &[String]) -> crate::shell::Res {
    let args = &args[1..];
    if args.first().is_some_and(|a| a == "-h" || a == "--help") {
        println!("usage: explain [command ...]");
        return Ok(0);
    }
    let paint = crate::sys::isatty(1) && shell.get("NO_COLOR").is_none_or(|v| v.is_empty());
    let lines: Vec<String> = if args.is_empty() {
        let mut text = String::new();
        if std::io::stdin().read_to_string(&mut text).is_err() {
            return Ok(1);
        }
        text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect()
    } else {
        vec![args.join(" ")]
    };
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let answer = answer(shell, line);
        let nebix = crate::nebix::explain(&mask(line), None);
        out.push_str(&render(&answer, nebix.as_deref(), paint));
    }
    let _ = std::io::stdout().write_all(out.as_bytes());
    let _ = std::io::stdout().flush();
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl Sources for Fake {
        fn summary(&mut self, command: &str) -> Option<String> {
            (command == "tar").then(|| "Manipulate tape archives".into())
        }
        fn option(&mut self, _: &str, option: &str) -> Option<(String, bool)> {
            (option == "-x").then(|| ("Extract".into(), false))
        }
    }

    #[test]
    fn the_terminal_shows_each_part_on_its_line() {
        let text: Vec<String> =
            shown(&::explain::explain("TAR_OPTIONS=v frob -q a b >> log && tar -x", &mut Fake))
                .into_iter()
                .map(|l| l.text)
                .collect();
        assert_eq!(
            text,
            [
                "TAR_OPTIONS=…  sets TAR_OPTIONS for this command",
                "frob  not in the manual on this computer",
                "  -q  not described",
                "  on: a b",
                "  >> log  adds the output to the end of log",
                "and if it works:",
                "tar  Manipulate tape archives",
                "  -x  Extract",
            ]
        );
    }

    /// The warnings of `line` where the repository answers with `losses`.
    fn warned(line: &str, losses: crate::git::Losses) -> Vec<String> {
        let mut lines = shown(&::explain::explain(line, &mut Fake));
        with_losses(&mut lines, losses);
        lines.into_iter().filter(|line| line.warning).map(|line| line.text).collect()
    }

    #[test]
    fn the_repositorys_numbers_take_the_place_of_what_they_settle_alone() {
        let losses = crate::git::Losses {
            settled: vec![Stake::RemoteHistory],
            says: vec!["Replaces origin/main with your main: 2 commits".into()],
        };
        assert_eq!(
            warned("git push -f origin main :old", losses),
            [
                "Replaces origin/main with your main: 2 commits",
                "Deletes branches on the remote, for everyone who uses it",
            ]
        );
        // A repository without changes has nothing to lose.
        let none = crate::git::Losses { settled: vec![Stake::Uncommitted], says: vec![] };
        assert_eq!(warned("git reset --hard", none), Vec::<String>::new());
        let unknown = crate::git::Losses::default();
        assert_eq!(warned("git reset --hard", unknown), ["Throws away changes not committed"]);
    }

    #[test]
    fn the_note_says_where_the_words_are_from() {
        for (line, asked, said) in [
            ("tar -x", true, "From the manual on this computer."),
            ("git push", false, "From Nukesh's own words for Git."),
            (
                "git push | tar -x",
                true,
                "From the manual on this computer, and Nukesh's own words for Git.",
            ),
        ] {
            assert_eq!(note(&::explain::explain(line, &mut Fake), asked), said, "{line}");
        }
    }

    #[test]
    fn statuses_mean_something() {
        assert!(status_meaning(127).contains("no such command"));
        assert!(status_meaning(130).contains("Ctrl+C"));
    }
}
