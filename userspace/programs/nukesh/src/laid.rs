// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines that an app puts at the prompt (ADR 1479).
//!
//! Terminal starts the shell with one end of a pair of sockets
//! (`--lines-from`), and over it asks the shell to put a line at the prompt
//! (`laid_line`). The shell alone can do that: characters that are sent to a
//! terminal are a line only while a prompt waits, and in an editor, over
//! `ssh` or at a question they act at once.
//!
//! What holds here:
//!
//! - **The line is never run for the person.** It is put in as text, never as
//!   keys, and Enter counts only once no key came for [`QUIET`]: neither a
//!   held Enter nor one meant for the empty prompt runs it. Any other key in
//!   that time takes the line away, out of reach of undo, and does what it
//!   does at an empty prompt.
//! - **Only the editor's own empty prompt takes one**, at the shell's own
//!   terminal, with no menu and no search open and no key waiting. Else the
//!   answer is that the shell is busy.
//! - **It is seen for what it is**: whole, in the color of what was not typed,
//!   with who put it there below it.
//! - **It never counts as typed** ([`crate::typed`]), also after the person
//!   changed it.
//! - **No program that the shell runs has the connection**: it is closed on
//!   exec from before the first startup file is read.
//!
//! [`Lines`] is what the parts of the line editor share. [`Source`] waits for
//! Terminal's messages beside the keyboard, [`Guard`] sees each key's effect
//! before the editor does, and [`drawn`] draws. A line that does not show is
//! refused in [`State::judge`]; one that shows and goes away again was taken by
//! [`Guard`] or no longer fits the window ([`State::look`]).

mod drawn;

use std::io::{self, ErrorKind, Read as _};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use laid_line::{Line, Reader, ToShell, ToTerminal, Why};
use reedline::{
    EditCommand, EditMode, LineInWait, LineSource, PromptEditMode, ReedlineEvent, ReedlineRawEvent,
    Signal,
};
use sysapi::poll::{self, PollFd};
use sysapi::signal;

use crate::assist::Handle;
use crate::history::Expanded;
use crate::shell::Shell;
use crate::typed::Keys;
use crate::{abbr, editor, hangup, sys};

/// How long no key may come before Enter runs the line that was put there.
const QUIET: Duration = Duration::from_millis(500);

/// Who put a line there whose name has nothing to show.
const NAMELESS: &str = "another app";

/// The connection to Terminal and the line it put at the prompt, as the parts
/// of the line editor share them.
#[derive(Clone, Debug)]
pub struct Lines(Arc<Mutex<State>>);

#[derive(Debug)]
struct State {
    /// The connection; none once it ended.
    socket: Option<UnixStream>,
    reader: Reader,
    /// Whether the keys of this read come from the shell's own terminal.
    own: bool,
    /// Whether Terminal was told that the prompt waits, and not yet that
    /// something runs.
    waits: bool,
    /// The number of the prompt that Terminal was told of last.
    prompt: u32,
    line: Option<Standing>,
    /// The line that Enter would have run and that the person took away, for
    /// as long as undo can bring it back.
    gone: Option<Standing>,
    /// Whether the last key was one for undo or redo.
    undone: bool,
}

/// A line that stands at the prompt.
#[derive(Debug)]
struct Standing {
    number: u32,
    text: String,
    /// Who put it there: a name between quotes, as one can be a sentence that
    /// says something else of Enter, or [`NAMELESS`].
    from: String,
    /// Whether no key came for [`QUIET`], so that Enter runs it, and Terminal
    /// was told that it is there.
    settled: bool,
}

impl Standing {
    /// What is drawn below the line.
    fn label(&self) -> String {
        format!("  Put here by {}. Enter runs it, Ctrl+C takes it away.", self.from)
    }

    /// What stands after the prompt with it, which is to be seen whole.
    fn shown(&self) -> String {
        format!("{}\n{}", self.text, self.label())
    }
}

impl Lines {
    /// Takes the connection that the shell's parent left open as descriptor
    /// `number`, out of the way of the numbers that redirections name.
    ///
    /// # Errors
    ///
    /// When it is no connected socket that the parent left open.
    pub fn from_parent(number: i32) -> io::Result<Lines> {
        let handed = sysapi::fd::handed_down(number)?;
        let socket = if number < sys::HIGH_FD {
            // The numbers below are kept, so the copy lands above them.
            let high = UnixStream::from(handed.try_clone()?);
            drop(handed);
            sys::keep_redirection_numbers();
            high
        } else {
            UnixStream::from(handed)
        };
        // A file, or a socket of another kind, has no such other end.
        socket.peer_addr()?;
        socket.set_nonblocking(true)?;
        Ok(Lines::over(socket))
    }

    /// The lines that come over `socket`, which does not block.
    pub fn over(socket: UnixStream) -> Lines {
        Lines(Arc::new(Mutex::new(State {
            socket: Some(socket),
            reader: Reader::default(),
            own: false,
            waits: false,
            prompt: 0,
            line: None,
            gone: None,
            undone: false,
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A read of the editor starts; `own` says whether its keys come from the
    /// shell's own terminal.
    pub fn begin(&self, own: bool) {
        self.state().own = own;
    }

    /// The prompt does not wait any more: a command runs, or a program that
    /// takes the keys.
    pub fn runs(&self) {
        let mut state = self.state();
        if std::mem::take(&mut state.waits) {
            state.say(ToTerminal::Runs);
        }
    }

    /// The editor read `read`. A line that was put there is gone with it, but
    /// where the editor goes on with what stands at the prompt.
    pub fn read(&self, read: &io::Result<Signal>) {
        if matches!(read, Ok(Signal::HostCommand(_) | Signal::ExternalBreak(_))) {
            return;
        }
        self.replaced();
        if matches!(read, Ok(Signal::Success(text)) if !text.trim().is_empty()) {
            self.runs();
        }
    }

    /// Something else stands at the prompt than the line that was put there.
    pub fn replaced(&self) {
        let mut state = self.state();
        state.drop_line(Why::Busy);
        state.gone = None;
    }

    /// What waits for Terminal's messages beside the keyboard, whose keys
    /// `keys` watches, for the shell of `shell`.
    pub fn source(&self, keys: Keys, shell: Handle) -> Box<dyn LineSource> {
        Box::new(Source { lines: self.clone(), keys, shell })
    }

    /// `inner`, with Enter held back from a line that the person has not seen
    /// yet.
    pub fn guard(&self, inner: Box<dyn EditMode>) -> Box<dyn EditMode> {
        Box::new(Guard { lines: self.clone(), inner })
    }
}

impl State {
    /// Sends `message`. A connection that does not take it is of no more use:
    /// Terminal reads all that the shell says.
    fn say(&mut self, message: ToTerminal) {
        let bytes = laid_line::encode(&message);
        let sent = self.socket.as_ref().map(|socket| sysapi::net::write_quietly(socket, &bytes));
        if sent.is_some_and(|sent| !sent.is_ok_and(|count| count == bytes.len())) {
            self.socket = None;
        }
    }

    /// The line is not at the prompt any more. Terminal is told `why`, unless
    /// it was told that the line is there.
    fn drop_line(&mut self, why: Why) {
        self.gone = self.line.take_if(|line| line.settled);
        if let Some(Standing { number, .. }) = self.line.take() {
            self.say(ToTerminal::Refused { number, why });
        }
    }

    /// Finds the line that the person took away at the prompt again, where
    /// `buffer` stands, once undo brought it back.
    fn find_again(&mut self, buffer: &str) {
        if self.undone && self.line.is_none() {
            self.line = self.gone.take_if(|gone| gone.text == buffer);
        }
    }

    /// Looks at what became of the line at the prompt, and gives the edits
    /// that take it away when it cannot be seen whole any more.
    fn look(&mut self, now: &LineInWait<'_>) -> Vec<EditCommand> {
        self.find_again(now.buffer);
        let Some(line) = &self.line else { return Vec::new() };
        if now.buffer.is_empty() {
            self.drop_line(Why::Busy);
        } else if now.buffer == line.text && !(now.fits)(&line.shown()) {
            let edits = if line.settled { vec![EditCommand::Clear] } else { taken_out() };
            self.drop_line(Why::Line);
            return edits;
        }
        Vec::new()
    }

    /// Tells Terminal that the prompt waits, unless it knows.
    fn tell_that_it_waits(&mut self) {
        if !std::mem::replace(&mut self.waits, true) {
            self.prompt = self.prompt.wrapping_add(1);
            self.say(ToTerminal::Waits { prompt: self.prompt });
        }
    }

    /// Takes in what came, a piece at a time, so that no flood of messages
    /// keeps the editor from its keys, and gives the messages that are whole.
    /// One that is none of ours ends the connection.
    fn received(&mut self) -> Vec<ToShell> {
        let Some(socket) = &mut self.socket else { return Vec::new() };
        let mut bytes = [0; 4096];
        match socket.read(&mut bytes) {
            Ok(count @ 1..) => self.reader.push(&bytes[..count]),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                return Vec::new();
            }
            Ok(0) | Err(_) => {
                self.socket = None;
                return Vec::new();
            }
        }
        let mut messages = Vec::new();
        loop {
            match self.reader.take() {
                Ok(Some(message)) => messages.push(message),
                Ok(None) => return messages,
                Err(laid_line::Broken) => {
                    self.socket = None;
                    return messages;
                }
            }
        }
    }

    /// Puts the line of a message that came at the prompt that `now` is, and
    /// gives the edits for it. All others get their answer.
    fn take(&mut self, now: &LineInWait<'_>, shell: &Handle) -> Vec<EditCommand> {
        let mut edits = Vec::new();
        for ToShell::Lay { number, prompt, text, from } in self.received() {
            let from = laid_line::shown_name(&from);
            let from = from.map_or_else(|| NAMELESS.to_owned(), |name| format!("“{name}”"));
            let line = Standing { number, text, from, settled: false };
            // What was sent for the prompt before is not for this one, where
            // the person may just have pressed a key that they hold.
            let judged =
                if prompt == self.prompt { self.judge(&line, now, shell) } else { Err(Why::Busy) };
            match judged {
                Ok(()) => {
                    edits.push(EditCommand::InsertString(line.text.clone()));
                    self.line = Some(line);
                }
                Err(why) => self.say(ToTerminal::Refused { number, why }),
            }
        }
        edits
    }

    /// Whether `line` may be put at the prompt that `now` is.
    fn judge(&self, line: &Standing, now: &LineInWait<'_>, shell: &Handle) -> Result<(), Why> {
        if self.line.is_some() || !now.at_rest {
            return Err(Why::Busy);
        }
        let text = Line::new(&line.text).map_err(|_| Why::Line)?;
        let shell = shell.get().ok_or(Why::Busy)?;
        let mut shell = shell.try_borrow_mut().map_err(|_| Why::Busy)?;
        let whole = runs_as_shown(&mut shell, text.as_str()) && (now.fits)(&line.shown());
        if whole { Ok(()) } else { Err(Why::Line) }
    }
}

/// Whether Enter runs `text` as it is: it is a whole command, and the shell
/// puts nothing in for it from the history or the person's abbreviations.
fn runs_as_shown(shell: &mut Shell, text: &str) -> bool {
    let options = shell.parse_options();
    !editor::needs_more(text, options.clone())
        && editor::mistake(text, options).is_none()
        && matches!(shell.expand_history(text), Ok(Expanded::Same))
        && abbr::grow(shell, text, text.len()).is_none()
}

/// Waits for the keyboard and for Terminal's messages.
struct Source {
    lines: Lines,
    keys: Keys,
    shell: Handle,
}

impl LineSource for Source {
    fn wait(
        &mut self,
        now: &LineInWait<'_>,
        timeout: Option<Duration>,
    ) -> io::Result<Vec<EditCommand>> {
        let mut state = self.lines.state();
        let edits = state.look(now);
        if !edits.is_empty() {
            return Ok(edits);
        }
        // Descriptor 0 is where the editor reads its keys only while it is the
        // shell's own terminal. A line that stands there outlives its
        // connection, and Enter is to run it still.
        if !state.own || (state.socket.is_none() && state.line.is_none()) {
            drop(state);
            hangup::wait_for_key(timeout)?;
            return Ok(Vec::new());
        }
        state.tell_that_it_waits();
        // The editor's library reads a change of the window's size from the
        // signal, which must not come between its look and the wait here.
        signal::block(&[libc::SIGWINCH])?;
        let edits = state.wait(now, timeout, &self.shell);
        signal::unblock(&[libc::SIGWINCH])?;
        if matches!(&edits, Ok(edits) if !edits.is_empty()) {
            self.keys.doubt();
        }
        edits
    }
}

impl State {
    /// Waits until a key or a signal comes, `timeout` passes, or a line is
    /// put at the prompt, whose edits it gives. A line that stands there is
    /// settled once [`QUIET`] passed in the wait for a key: a key that came in
    /// that time is found here however late the shell gets to run. A terminal
    /// that is gone is an error.
    fn wait(
        &mut self,
        now: &LineInWait<'_>,
        timeout: Option<Duration>,
        shell: &Handle,
    ) -> io::Result<Vec<EditCommand>> {
        hangup::still_there()?;
        if crossterm::event::poll(Duration::ZERO)? {
            return Ok(Vec::new());
        }
        loop {
            let unsettled = self.line.as_ref().is_some_and(|line| !line.settled);
            let wait = if unsettled { Some(QUIET) } else { timeout };
            let keyboard = std::io::stdin();
            let socket = self.socket.as_ref().map(AsFd::as_fd);
            let mut waited = [
                PollFd::new(keyboard.as_fd(), libc::POLLIN),
                PollFd::optional(socket, libc::POLLIN),
            ];
            let ready = match poll::poll_letting_in(&mut waited, wait, libc::SIGWINCH) {
                Ok(ready) => ready,
                Err(error) if error.kind() == ErrorKind::Interrupted => return Ok(Vec::new()),
                Err(error) => return Err(error),
            };
            let key_waits = waited[0].revents() != 0;
            if ready == 0 && unsettled {
                self.settle();
            } else if ready == 0 || key_waits {
                hangup::still_there()?;
                return Ok(Vec::new());
            } else {
                let edits = self.take(now, shell);
                if !edits.is_empty() {
                    return Ok(edits);
                }
            }
        }
    }

    /// No key came for [`QUIET`]: Enter runs the line that stands there.
    fn settle(&mut self) {
        if let Some(line) = &mut self.line {
            line.settled = true;
            let number = line.number;
            self.say(ToTerminal::Laid { number });
        }
    }

    /// What the editor is to do for `event`, which a key has made: Enter does
    /// nothing until a line that was put there is settled, and anything else
    /// takes that line away first.
    fn let_through(&mut self, event: ReedlineEvent) -> ReedlineEvent {
        self.undone = holds(&event, undoes);
        if self.line.as_ref().is_none_or(|line| line.settled)
            || matches!(event, ReedlineEvent::None | ReedlineEvent::Resize(..))
        {
            return event;
        }
        if holds(&event, enters) {
            return ReedlineEvent::None;
        }
        self.drop_line(Why::Busy);
        ReedlineEvent::Multiple(vec![ReedlineEvent::Edit(taken_out()), event])
    }
}

/// Whether `what` holds of `event` or of one that it is made of: a key of vi's
/// is several.
fn holds(event: &ReedlineEvent, what: fn(&ReedlineEvent) -> bool) -> bool {
    match event {
        ReedlineEvent::Multiple(events) | ReedlineEvent::UntilFound(events) => {
            events.iter().any(|event| holds(event, what))
        }
        event => what(event),
    }
}

/// Whether `event` is an Enter, under each of its names.
fn enters(event: &ReedlineEvent) -> bool {
    matches!(event, ReedlineEvent::Enter | ReedlineEvent::Submit | ReedlineEvent::SubmitOrNewline)
}

/// Whether `event` is for undo or redo.
fn undoes(event: &ReedlineEvent) -> bool {
    let ReedlineEvent::Edit(edits) = event else { return false };
    edits.iter().any(|edit| matches!(edit, EditCommand::Undo | EditCommand::Redo))
}

/// The edits that take the line out which was put in last, and leave it to
/// neither undo nor redo: a key that took it away is not to bring it back, with
/// an Enter behind it that was meant for the empty prompt.
fn taken_out() -> Vec<EditCommand> {
    // An edit after the undo, were it of nothing, leaves nothing to redo.
    vec![EditCommand::Undo, EditCommand::InsertString(String::new())]
}

/// The editor's keys, on their way from the edit mode to the editor.
struct Guard {
    lines: Lines,
    inner: Box<dyn EditMode>,
}

impl EditMode for Guard {
    fn parse_event(&mut self, event: ReedlineRawEvent) -> ReedlineEvent {
        let event = self.inner.parse_event(event);
        if matches!(event, ReedlineEvent::OpenEditor) {
            self.lines.runs();
        }
        self.lines.state().let_through(event)
    }

    fn edit_mode(&self) -> PromptEditMode {
        self.inner.edit_mode()
    }
}
