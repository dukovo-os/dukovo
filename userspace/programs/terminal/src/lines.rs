// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal's end of the connection over which the shell in a tab takes
//! a line from an app, which the person then runs or does not (ADR 1479).
//!
//! Only the shell can put a line at its prompt: what is written to its
//! terminal is a line there alone, and acts at once in an editor, over `ssh`
//! or at a question. So the terminal asks, and only while the shell said that
//! its prompt waits. At any other time the answer is given here.
//!
//! The window server asks for it, for the pane in which an app shows a tab
//! ([`crate::pane`]): it has the app's name, and the person's press that is
//! behind each line. No app reaches this, and nothing else in the terminal
//! uses it.
//!
//! **A held key.** The shell counts an Enter once no key came for half a
//! second, and a key that is held can come for the second time later than
//! that. So from the moment a line is sent, no held key goes to the shell
//! until a key is pressed while the line is there.

use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use laid_line::{Line, Reader, ToShell, ToTerminal, Why};

/// What became of a line that was to be put at a shell's prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Laid {
    /// It is there, and Enter runs it.
    There,
    /// Something runs in the tab, or the person types. They can copy it.
    Busy,
    /// The shell does not take this line: it would not be seen whole in the
    /// window, or would not be what runs.
    NotThisLine,
    /// What the tab runs takes no lines: another shell, or a command.
    NotThisShell,
}

/// What is told what became of a line.
type Answer = Box<dyn FnOnce(Laid)>;

/// The connection to the shell of a tab.
pub struct ShellLines {
    /// None once the shell ended it, as when `exec` put another program in
    /// its place.
    socket: Option<UnixStream>,
    reader: Reader,
    /// The prompt that waits, by the number that the shell gave it.
    prompt: Option<u32>,
    /// Whether a command ran before it.
    ran: bool,
    /// Whether the person typed since the prompt, or since the command that
    /// ran before it began.
    typed: bool,
    /// The number of the last line that was sent.
    number: u32,
    /// What hears of that line, until it has the answer.
    answer: Option<Answer>,
    /// Whether a key that is held is kept from the shell.
    holds_back: bool,
    /// What is called each time a command ended.
    ended: Option<Box<dyn FnMut()>>,
}

impl ShellLines {
    /// The connection, and the end of it that the shell is started with.
    ///
    /// # Errors
    ///
    /// When no descriptor is free.
    pub fn pair() -> io::Result<(ShellLines, OwnedFd)> {
        let (own, shells) = UnixStream::pair()?;
        own.set_nonblocking(true)?;
        let lines = ShellLines {
            socket: Some(own),
            reader: Reader::default(),
            prompt: None,
            ran: false,
            typed: false,
            number: 0,
            answer: None,
            holds_back: false,
            ended: None,
        };
        Ok((lines, shells.into()))
    }

    /// The connection, to wait on, while there is one.
    pub fn waited(&self) -> Option<BorrowedFd<'_>> {
        self.socket.as_ref().map(AsFd::as_fd)
    }

    /// Asks the shell to put `line` at its prompt as a line of `from`'s, and
    /// has `answer` hear what became of it: at once where the shell cannot
    /// take it, else once the shell said so.
    pub fn lay(&mut self, line: &Line, from: &str, answer: impl FnOnce(Laid) + 'static) {
        let Some(socket) = &mut self.socket else { return answer(Laid::NotThisShell) };
        let Some(prompt) = self.prompt.filter(|_| self.answer.is_none()) else {
            return answer(Laid::Busy);
        };
        self.number = self.number.wrapping_add(1);
        let message = ToShell::Lay {
            number: self.number,
            prompt,
            text: line.as_str().to_owned(),
            from: laid_line::shown_name(from).unwrap_or_default(),
        };
        // There is room, as the shell has read the line before: it gave the
        // answer.
        if let Err(error) = socket.write_all(&laid_line::encode(&message)) {
            eprintln!("terminal: a line for the shell: {error}");
            self.end();
            return answer(Laid::NotThisShell);
        }
        self.answer = Some(Box::new(answer));
        self.holds_back = true;
    }

    /// Has `hears` called each time a command ended in the shell. It learns
    /// that something may have changed, not what ran or how it ended.
    pub fn on_command_ended(&mut self, hears: impl FnMut() + 'static) {
        self.ended = Some(Box::new(hears));
    }

    /// Takes in what the shell said: a piece of it at a time, so that one that
    /// says things without end keeps nobody else waiting.
    pub fn hear(&mut self) {
        let Some(socket) = &mut self.socket else { return };
        let mut bytes = [0; 4096];
        match socket.read(&mut bytes) {
            Ok(count @ 1..) => self.reader.push(&bytes[..count]),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                return;
            }
            Ok(0) | Err(_) => return self.end(),
        }
        loop {
            match self.reader.take() {
                Ok(Some(message)) => self.act(message),
                Ok(None) => return,
                Err(laid_line::Broken) => return self.end(),
            }
        }
    }

    /// The connection is over: what runs in the tab takes no lines any more.
    fn end(&mut self) {
        self.socket = None;
        self.prompt = None;
        self.answer_with(Laid::NotThisShell);
    }

    fn act(&mut self, message: ToTerminal) {
        match message {
            ToTerminal::Waits { prompt } => {
                self.prompt = Some(prompt);
                let ran = std::mem::take(&mut self.ran);
                // What was typed while the command ran is at this prompt.
                self.typed &= ran;
                if let Some(hears) = self.ended.as_mut().filter(|_| ran) {
                    hears();
                }
            }
            // A line that was sent for the prompt before this is refused at
            // the next one, which may be long from now.
            ToTerminal::Runs => {
                self.prompt = None;
                (self.ran, self.typed) = (true, false);
                self.answer_with(Laid::Busy);
            }
            ToTerminal::Laid { number } if number == self.number => {
                if let Some(answer) = self.answer.take() {
                    answer(Laid::There);
                }
            }
            ToTerminal::Refused { number, why } if number == self.number => {
                self.answer_with(match why {
                    Why::Busy => Laid::Busy,
                    Why::Line => Laid::NotThisLine,
                });
            }
            // Of a line whose answer was given already.
            ToTerminal::Laid { .. } | ToTerminal::Refused { .. } => {}
        }
    }

    /// The line that was sent is not there, as `laid` says.
    fn answer_with(&mut self, laid: Laid) {
        self.holds_back = false;
        if let Some(answer) = self.answer.take() {
            answer(laid);
        }
    }

    /// Whether the shell gets a key that is pressed, or `held` since before.
    pub fn takes_key(&mut self, held: bool) -> bool {
        if !held && self.answer.is_none() {
            self.holds_back = false;
        }
        let takes = !(held && self.holds_back);
        self.typed |= takes;
        takes
    }

    /// A text of the person's went to the shell that they did not type.
    pub fn is_given_text(&mut self) {
        self.typed = true;
    }

    /// Whether the shell's prompt waits with nothing of the person's at it.
    pub fn is_untouched(&self) -> bool {
        self.prompt.is_some() && !self.typed
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use laid_line::MESSAGE_MOST;

    use super::*;
    use crate::tab::tests::tab;

    /// The connection, the shell's end of it, and the answers that came.
    struct Played {
        lines: ShellLines,
        shell: UnixStream,
        answers: Rc<RefCell<Vec<Laid>>>,
    }

    impl Played {
        fn start() -> Played {
            let (lines, shell) = ShellLines::pair().unwrap();
            Played { lines, shell: shell.into(), answers: Rc::default() }
        }

        /// At its prompt of the number `prompt`.
        fn waiting(prompt: u32) -> Played {
            let mut played = Played::start();
            played.says(ToTerminal::Waits { prompt });
            played
        }

        fn says(&mut self, message: ToTerminal) {
            self.shell.write_all(&laid_line::encode(&message)).unwrap();
            self.lines.hear();
        }

        fn lay(&mut self, text: &str) {
            let answers = self.answers.clone();
            let line = Line::new(text).unwrap();
            self.lines.lay(&line, "Fe\u{202e}rn", move |laid| answers.borrow_mut().push(laid));
        }

        /// What the shell was asked.
        fn asked(&mut self) -> ToShell {
            let mut bytes = [0; 1024];
            let count = self.shell.read(&mut bytes).unwrap();
            let mut reader = Reader::default();
            reader.push(&bytes[..count]);
            reader.take().unwrap().unwrap()
        }

        fn answers(&self) -> Vec<Laid> {
            self.answers.take()
        }
    }

    #[test]
    fn a_shell_at_its_prompt_is_asked_and_its_answer_is_handed_on() {
        let mut played = Played::waiting(7);
        played.lay("git status");
        let (text, from) = ("git status".to_owned(), "Fern".to_owned());
        assert_eq!(played.asked(), ToShell::Lay { number: 1, prompt: 7, text, from });
        assert_eq!(played.answers(), []);
        played.says(ToTerminal::Laid { number: 1 });
        assert_eq!(played.answers(), [Laid::There]);
        for (number, why, laid) in [(2, Why::Busy, Laid::Busy), (3, Why::Line, Laid::NotThisLine)] {
            played.lay("ls");
            played.says(ToTerminal::Refused { number, why });
            assert_eq!(played.answers(), [laid]);
        }
    }

    #[test]
    fn a_shell_that_does_not_wait_is_busy() {
        // In its startup files.
        let mut played = Played::start();
        played.lay("ls");
        assert_eq!(played.answers(), [Laid::Busy]);
        // One line is asked for at a time.
        played.says(ToTerminal::Waits { prompt: 1 });
        played.lay("ls");
        played.lay("ls");
        assert_eq!(played.answers(), [Laid::Busy]);
        // The person ran something of their own first. What the shell says to
        // the line in the end is for nobody.
        played.says(ToTerminal::Runs);
        assert_eq!(played.answers(), [Laid::Busy]);
        played.lay("ls");
        assert_eq!(played.answers(), [Laid::Busy]);
        played.says(ToTerminal::Waits { prompt: 2 });
        played.says(ToTerminal::Refused { number: 1, why: Why::Busy });
        assert_eq!(played.answers(), []);
    }

    #[test]
    fn a_program_in_the_shells_place_takes_no_lines() {
        let mut played = Played::waiting(1);
        played.lay("ls");
        let (_, other) = UnixStream::pair().unwrap();
        drop(std::mem::replace(&mut played.shell, other));
        played.lines.hear();
        assert_eq!(played.answers(), [Laid::NotThisShell]);
        assert!(played.lines.waited().is_none());
        played.lay("ls");
        assert_eq!(played.answers(), [Laid::NotThisShell]);
        // Nor does one that says what the shell does not.
        let mut played = Played::waiting(1);
        played.shell.write_all(b"ls\n").unwrap();
        played.lines.hear();
        assert!(played.lines.waited().is_none());
        // Nor a tab that never had a connection.
        let (mut tab, _program) = tab(20, 4);
        let answers = played.answers.clone();
        tab.lay(&Line::new("ls").unwrap(), "Fern", move |laid| answers.borrow_mut().push(laid));
        assert_eq!(played.answers(), [Laid::NotThisShell]);
        assert!(tab.waited_lines().is_none() && tab.takes_key(true));
    }

    #[test]
    fn a_shell_that_speaks_without_end_is_heard_a_piece_at_a_time() {
        let mut played = Played::waiting(1);
        played.shell.set_nonblocking(true).unwrap();
        let many = laid_line::encode(&ToTerminal::Runs).repeat(1000);
        while played.shell.write(&many).is_ok_and(|count| count == many.len()) {}
        played.lines.hear();
        let more = played.lines.waited().unwrap();
        assert!(sysapi::poll::wait_readable(more, Duration::ZERO).unwrap());
        // Nor does text without an end of a line fill the memory.
        let mut played = Played::waiting(1);
        for _ in 0..=MESSAGE_MOST / 4096 {
            played.shell.write_all(&[b' '; 4096]).unwrap();
            played.lines.hear();
        }
        assert!(played.lines.waited().is_none());
    }

    #[test]
    fn whoever_asked_hears_that_a_command_ended() {
        let (lines, shell) = ShellLines::pair().unwrap();
        let mut shell = UnixStream::from(shell);
        let (mut tab, _program) = tab(20, 4);
        tab.set_lines(lines);
        let ended = Rc::new(RefCell::new(0));
        let count = ended.clone();
        tab.on_command_ended(move || *count.borrow_mut() += 1);
        // The first prompt comes after none.
        for (message, counted) in [
            (ToTerminal::Waits { prompt: 1 }, 0),
            (ToTerminal::Runs, 0),
            (ToTerminal::Waits { prompt: 2 }, 1),
            (ToTerminal::Runs, 1),
            (ToTerminal::Waits { prompt: 3 }, 2),
        ] {
            shell.write_all(&laid_line::encode(&message)).unwrap();
            tab.hear_shell();
            assert_eq!(*ended.borrow(), counted, "{message:?}");
        }
    }

    #[test]
    fn a_prompt_is_untouched_until_the_person_types_or_pastes_there() {
        let mut played = Played::start();
        assert!(!played.lines.is_untouched());
        played.says(ToTerminal::Waits { prompt: 1 });
        assert!(played.lines.is_untouched());
        // A line of an app's is none of the person's.
        played.lay("ls");
        played.says(ToTerminal::Laid { number: 1 });
        assert!(played.lines.is_untouched());
        assert!(played.lines.takes_key(false) && !played.lines.is_untouched());
        played.says(ToTerminal::Runs);
        assert!(!played.lines.is_untouched());
        played.says(ToTerminal::Waits { prompt: 2 });
        assert!(played.lines.is_untouched());
        // Enter at the empty prompt, and a key while a command ran.
        assert!(played.lines.takes_key(false));
        played.says(ToTerminal::Waits { prompt: 3 });
        assert!(played.lines.is_untouched());
        played.says(ToTerminal::Runs);
        assert!(played.lines.takes_key(false));
        played.says(ToTerminal::Waits { prompt: 4 });
        assert!(!played.lines.is_untouched());
        played.says(ToTerminal::Waits { prompt: 5 });
        played.lines.is_given_text();
        assert!(!played.lines.is_untouched());
    }

    #[test]
    fn a_held_key_does_not_reach_a_line_that_was_put_there() {
        let mut played = Played::waiting(1);
        assert!(played.lines.takes_key(false) && played.lines.takes_key(true));
        played.lay("ls");
        // Held since before, or pressed before the line was there.
        assert!(!played.lines.takes_key(true));
        assert!(played.lines.takes_key(false) && !played.lines.takes_key(true));
        played.says(ToTerminal::Laid { number: 1 });
        assert!(!played.lines.takes_key(true));
        assert!(played.lines.takes_key(false) && played.lines.takes_key(true));
        // A line that is not there holds nothing back.
        played.lay("ls");
        played.says(ToTerminal::Refused { number: 2, why: Why::Busy });
        assert!(played.lines.takes_key(true));
    }
}
