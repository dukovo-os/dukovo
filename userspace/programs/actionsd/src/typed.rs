// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines the person typed.
//!
//! nukesh knows that every character of a line came from a key of its own
//! terminal. It holds the process it made for such a line and says so on a
//! connection of its own (`typed PROCESS`) before the process runs. Its
//! word counts only from a shell that a terminal of the system's started,
//! which no program can speak for, and only with a key behind it: the
//! window server says whether the person pressed Enter in that terminal,
//! for that shell's own pseudo-terminal, a moment ago. Then the process,
//! which connects next, is the person's own ([`TypedLines::take`]), once.
//!
//! Whatever does not hold leaves the line one more program's, for which
//! the person is asked. So nothing here refuses: the shell is answered
//! whatever became of its word, and lets its process run.

use std::time::Duration;

use sysapi::lineage::{FileId, Lineage};

/// How long a process that was vouched for has to connect. It runs as soon
/// as its shell has the answer.
const CONNECTS_WITHIN: Duration = Duration::from_secs(10);

/// How many words are kept at once. A person types one line at a time, so
/// more are a program's doing, and the oldest go.
const WORDS_MOST: usize = 16;

/// What the window server is to be asked: whether the person pressed Enter
/// a moment ago in the terminal of the process `terminal`, for the
/// pseudo-terminal `pseudo_terminal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entered {
    /// The terminal's process.
    pub terminal: u64,
    /// The file number of the shell's controlling terminal.
    pub pseudo_terminal: u64,
}

/// A shell's word that the person typed the line of a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Word {
    shell: u64,
    process: u64,
}

/// The lines typed that a process is to connect for.
#[derive(Debug, Default)]
pub struct TypedLines {
    /// The words the window server was asked about, by the number of the
    /// question.
    asked: Vec<(u32, Word)>,
    /// The words that held, and until when they do.
    held: Vec<(Word, Duration)>,
}

impl TypedLines {
    /// The process at the other end of `lineage` says that the person
    /// typed the line whose process is `process`. Returns what to ask the
    /// window server, under the number `question`, or nothing when the
    /// word counts for nothing.
    pub fn says(
        &mut self,
        lineage: &Lineage,
        process: u64,
        (shell_file, terminals): (FileId, &[u64]),
        question: u32,
    ) -> Option<Entered> {
        let [shell, terminal, ..] = &lineage.processes[..] else { return None };
        let own_shell = shell.file == Some(shell_file) && shell.programs == 1;
        if !own_shell || !terminals.contains(&terminal.number) {
            return None;
        }
        let pseudo_terminal = shell.terminal?;
        keep(&mut self.asked, (question, Word { shell: shell.number, process }));
        Some(Entered { terminal: terminal.number, pseudo_terminal })
    }

    /// The window server answered `question`: whether the person `typed`.
    pub fn answered(&mut self, question: u32, typed: bool, tick: Duration) {
        let Some(at) = self.asked.iter().position(|(asked, _)| *asked == question) else { return };
        let (_, word) = self.asked.remove(at);
        if typed {
            keep(&mut self.held, (word, tick + CONNECTS_WITHIN));
        }
    }

    /// Whether the person typed the line of the client of `lineage`, which
    /// connected now. The word for it is used up, or it is for nothing: the
    /// program that the shell ran is the one that was typed, and one that
    /// this program ran in its place was not.
    pub fn take(&mut self, lineage: &Lineage, tick: Duration) -> bool {
        self.held.retain(|(_, until)| *until > tick);
        let [client, shell, ..] = &lineage.processes[..] else { return false };
        let word = Word { shell: shell.number, process: client.number };
        let at = self.held.iter().position(|(held, _)| *held == word);
        at.map(|at| self.held.remove(at)).is_some() && client.programs == 1
    }
}

/// Puts `one` at the end of `words`, and lets the oldest go.
fn keep<T>(words: &mut Vec<T>, one: T) {
    if words.len() == WORDS_MOST {
        words.remove(0);
    }
    words.push(one);
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use sysapi::lineage::{LoginKind, Process};

    use super::*;

    const SHELL: FileId = FileId { mount: 1, file: 11 };
    const TERMINALS: &[u64] = &[100];
    const AT: Duration = Duration::from_secs(60);

    fn process(number: u64) -> Process {
        Process {
            number,
            user: 1000,
            login: 40,
            login_kind: Some(LoginKind::Screen),
            terminal: Some(7),
            foreground: true,
            file: Some(SHELL),
            programs: 1,
            path: OsString::from("/system/commands/nukesh"),
            path_cut: false,
        }
    }

    fn lineage(processes: impl IntoIterator<Item = Process>) -> Lineage {
        Lineage { processes: processes.into_iter().collect(), cut: false }
    }

    /// The shell 300 of the terminal 100, as it connects itself.
    fn shell() -> Lineage {
        lineage([process(300), process(100)])
    }

    /// `client`, which the shell `shell` made.
    fn client(client: u64, shell: u64) -> Lineage {
        lineage([process(client), process(shell), process(100)])
    }

    /// The lines after the shell said that the person typed that of 900,
    /// and the window server that they did press Enter.
    fn vouched() -> TypedLines {
        let mut lines = TypedLines::default();
        let asks = lines.says(&shell(), 900, (SHELL, TERMINALS), 1);
        assert_eq!(asks, Some(Entered { terminal: 100, pseudo_terminal: 7 }));
        lines.answered(1, true, AT);
        lines
    }

    #[test]
    fn a_line_is_the_person_s_once() {
        let mut lines = vouched();
        assert!(!lines.take(&client(901, 300), AT), "another process of the shell's");
        assert!(!lines.take(&client(900, 301), AT), "another shell's process");
        assert!(lines.take(&client(900, 300), AT));
        assert!(!lines.take(&client(900, 300), AT), "it connects again");
    }

    #[test]
    fn a_program_that_the_typed_one_became_was_not_typed() {
        let mut became = client(900, 300);
        became.processes[0].programs = 2;
        assert!(!vouched().take(&became, AT));
    }

    #[test]
    fn a_line_with_no_enter_behind_it_is_not_the_person_s() {
        let mut lines = TypedLines::default();
        lines.says(&shell(), 900, (SHELL, TERMINALS), 1);
        assert!(!lines.take(&client(900, 300), AT), "before the window server answered");
        lines.answered(2, true, AT);
        lines.answered(1, false, AT);
        lines.answered(1, true, AT);
        assert!(!lines.take(&client(900, 300), AT));
    }

    #[test]
    fn a_line_s_process_has_ten_seconds_to_connect() {
        let mut lines = vouched();
        assert!(!lines.take(&client(900, 300), AT + CONNECTS_WITHIN));
    }

    #[test]
    fn only_a_shell_that_the_system_s_terminal_started_has_a_word() {
        let cases = [
            ("no terminal of the system's", lineage([process(300), process(120)])),
            ("another program", {
                let file = Some(FileId { mount: 9, file: 9 });
                lineage([Process { file, ..process(300) }, process(100)])
            }),
            ("it ran in another program's place", {
                lineage([Process { programs: 2, ..process(300) }, process(100)])
            }),
            ("it has no terminal", {
                lineage([Process { terminal: None, ..process(300) }, process(100)])
            }),
            ("nothing above it", lineage([process(300)])),
        ];
        for (what, lineage) in cases {
            let mut lines = TypedLines::default();
            assert_eq!(lines.says(&lineage, 900, (SHELL, TERMINALS), 1), None, "{what}");
            lines.answered(1, true, AT);
            assert!(!lines.take(&client(900, 300), AT), "{what}");
        }
    }

    #[test]
    fn a_flood_of_words_pushes_out_the_oldest() {
        let mut lines = vouched();
        for question in 2..100 {
            lines.says(&shell(), u64::from(question) + 1000, (SHELL, TERMINALS), question);
            lines.answered(question, true, AT);
        }
        assert_eq!((lines.asked.len(), lines.held.len()), (0, WORDS_MOST));
        assert!(!lines.take(&client(900, 300), AT));
    }
}
