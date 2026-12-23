// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whose a terminal is that is no console's own (ADR 0846).
//!
//! authd names the terminal a password is asked for on. A console's own
//! terminal is that console's. The programs of a desktop make terminals
//! of their own, as a terminal window does, and what is asked for on
//! one of those is asked for at the desktop: on the console the desktop
//! stands in. Such a terminal is that console's if the session on it
//! was started from the console: the session's leader descends from a
//! process of the console's own session, as `parent:` in
//! _/processes/N/status_ has it.
//!
//! The kernel writes those files, so no program chooses what they say
//! of it. A process whose parent ended is the first process's child,
//! and a terminal opened over the network descends from sshd: neither
//! is the console's, and its password is asked for where it was before.

use sysapi::Pid;

/// The most steps up from a session's leader. A terminal window's shell
/// is a few processes below the desktop, which is a few below the
/// console's shell.
const STEPS_MOST: usize = 32;

/// What the rule reads of a process's `status`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Process {
    /// The account it runs as.
    user: Option<u32>,
    /// The process that started it, or took it in.
    parent: Option<u64>,
    /// The session it is of: its leader's number.
    session: Option<Pid>,
    /// Its controlling terminal, as `pts/N`.
    terminal: Option<String>,
}

impl Process {
    /// What `status`, a process's file, says of it.
    fn parse(status: &str) -> Process {
        let mut process = Process::default();
        for line in status.lines() {
            if let Some(user) = line.strip_prefix("user: ") {
                process.user = user.trim().parse().ok();
            } else if let Some(parent) = line.strip_prefix("parent: ") {
                process.parent = parent.trim().parse().ok();
            } else if let Some(session) = line.strip_prefix("session: ") {
                process.session = session.trim().parse().ok();
            } else if let Some(terminal) = line.strip_prefix("terminal: ") {
                process.terminal = Some(terminal.trim().to_owned()).filter(|name| name != "none");
            }
        }
        process
    }
}

/// The text of process `number`'s `status`, while there is such a
/// process.
fn status(number: u64) -> Option<String> {
    std::fs::read_to_string(format!("/processes/{number}/status")).ok()
}

/// The numbers of the processes there are.
fn numbers() -> Vec<u64> {
    let Ok(processes) = std::fs::read_dir("/processes") else { return Vec::new() };
    let names = processes.filter_map(Result::ok).map(|entry| entry.file_name());
    names.filter_map(|name| name.to_str()?.parse().ok()).collect()
}

/// The session process `number` is of, as _/processes_ has it.
pub fn session_of(number: u64) -> Option<Pid> {
    Process::parse(&status(number)?).session
}

/// The account process `number` runs as, as _/processes_ has it.
pub fn account_of(number: u64) -> Option<u32> {
    Process::parse(&status(number)?).user
}

/// Whether the session on `terminal`, named as `pts/N`, was started
/// from `session`, as _/processes_ has it.
pub fn started_from(terminal: &str, session: Pid) -> bool {
    descends(terminal, session, numbers(), status)
}

/// The rule itself: `numbers` are the processes there are, and `status`
/// gives the text of one's file.
fn descends(
    terminal: &str,
    session: Pid,
    numbers: impl IntoIterator<Item = u64>,
    status: impl Fn(u64) -> Option<String>,
) -> bool {
    let read = |number| status(number).map(|text| Process::parse(&text));
    // A terminal is one session's, so any process on it names the
    // session, whose number is its leader's.
    let on_terminal = numbers.into_iter().filter_map(read).find_map(|process| {
        (process.terminal.as_deref() == Some(terminal)).then_some(process.session).flatten()
    });
    let Some(mut at) = on_terminal.and_then(|leader| u64::try_from(leader).ok()) else {
        return false;
    };
    // The leader itself, then each step up.
    for _ in 0..=STEPS_MOST {
        let Some(process) = read(at) else { return false };
        if process.session == Some(session) {
            return true;
        }
        match process.parent {
            Some(parent) if parent != 0 && parent != at => at = parent,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// The processes of a machine: each one's number, parent, session
    /// and terminal.
    struct Machine(BTreeMap<u64, String>);

    impl Machine {
        fn new(processes: &[(u64, u64, Pid, &str)]) -> Machine {
            let file = |&(number, parent, session, terminal): &(u64, u64, Pid, &str)| {
                let text = format!(
                    "number: {number}\nname: sh\nuser: 1000\nparent: {parent}\ngroup: {number}\n\
                     session: {session}\nterminal: {terminal}\nterminal_group: {number}\n"
                );
                (number, text)
            };
            Machine(processes.iter().map(file).collect())
        }

        fn descends(&self, terminal: &str, session: Pid) -> bool {
            let numbers = self.0.keys().copied().collect::<Vec<_>>();
            descends(terminal, session, numbers, |number| self.0.get(&number).cloned())
        }
    }

    /// Spark, consoled, alice's shell on tty2 (session 20), her desktop
    /// with a terminal window whose shell leads session 40 on pts/7,
    /// and bob's shell over SSH on pts/9.
    fn machine() -> Machine {
        Machine::new(&[
            (1, 0, 1, "none"),
            (5, 1, 5, "none"),
            (20, 5, 20, "pts/2"),
            (30, 20, 20, "pts/2"),
            (31, 30, 20, "pts/2"),
            (35, 31, 20, "pts/2"),
            (40, 35, 40, "pts/7"),
            (41, 40, 40, "pts/7"),
            (8, 1, 8, "none"),
            (60, 8, 60, "pts/9"),
            (61, 60, 60, "pts/9"),
        ])
    }

    #[test]
    fn a_terminal_opened_in_the_desktop_is_the_console_s_and_one_over_the_network_is_not() {
        let machine = machine();
        assert!(machine.descends("pts/7", 20));
        // The console's own terminal is its session's.
        assert!(machine.descends("pts/2", 20));
        // Over SSH, a console nobody of that session is on, and a
        // terminal no process is on.
        assert!(!machine.descends("pts/9", 20));
        assert!(!machine.descends("pts/7", 60));
        assert!(!machine.descends("pts/8", 20));
        assert!(!machine.descends("none", 20));
    }

    #[test]
    fn a_session_whose_way_up_is_cut_is_nobody_s() {
        // The terminal window ended, and its shell is the first
        // process's child.
        let mut cut = machine();
        cut.0.remove(&35);
        assert!(!cut.descends("pts/7", 20));
        let taken_in =
            Machine::new(&[(1, 0, 1, "none"), (20, 1, 20, "pts/2"), (40, 1, 40, "pts/7")]);
        assert!(!taken_in.descends("pts/7", 20));
        // The leader ended: the session's number names no process.
        let leaderless = Machine::new(&[(20, 1, 20, "pts/2"), (41, 20, 40, "pts/7")]);
        assert!(!leaderless.descends("pts/7", 20));
        // A process that is its own parent, and parents in a ring.
        let own = Machine::new(&[(40, 40, 40, "pts/7"), (20, 1, 20, "pts/2")]);
        assert!(!own.descends("pts/7", 20));
        let ring = Machine::new(&[(40, 41, 40, "pts/7"), (41, 40, 41, "none")]);
        assert!(!ring.descends("pts/7", 20));
    }

    #[test]
    fn the_way_up_is_followed_for_32_steps_and_no_further() {
        // Process 100 leads the session on pts/7; each process up to
        // `top` is the child of the next, and `top` is of session 20.
        let chain = |top: u64| {
            let mut processes = vec![(100, 101, 100, "pts/7")];
            processes.extend((101..top).map(|number| (number, number + 1, number as Pid, "none")));
            processes.push((top, 1, 20, "pts/2"));
            Machine::new(&processes)
        };
        assert!(chain(132).descends("pts/7", 20));
        assert!(!chain(133).descends("pts/7", 20));
    }

    #[test]
    fn a_status_is_read_for_its_account_parent_session_and_terminal() {
        let status = "number: 77\nname: windowd\nuser: 1000\nparent: 70\ngroup: 77\nsession: 61\n\
                      terminal: pts/3\nterminal_group: 77\n";
        let process = Process::parse(status);
        assert_eq!(
            process,
            Process {
                user: Some(1000),
                parent: Some(70),
                session: Some(61),
                terminal: Some("pts/3".to_owned())
            }
        );
        assert_eq!(Process::parse("terminal: none\n").terminal, None);
        assert_eq!(Process::parse("number: 77\nterminal_session: 4\n"), Process::default());
        assert_eq!(Process::parse("session: none\nparent: -1\n"), Process::default());
    }
}
