// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tab's name.
//!
//! A program names its tab with the title sequences (OSC 0 and 2).
//! Most say nothing, and a row of tabs that all read `nukesh` helps
//! nobody, so a tab without a title is named after what runs in it:
//! the command line of the program in the terminal's foreground, or,
//! when that is the tab's own shell waiting at its prompt, the folder
//! the shell is in, with `~` for the person's home.
//!
//! Both come from `/processes` (radix-proc(5)): a process's `status`
//! names its terminal's foreground group and its working directory,
//! and `cmdline` holds its arguments. On a system without them, as
//! the machine the tests run on, a tab is named after its shell.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The longest name a tab is given, in characters: a title is a
/// program's to choose, and the row cuts what does not fit anyway.
const LONGEST: usize = 200;

/// What `/processes/N/status` says that a name is made from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The foreground process group of the process's terminal, when it
    /// has a terminal with one.
    pub foreground: Option<u64>,
    /// The process's working directory, when the kernel knows it.
    pub directory: Option<Vec<u8>>,
    /// The process's terminal, when it has one.
    pub terminal: Option<Vec<u8>>,
}

/// What a value of a `status` line stands for: the kernel writes a
/// line end and a backslash as a backslash and three octal digits, so
/// that a value is one line.
fn unescaped(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len());
    let mut rest = value;
    while let Some((&byte, after)) = rest.split_first() {
        let octal =
            after.get(..3).filter(|digits| digits.iter().all(|d| (b'0'..=b'7').contains(d)));
        match octal {
            Some(digits) if byte == b'\\' => {
                let number = digits.iter().fold(0u32, |number, d| number * 8 + u32::from(d - b'0'));
                out.push(number as u8);
                rest = &after[3..];
            }
            _ => {
                out.push(byte);
                rest = after;
            }
        }
    }
    out
}

impl Status {
    /// Reads the text of a `status` file: lines of `key: value`.
    pub fn parse(text: &[u8]) -> Status {
        let mut status = Status::default();
        for line in text.split(|&byte| byte == b'\n') {
            let Some(colon) = line.iter().position(|&byte| byte == b':') else { continue };
            let (key, value) = (&line[..colon], line[colon + 1..].trim_ascii());
            match key {
                b"terminal_group" => {
                    let number = std::str::from_utf8(value).ok().and_then(|n| n.parse().ok());
                    status.foreground = number.filter(|&group: &u64| group != 0);
                }
                b"directory" => status.directory = Some(unescaped(value)),
                b"terminal" => status.terminal = Some(value.to_owned()),
                _ => {}
            }
        }
        status
    }

    /// The status of the process `number`, if it is there.
    pub fn of(number: u64) -> Option<Status> {
        std::fs::read(format!("/processes/{number}/status")).ok().map(|text| Status::parse(&text))
    }
}

/// Whether no process but `shell` has the terminal that it is on: nothing
/// that was started there goes on, in front or behind. Where the system does
/// not say so, something may.
pub fn is_alone(shell: u64) -> bool {
    let on = |number: u64| Status::of(number).and_then(|status| status.terminal);
    let (Some(its), Ok(all)) = (on(shell), std::fs::read_dir("/processes")) else { return false };
    let numbers = all.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    numbers.filter(|number| *number != shell).all(|number| on(number).as_ref() != Some(&its))
}

/// The command line `/processes/N/cmdline` holds, as one line: its
/// arguments, each ended by a zero byte, with spaces between them and
/// the program's folders left off its name.
pub fn command_line(cmdline: &[u8]) -> Option<String> {
    let mut arguments = cmdline.split(|&byte| byte == 0).filter(|argument| !argument.is_empty());
    let program = Path::new(OsStr::from_bytes(arguments.next()?)).file_name()?.to_string_lossy();
    // A login shell's name starts with a dash (sh(1)).
    let mut line = program.trim_start_matches('-').to_owned();
    for argument in arguments {
        line.push(' ');
        line.push_str(&String::from_utf8_lossy(argument));
    }
    Some(line)
}

/// The folder `directory` as a name: with `~` for `home` at its start.
pub fn folder(directory: &[u8], home: &[u8]) -> String {
    let home = home.strip_suffix(b"/").unwrap_or(home);
    let below = directory.strip_prefix(home).filter(|_| !home.is_empty());
    match below {
        Some([]) => "~".to_owned(),
        Some(rest) if rest.starts_with(b"/") => format!("~{}", String::from_utf8_lossy(rest)),
        _ => String::from_utf8_lossy(directory).into_owned(),
    }
}

/// `name` as a tab shows it: on one line, with nothing a font has no
/// picture for, and no longer than [`LONGEST`].
pub fn shown(name: &str) -> String {
    name.chars().filter(|character| !character.is_control()).take(LONGEST).collect()
}

/// The name of the tab whose shell is the process `shell`, started as
/// `started` (the shell's name, or the command the tab was opened
/// for): `title` when its program set one, and otherwise what runs in
/// it, read from `/processes`.
pub fn name(title: Option<&str>, shell: u64, started: &str, home: &[u8]) -> String {
    if let Some(title) = title.map(shown).filter(|title| !title.trim().is_empty()) {
        return title;
    }
    let from_processes = || {
        let status = Status::of(shell)?;
        match status.foreground {
            Some(group) if group != shell => {
                let cmdline = std::fs::read(format!("/processes/{group}/cmdline")).ok()?;
                command_line(&cmdline)
            }
            _ => Some(folder(&status.directory?, home)),
        }
    };
    shown(&from_processes().unwrap_or_else(|| started.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_names_the_terminals_foreground_group_and_the_folder() {
        let text = b"name: nukesh\nparent: 41\nterminal: pts/2\nterminal_group: 240\n\
                     directory: /home/alice/my notes\\134old\n";
        let status = Status::parse(text);
        assert_eq!(status.foreground, Some(240));
        assert_eq!(status.directory.as_deref(), Some(&b"/home/alice/my notes\\old"[..]));
        assert_eq!(status.terminal.as_deref(), Some(&b"pts/2"[..]));
        // No terminal, or a terminal with no foreground group.
        assert_eq!(Status::parse(b"name: spark\n"), Status::default());
        assert_eq!(Status::parse(b"terminal_group: 0\n").foreground, None);
    }

    #[test]
    fn a_command_line_is_the_programs_name_and_its_arguments() {
        assert_eq!(command_line(b"nano\0notes.txt\0").unwrap(), "nano notes.txt");
        assert_eq!(command_line(b"/system/commands/ssh\0build-1\0").unwrap(), "ssh build-1");
        assert_eq!(command_line(b"-nukesh\0").unwrap(), "nukesh");
        assert_eq!(command_line(b""), None);
    }

    #[test]
    fn a_folder_under_home_starts_with_a_tilde() {
        assert_eq!(folder(b"/home/alice", b"/home/alice"), "~");
        assert_eq!(folder(b"/home/alice/dukovo", b"/home/alice/"), "~/dukovo");
        // Another folder that only starts with the same letters.
        assert_eq!(folder(b"/home/alice2", b"/home/alice"), "/home/alice2");
        assert_eq!(folder(b"/system", b"/home/alice"), "/system");
        assert_eq!(folder(b"/system", b""), "/system");
    }

    #[test]
    fn a_title_wins_and_shows_on_one_line() {
        assert_eq!(name(Some("make: all"), 1, "nukesh", b"/home/alice"), "make: all");
        assert_eq!(name(Some("two\nlines\x1b[31m"), 1, "nukesh", b""), "twolines[31m");
        // An empty title is no title. Where /processes has no such
        // process, the tab is named after what it was started as.
        assert_eq!(name(Some("  "), u64::MAX, "nukesh", b""), "nukesh");
        assert_eq!(name(None, u64::MAX, "top", b""), "top");
        assert!(!is_alone(u64::MAX));
        assert_eq!(shown(&"x".repeat(500)).len(), LONGEST);
    }
}
