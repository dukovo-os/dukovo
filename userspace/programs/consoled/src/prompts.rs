// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Passwords asked on the consoles, and the Ctrl+Alt+Delete menu
//! (ADR 0251); and bundled's questions about apps' permissions (ADR
//! 0224), which authd passes on the same way: O, A or D answer one, Y or
//! N one from `bundle grant`, and Esc or Ctrl+C close it.
//!
//! consoled asks authd(8) `prompts`, and keeps that connection open:
//! authd writes on it an `ask` line each time elevate(8), in a pane on
//! one of the consoles, needs its person's password. consoled shows the
//! prompt on that console's bottom line, takes the keys typed there
//! itself, never handing them to the console's programs, and sends what
//! was typed to authd alone, on a connection of its own. So no program
//! draws the prompt or reads the password, and Ctrl+Alt+Delete, which no
//! program ever receives, brings it back cleared: what is typed after it
//! goes to consoled. A terminal that is not a console's is answered
//! `elsewhere`, and elevate then asks itself. While authd is not running,
//! consoled tries again every 5 seconds.
//!
//! Where prompt.toml(5) says the secure key is required (ADR 0846), a
//! password prompt takes no character until Ctrl+Alt+Delete was pressed
//! while it showed, and its line says so: what a person types after the
//! key is never typed into a line a program drew to look like this one.
//!
//! Where authd says that a prompt's person has a security key or card for it
//! (ADR 0990), Tab goes from the password to the key's PIN and back: see
//! [`key_proof`](crate::key_proof).

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use accounts::request::{Answer, Choice, Prompt, Prompted, Question, Request};
use accounts::security_keys::words;
use display::loan::Asked;

use crate::key_proof::{self, Proof, Way};
use crate::notices::connect_now;
use crate::term::{self, BOLD, Cell, REVERSE, WIDE_TAIL};

/// How long consoled waits to try authd again.
const RETRY: Duration = Duration::from_secs(5);

/// The most bytes of a line from authd; a longer one is dropped.
const LINE_MAX: usize = 4096;

/// The most bytes of a password typed at a prompt, as authd reads no
/// longer request.
const TYPED_MAX: usize = 1024;

/// The bottom line's colours while consoled asks: black on cyan, bold, so
/// that it looks like no notification.
const FG: u8 = 0;
const BG: u8 = 6;
/// A question with a warning: bright white on red.
const WARNING_FG: u8 = 15;
const WARNING_BG: u8 = 1;

/// The keys of a password prompt that waits for the secure key.
const LOCKED_KEYS: &str = "      Ctrl+Alt+Delete: type it    Esc: close";

/// What follows a prompt that a security key or card answers too.
const TO_KEY: &str = "   Tab: use your security key";
const TO_PASSWORD: &str = "   Tab: use your password";
/// Why a key is not asked while another console's prompt has one asked.
const BUSY: &str = "A security key is being asked already. Finish that first";
/// What follows why a key proved nothing.
const GO_ON: &str = "   Enter: go on";

/// A password or a question asked on a console.
pub struct Ask {
    /// authd's number for it.
    id: u64,
    /// The console's index.
    console: usize,
    /// What it asks.
    what: Asking,
    /// Whether it is a password's that takes no character yet: the
    /// secure key is required (prompt.toml(5)) and was not pressed
    /// while it showed.
    locked: bool,
}

/// What an [`Ask`] asks.
enum Asking {
    /// `name`'s password, to run `shown`, or to unlock elevate if it is
    /// empty, and what was typed so far. With `by_key`, a security key or
    /// card of theirs answers it as well, and `way` says which does.
    Password { name: String, shown: String, typed: Vec<u8>, by_key: bool, way: Way },
    /// A question of bundled's, in its words.
    Choose { question: Question, text: String },
}

impl Drop for Ask {
    fn drop(&mut self) {
        if let Asking::Password { typed, .. } = &mut self.what {
            accounts::wipe(typed);
        }
    }
}

/// `text`'s characters with their widths, control characters shown as
/// `?` and those that take no cell left out.
fn widths(text: &str) -> Vec<(char, usize)> {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .map(|c| (c, term::width(c)))
        .filter(|&(_, width)| width > 0)
        .collect()
}

fn width(chars: &[(char, usize)]) -> usize {
    chars.iter().map(|&(_, w)| w).sum()
}

/// `chars` cut to `room` cells with `...` at the end, if it is wider.
fn cut(chars: &mut Vec<(char, usize)>, room: usize) {
    if width(chars) > room {
        let left = room.saturating_sub(3);
        let mut kept = 0;
        chars.retain(|&(_, w)| {
            kept += w;
            kept <= left
        });
        chars.extend([('.', 1); 3]);
    }
}

/// The cells of `chars` after `cells`, in `blank`'s colours, as many as
/// fit in `cols`.
fn put(cells: &mut Vec<Cell>, chars: &[(char, usize)], blank: Cell, cols: usize) {
    for &(c, width) in chars {
        if cells.len() + width > cols {
            break;
        }
        cells.push(Cell { c, ..blank });
        if width == 2 {
            cells.push(Cell { c: ' ', flags: BOLD | WIDE_TAIL, ..blank });
        }
    }
}

impl Ask {
    /// The bottom line's `cols` cells.
    pub fn cells(&self, cols: usize) -> Vec<Cell> {
        match &self.what {
            Asking::Password { name, shown, .. } if self.locked => locked_cells(cols, name, shown),
            Asking::Password { name, shown, by_key, way, .. } => match way {
                Way::Password => {
                    let keys = if *by_key { TO_KEY } else { "" };
                    field_cells(cols, &password_words(name, shown), keys)
                }
                Way::Pin => field_cells(cols, &asked_words(words::FIELD, shown), TO_PASSWORD),
                Way::Asked(_) => said_cells(cols, words::TOUCH, ""),
                Way::Refused(why) => said_cells(cols, &format!("{why}."), GO_ON),
            },
            Asking::Choose { question, text } => question_cells(cols, *question, text),
        }
    }

    /// What it asks for, as a program that has the screens is told.
    pub fn asked(&self) -> Asked {
        match self.what {
            Asking::Password { .. } => Asked::Password,
            Asking::Choose { .. } => Asked::Question,
        }
    }

    /// authd's number for it, which tells one prompt from the next.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// What the screen reader says of it (ADR 0324): all of its words,
    /// none of them cut, and the keys that answer it.
    pub fn spoken(&self) -> String {
        match &self.what {
            Asking::Password { name, shown, by_key, way, .. } => {
                let what = match way {
                    Way::Password => "Password",
                    Way::Pin => words::FIELD,
                    Way::Asked(_) => return format!("{} Esc: close.", words::TOUCH),
                    Way::Refused(why) => {
                        return format!("{why}. Enter: go on. Tab: use your password. Esc: close.");
                    }
                };
                let asked = if shown.is_empty() {
                    format!("Elevate. {what} for {name}, to unlock elevate in this pane.")
                } else {
                    format!("Elevate. {what} for {name}, to run {shown}.")
                };
                match way {
                    _ if self.locked => format!("{asked} Ctrl+Alt+Delete: type it. Esc: close."),
                    Way::Pin => format!(
                        "{asked} Enter alone: use the key's fingerprint reader. Tab: use your \
                         password."
                    ),
                    _ if *by_key => format!("{asked} Tab: use your security key."),
                    _ => asked,
                }
            }
            Asking::Choose { question, text } => {
                let (label, keys) = match question {
                    Question::Permission => ("Permission", "O: once. A: always. D: don't allow."),
                    Question::Warning => ("Warning", "O: once. A: always. D: don't allow."),
                    Question::Grant => ("Permission", "Y: yes. N: no."),
                    Question::Opener => ("Opening files", "Y: yes. N: no."),
                };
                format!("{label}. {text}. {keys}")
            }
        }
    }

    /// What was typed at a password prompt so far.
    #[cfg(test)]
    fn typed(&self) -> &[u8] {
        match &self.what {
            Asking::Password { typed, .. } => typed,
            Asking::Choose { .. } => &[],
        }
    }
}

/// A question's line: `[permission]` or `[warning]` and its words, cut
/// with `...` if they do not fit, then its keys, which always show.
fn question_cells(cols: usize, question: Question, text: &str) -> Vec<Cell> {
    let (fg, bg, label, keys) = match question {
        Question::Permission => {
            (FG, BG, "[permission] ", "      O: once    A: always    D: don't allow")
        }
        Question::Warning => {
            (WARNING_FG, WARNING_BG, "[warning] ", "      O: once    A: always    D: don't allow")
        }
        Question::Grant => (FG, BG, "[permission] ", "?      Y: yes    N: no"),
        Question::Opener => (FG, BG, "[opening files] ", "?      Y: yes    N: no"),
    };
    let blank = Cell { c: ' ', fg, bg, flags: BOLD };
    let mut words = widths(label);
    words.extend(widths(text));
    let keys = widths(keys);
    // A space in front.
    cut(&mut words, cols.saturating_sub(1 + width(&keys)));
    let mut cells = vec![blank];
    put(&mut cells, &words, blank, cols);
    put(&mut cells, &keys, blank, cols);
    cells.resize(cols, blank);
    cells.truncate(cols);
    cells
}

/// What a password prompt's line says is asked: the words that always
/// show, and the command, which is cut if the line is too short.
fn password_words(name: &str, shown: &str) -> (String, String) {
    asked_words(&format!("Password for {name}"), shown)
}

/// The same for `what`, the password or the PIN that is asked.
fn asked_words(what: &str, shown: &str) -> (String, String) {
    let lead = format!("[elevate] {what}, to ");
    if shown.is_empty() {
        (format!("{lead}unlock elevate in this pane"), String::new())
    } else {
        (format!("{lead}run "), shown.to_string())
    }
}

/// A prompt's line that only says something: `text`, cut with `...` if it
/// does not fit, then `keys`, which always show.
fn said_cells(cols: usize, text: &str, keys: &str) -> Vec<Cell> {
    let blank = Cell { c: ' ', fg: FG, bg: BG, flags: BOLD };
    let (mut words, keys) = (widths(text), widths(keys));
    // A space in front.
    cut(&mut words, cols.saturating_sub(1 + width(&keys)));
    let mut cells = vec![blank];
    put(&mut cells, &words, blank, cols);
    put(&mut cells, &keys, blank, cols);
    cells.resize(cols, blank);
    cells.truncate(cols);
    cells
}

/// The line of a password prompt that waits for the secure key: what is
/// asked, then its keys. It has no block: nothing is typed there yet.
fn locked_cells(cols: usize, name: &str, shown: &str) -> Vec<Cell> {
    let (lead, command) = password_words(name, shown);
    said_cells(cols, &(lead + &command), LOCKED_KEYS)
}

/// The line of a prompt that is typed at: the words that always show, the
/// command cut with `...` if it does not fit, `:` and a block where the
/// password or PIN goes, which never shows, and the `keys` that do more.
fn field_cells(cols: usize, (lead, command): &(String, String), keys: &str) -> Vec<Cell> {
    let blank = Cell { c: ' ', fg: FG, bg: BG, flags: BOLD };
    let (lead, keys) = (widths(lead), widths(keys));
    let mut command = widths(command);
    // A space in front, `: ` and the block after.
    let room = cols.saturating_sub(4 + width(&keys));
    cut(&mut command, room.saturating_sub(width(&lead)));
    let mut cells = vec![blank];
    put(&mut cells, &lead, blank, cols);
    put(&mut cells, &command, blank, cols);
    put(&mut cells, &[(':', 1), (' ', 1)], blank, cols);
    if cells.len() < cols {
        cells.push(Cell { flags: BOLD | REVERSE, ..blank });
    }
    put(&mut cells, &keys, blank, cols);
    cells.resize(cols, blank);
    cells.truncate(cols);
    cells
}

/// What a key typed at a prompt did.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    /// No prompt waits on that console: the key is the console's.
    NotTaken,
    /// The prompt took it.
    Taken,
}

/// consoled's connection to authd for prompts, and the prompts asked.
pub struct Prompts {
    stream: Option<UnixStream>,
    /// A line read in part.
    pending: Vec<u8>,
    /// When to try authd again.
    retry_at: Option<Instant>,
    /// Whether consoled said authd went away, so it says so once.
    said_gone: bool,
    /// Whether authd's answer to `prompts` came.
    answered: bool,
    /// The prompts, oldest first: a console shows its oldest.
    asks: Vec<Ask>,
    /// The prompt, asked next, that a security key answers too.
    by_key: Option<u64>,
    /// Whether a password asked from now on waits for the secure key
    /// (prompt.toml(5)).
    required: bool,
}

impl Prompts {
    /// No connection yet: the first try is at once.
    pub fn new(now: Instant) -> Prompts {
        Prompts {
            stream: None,
            pending: Vec::new(),
            retry_at: Some(now),
            said_gone: false,
            answered: false,
            asks: Vec::new(),
            by_key: None,
            required: false,
        }
    }

    /// Whether a password asked from now on takes no character until
    /// the secure key is pressed, as prompt.toml(5) says. One that
    /// waits already stays as it was asked.
    pub fn require_key(&mut self, required: bool) {
        if required != self.required {
            let word = if required { "required" } else { "optional" };
            eprintln!("consoled: Ctrl+Alt+Delete is {word} before a password is typed");
        }
        self.required = required;
    }

    /// The connection's descriptor, to poll, while there is one.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// When to try authd again.
    pub fn deadline(&self) -> Option<Instant> {
        self.retry_at
    }

    /// Tries authd again if it is time.
    pub fn tick(&mut self, now: Instant) {
        if self.retry_at.is_some_and(|at| at <= now) {
            self.connect(now);
        }
    }

    fn connect(&mut self, now: Instant) {
        let connected = connect_now(accounts::SOCKET).and_then(|mut stream| {
            stream.write_all(&Request::Prompts { screen: false }.encode())?;
            stream.shutdown(Shutdown::Write)?;
            Ok(stream)
        });
        match connected {
            Ok(stream) => {
                self.stream = Some(stream);
                self.retry_at = None;
                self.answered = false;
            }
            Err(_) => self.retry_at = Some(now + RETRY),
        }
    }

    fn lost(&mut self, now: Instant, why: &str) {
        if !self.said_gone {
            eprintln!("consoled: lost authd's prompts ({why}); trying again every 5 seconds");
            self.said_gone = true;
        }
        self.stream = None;
        self.pending.clear();
        // authd has elevate ask for these itself now.
        self.asks.clear();
        self.retry_at = Some(now + RETRY);
    }

    /// Reads what authd sent; `console_of` gives the console of a terminal
    /// named as `pts/N`.
    pub fn read(&mut self, now: Instant, console_of: impl Fn(&str) -> Option<usize>) {
        let mut buffer = [0u8; 4096];
        loop {
            let Some(stream) = self.stream.as_mut() else { return };
            match stream.read(&mut buffer) {
                Ok(0) => return self.lost(now, "it closed the connection"),
                Ok(n) => self.take(&buffer[..n], now, &console_of),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return,
                Err(err) => return self.lost(now, &err.to_string()),
            }
        }
    }

    /// Takes in `bytes` from authd.
    fn take(&mut self, bytes: &[u8], now: Instant, console_of: &impl Fn(&str) -> Option<usize>) {
        self.pending.extend_from_slice(bytes);
        while let Some(end) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line).into_owned();
            if !self.answered {
                match Answer::decode(&line) {
                    Answer::Done(_) => {
                        eprintln!("consoled: asking for passwords on the consoles for authd");
                        self.answered = true;
                        self.said_gone = false;
                    }
                    Answer::Refused(why) => return self.lost(now, &why),
                }
                continue;
            }
            match Prompt::decode(&line) {
                Some(Prompt::Ask { id, terminal, name, shown }) => match console_of(&terminal) {
                    Some(console) => {
                        let by_key = self.by_key.take() == Some(id);
                        let (typed, way) = (Vec::new(), Way::Password);
                        let what = Asking::Password { name, shown, typed, by_key, way };
                        self.asks.push(Ask { id, console, what, locked: self.required });
                    }
                    None => answer(id, Prompted::Elsewhere),
                },
                Some(Prompt::Choose { id, terminal, question, text, .. }) => {
                    match console_of(&terminal) {
                        Some(console) => {
                            let what = Asking::Choose { question, text };
                            self.asks.push(Ask { id, console, what, locked: false });
                        }
                        None => answer(id, Prompted::Elsewhere),
                    }
                }
                // The secure screen's are sessiond's: one here was sent
                // astray, and its asker asks itself.
                Some(
                    Prompt::ScreenAsk { id, .. }
                    | Prompt::ScreenFiles { id, .. }
                    | Prompt::ScreenDrive { id, .. }
                    | Prompt::ScreenChoose { id, .. },
                ) => answer(id, Prompted::Elsewhere),
                Some(Prompt::Key { id }) => self.by_key = Some(id),
                // What a key proves for one that is gone is dropped with it.
                Some(Prompt::Done { id }) => self.asks.retain(|ask| ask.id != id),
                None => {}
            }
        }
        if self.pending.len() > LINE_MAX {
            self.pending.clear();
        }
    }

    /// The prompt console `console` shows, if one waits there.
    pub fn shown(&self, console: usize) -> Option<&Ask> {
        self.asks.iter().find(|ask| ask.console == console)
    }

    /// Clears what was typed at console `console`'s prompt, for
    /// Ctrl+Alt+Delete, which a password prompt that waited for the key
    /// is typed at from then on. Whether one waits there.
    pub fn clear(&mut self, console: usize) -> bool {
        match self.asks.iter_mut().find(|ask| ask.console == console) {
            Some(ask) => {
                if let Asking::Password { typed, way, .. } = &mut ask.what {
                    accounts::wipe(typed);
                    typed.clear();
                    if let Way::Refused(_) = way {
                        *way = Way::Pin;
                    }
                }
                ask.locked = false;
                true
            }
            None => false,
        }
    }

    /// Bytes a key sent on console `console`: the prompt's there, if one
    /// waits. At a password prompt Enter answers it, Esc or Ctrl+C closes
    /// it, Backspace takes back a character and Ctrl+U all of them; at a
    /// question its letters answer it, and Esc or Ctrl+C close it. Other
    /// keys go nowhere, as every key but Esc and Ctrl+C does at a
    /// password prompt that waits for the secure key. Tab goes to a
    /// security key's PIN, and back, where a key answers it too.
    pub fn key(&mut self, console: usize, bytes: &[u8]) -> Typed {
        let Some(at) = self.asks.iter().position(|ask| ask.console == console) else {
            return Typed::NotTaken;
        };
        if let Asking::Choose { question, .. } = self.asks[at].what {
            let chose = match (question, bytes) {
                (_, b"\x1b" | b"\x03") => Some(Prompted::Cancelled),
                (Question::Grant | Question::Opener, _) => match bytes {
                    b"y" | b"Y" => Some(Prompted::Chose(Choice::Always)),
                    b"n" | b"N" => Some(Prompted::Chose(Choice::Never)),
                    _ => None,
                },
                (_, b"o" | b"O") => Some(Prompted::Chose(Choice::Once)),
                (_, b"a" | b"A") => Some(Prompted::Chose(Choice::Always)),
                (_, b"d" | b"D") => Some(Prompted::Chose(Choice::Never)),
                _ => None,
            };
            if let Some(chose) = chose {
                let ask = self.asks.remove(at);
                answer(ask.id, chose);
            }
            return Typed::Taken;
        }
        self.password_key(at, bytes);
        Typed::Taken
    }

    /// Bytes a key sent at the password prompt `at`.
    fn password_key(&mut self, at: usize, bytes: &[u8]) {
        let (id, locked) = (self.asks[at].id, self.asks[at].locked);
        let busy = self.proofs().next().is_some();
        let Asking::Password { name, typed, by_key, way, .. } = &mut self.asks[at].what else {
            return;
        };
        match bytes {
            b"\x1b" | b"\x03" => {
                self.asks.remove(at);
                answer(id, Prompted::Cancelled);
            }
            _ if locked => {}
            b"\t" if *by_key => {
                accounts::wipe(typed);
                typed.clear();
                *way = if let Way::Password = way { Way::Pin } else { Way::Password };
            }
            b"\r" | b"\n" => match way {
                Way::Password => {
                    let password = Prompted::Password(typed.clone());
                    self.asks.remove(at);
                    answer(id, password);
                }
                // authd asks for one prompt at a time.
                Way::Pin if busy => *way = Way::Refused(BUSY.into()),
                Way::Pin => {
                    *way = key_proof::ask(name, typed);
                    accounts::wipe(typed);
                    typed.clear();
                }
                Way::Refused(_) => *way = Way::Pin,
                Way::Asked(_) => {}
            },
            _ if matches!(way, Way::Asked(_) | Way::Refused(_)) => {}
            b"\x7f" | b"\x08" => {
                // A whole character, however many bytes it took.
                while let Some(byte) = typed.pop() {
                    if byte & 0xc0 != 0x80 {
                        break;
                    }
                }
            }
            b"\x15" => {
                accounts::wipe(typed);
                typed.clear();
            }
            [0x1b, ..] => {}
            // Text, as much as authd takes.
            text if text.iter().all(|&b| b >= 0x20 && b != 0x7f)
                && typed.len() + text.len() <= TYPED_MAX =>
            {
                typed.extend_from_slice(text);
            }
            _ => {}
        }
    }
}

impl Prompts {
    /// The proofs that authd has a key make.
    fn proofs(&self) -> impl Iterator<Item = &Proof> {
        self.asks.iter().filter_map(|ask| match &ask.what {
            Asking::Password { way: Way::Asked(proof), .. } => Some(proof),
            _ => None,
        })
    }

    /// What to poll for what a security key proved, while one is asked.
    pub fn proof_fd(&self) -> Option<BorrowedFd<'_>> {
        self.proofs().next().map(Proof::fd)
    }

    /// Goes on with what came of a security key: its ticket answers the
    /// prompt, and a refusal shows there.
    pub fn read_proof(&mut self) {
        for at in 0..self.asks.len() {
            let Asking::Password { way, .. } = &mut self.asks[at].what else { continue };
            let Way::Asked(proof) = way else { continue };
            match proof.read() {
                Some(Ok(ticket)) => {
                    let ask = self.asks.remove(at);
                    answer(ask.id, Prompted::Password(ticket));
                }
                Some(Err(why)) => *way = Way::Refused(why),
                None => {}
            }
            return;
        }
    }
}

/// Sends authd what came of prompt `id`, on a connection of its own, not
/// waiting for its answer.
fn answer(id: u64, typed: Prompted) {
    let mut bytes = Request::Prompted { id, typed }.encode();
    let sent = connect_now(accounts::SOCKET).and_then(|mut stream| {
        stream.write_all(&bytes)?;
        stream.shutdown(Shutdown::Write)
    });
    accounts::wipe(&mut bytes);
    if let Err(err) = sent {
        eprintln!("consoled: cannot answer authd's prompt {id}: {err}");
    }
}

/// What Enter does in the Ctrl+Alt+Delete menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    /// Shows the sign-in on a console.
    SignIn,
    /// Keeps the consoles, root's shells, in front of the program that
    /// had the screens.
    Consoles,
    /// Nothing: the consoles are root's shells, and in front already.
    Nothing,
}

/// The Ctrl+Alt+Delete menu on the bottom line, consoled's own, with the
/// line for the graphical console if there is one.
pub fn menu_cells(cols: usize, enter: Enter, graphical: bool) -> Vec<Cell> {
    note_cells(cols, menu_text(enter, graphical))
}

/// The Ctrl+Alt+Delete menu's words. `graphical` adds `Graphical
/// sign-in`, which shows the graphical console.
pub fn menu_text(enter: Enter, graphical: bool) -> &'static str {
    match (enter, graphical) {
        (Enter::SignIn, false) => {
            "Ctrl+Alt+Delete    Enter: sign in    R: restart    P: power off    Esc: back"
        }
        (Enter::Consoles, false) => {
            "Ctrl+Alt+Delete    Enter: consoles    R: restart    P: power off    Esc: back"
        }
        (Enter::Nothing, false) => "Ctrl+Alt+Delete    R: restart    P: power off    Esc: back",
        (Enter::SignIn, true) => {
            "Ctrl+Alt+Delete   Enter: sign in   G: Graphical sign-in   R: restart   P: power off   Esc: back"
        }
        (Enter::Consoles, true) => {
            "Ctrl+Alt+Delete   Enter: consoles   G: Graphical sign-in   R: restart   P: power off   Esc: back"
        }
        (Enter::Nothing, true) => {
            "Ctrl+Alt+Delete   G: Graphical sign-in   R: restart   P: power off   Esc: back"
        }
    }
}

/// `text` on the bottom line, in the colours of consoled's own prompts.
pub fn note_cells(cols: usize, text: &str) -> Vec<Cell> {
    let blank = Cell { c: ' ', fg: FG, bg: BG, flags: BOLD };
    let mut cells = vec![blank];
    cells.extend(text.chars().map(|c| Cell { c, ..blank }));
    cells.resize(cols, blank);
    cells.truncate(cols);
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(cells: &[Cell]) -> String {
        cells.iter().filter(|cell| cell.flags & WIDE_TAIL == 0).map(|cell| cell.c).collect()
    }

    fn ask(console: usize, shown: &str) -> Ask {
        let (name, shown) = ("alice".into(), shown.into());
        let (typed, by_key, way) = (Vec::new(), false, Way::Password);
        let what = Asking::Password { name, shown, typed, by_key, way };
        Ask { id: 3, console, what, locked: false }
    }

    fn question(console: usize, question: Question, text: &str) -> Ask {
        Ask { id: 4, console, what: Asking::Choose { question, text: text.into() }, locked: false }
    }

    #[test]
    fn the_menu_has_the_graphical_sign_in_only_with_a_graphical_console() {
        for enter in [Enter::SignIn, Enter::Consoles, Enter::Nothing] {
            assert!(!menu_text(enter, false).contains("Graphical sign-in"));
            assert!(menu_text(enter, true).contains("Graphical sign-in"));
            assert!(menu_text(enter, true).ends_with("Esc: back"));
        }
    }

    #[test]
    fn a_question_fits_the_line_with_its_keys() {
        let words = "Notes (org.example.notes) asks to: use your documents folder, to read and \
                     change it";
        let cells = question(0, Question::Permission, words).cells(160);
        let shown = text(&cells);
        assert!(shown.starts_with(&format!(" [permission] {words}      O: once")), "{shown}");
        assert!(shown.trim_end().ends_with("O: once    A: always    D: don't allow"), "{shown}");
        assert_eq!((cells[1].fg, cells[1].bg), (FG, BG));
        // At 80 columns the words are cut and the keys stay.
        let cut = text(&question(0, Question::Permission, words).cells(80));
        assert_eq!(cut.chars().count(), 80);
        assert!(cut.contains("...      O: once    A: always    D: don't allow"), "{cut}");
        // A warning is white on red; bundle grant's keys are Y and N.
        let warning = question(0, Question::Warning, "Backup asks to: use all of your files");
        let cells = warning.cells(80);
        assert!(text(&cells).starts_with(" [warning] Backup asks to"));
        assert_eq!((cells[1].fg, cells[1].bg), (WARNING_FG, WARNING_BG));
        let grant = text(&question(0, Question::Grant, "Give Notes: x").cells(80));
        assert!(grant.contains("Give Notes: x?      Y: yes    N: no"), "{grant}");
        let opener = text(&question(0, Question::Opener, "Text: always open with Notes").cells(80));
        assert!(opener.starts_with(" [opening files] Text: always open with Notes?      Y: yes"));
    }

    #[test]
    fn a_question_takes_only_its_keys() {
        let mut prompts = Prompts::new(Instant::now());
        // Keys that answer nothing stay with the prompt, which stays.
        for yes_or_no in [Question::Opener, Question::Grant] {
            prompts.asks.push(question(1, yes_or_no, "Give Notes: x"));
            for key in [&b"o"[..], b"a", b"d", b"\r", b"x", b"\x1b[A"] {
                assert_eq!(prompts.key(1, key), Typed::Taken);
                assert!(prompts.shown(1).is_some());
            }
            assert!(prompts.clear(1));
            assert_eq!(prompts.key(0, b"y"), Typed::NotTaken);
            // Esc closes it (its answer goes to authd, which is not there).
            assert_eq!(prompts.key(1, b"\x1b"), Typed::Taken);
            assert!(prompts.shown(1).is_none());
        }
        prompts.asks.push(question(2, Question::Permission, "x"));
        assert_eq!(prompts.key(2, b"y"), Typed::Taken);
        assert!(prompts.shown(2).is_some());
        assert_eq!(prompts.key(2, b"A"), Typed::Taken);
        assert!(prompts.shown(2).is_none());
    }

    #[test]
    fn the_prompt_fits_the_line() {
        let cells = ask(0, "/system/commands/id").cells(80);
        assert_eq!(cells.len(), 80);
        let shown = text(&cells);
        assert!(
            shown.starts_with(" [elevate] Password for alice, to run /system/commands/id:  "),
            "{shown}"
        );
        // The block where the password goes, after `: `.
        let at = shown.find(": ").unwrap() + 2;
        assert_eq!(cells[at].flags & REVERSE, REVERSE);
        assert_eq!((cells[1].fg, cells[1].bg), (FG, BG));
        // A long command is cut, keeping the block.
        let long = ask(0, &format!("/system/commands/echo {}", "x".repeat(200))).cells(80);
        let shown = text(&long);
        assert!(shown.contains("echo xx"), "{shown}");
        assert!(shown.contains("...:"), "{shown}");
        assert!(long.iter().any(|cell| cell.flags & REVERSE != 0));
        // An unlock names no command.
        assert!(text(&ask(0, "").cells(80)).contains("to unlock elevate in this pane: "));
    }

    #[test]
    fn keys_go_to_the_prompt_only() {
        let mut prompts = Prompts::new(Instant::now());
        prompts.asks.push(ask(1, "/system/commands/id"));
        assert_eq!(prompts.key(0, b"a"), Typed::NotTaken);
        assert_eq!(prompts.key(1, "pé".as_bytes()), Typed::Taken);
        assert_eq!(prompts.key(1, b"\x1b[A"), Typed::Taken);
        assert_eq!(prompts.shown(1).unwrap().typed(), "pé".as_bytes());
        // Backspace takes back a whole character.
        prompts.key(1, b"\x7f");
        assert_eq!(prompts.shown(1).unwrap().typed(), b"p");
        prompts.key(1, b"\x15");
        assert!(prompts.shown(1).unwrap().typed().is_empty());
        prompts.key(1, b"x");
        assert!(prompts.clear(1));
        assert!(prompts.shown(1).unwrap().typed().is_empty());
        assert!(!prompts.clear(0));
    }

    #[test]
    fn where_the_secure_key_is_required_a_password_is_typed_only_after_it() {
        let mut prompts = Prompts::new(Instant::now());
        prompts.require_key(true);
        let console_of = |terminal: &str| (terminal == "pts/4").then_some(1);
        let now = Instant::now();
        prompts.take(b"ok\nask 7 pts/4 alice /system/commands/id\n", now, &console_of);
        // Before the key nothing is typed and Enter answers nothing; the
        // keys stay the prompt's all the same.
        for key in [&b"p"[..], b"w", b"\r", b"\x7f", b"\x15", b"\x1b[A"] {
            assert_eq!(prompts.key(1, key), Typed::Taken);
        }
        let shown = prompts.shown(1).unwrap();
        assert!(shown.typed().is_empty());
        let line = text(&shown.cells(120));
        assert!(
            line.starts_with(
                " [elevate] Password for alice, to run /system/commands/id      Ctrl+"
            ),
            "{line}"
        );
        assert!(line.trim_end().ends_with("Ctrl+Alt+Delete: type it    Esc: close"), "{line}");
        assert!(shown.cells(120).iter().all(|cell| cell.flags & REVERSE == 0));
        assert_eq!(
            shown.spoken(),
            "Elevate. Password for alice, to run /system/commands/id. Ctrl+Alt+Delete: type it. \
             Esc: close."
        );
        // A line too short for the command keeps the keys.
        let short = text(&shown.cells(80));
        assert_eq!(short.chars().count(), 80);
        assert!(short.contains("...      Ctrl+Alt+Delete: type it    Esc: close"), "{short}");
        // The key: the prompt is the usual one, and takes what is typed.
        assert!(prompts.clear(1));
        let shown = prompts.shown(1).unwrap();
        assert!(text(&shown.cells(100)).contains("/system/commands/id: "));
        assert_eq!(shown.spoken(), "Elevate. Password for alice, to run /system/commands/id.");
        assert_eq!(prompts.key(1, b"pw"), Typed::Taken);
        assert_eq!(prompts.shown(1).unwrap().typed(), b"pw");
        // The next one waits for a key of its own, and Esc closes it
        // without one.
        prompts.take(b"ask 8 pts/4 alice \n", now, &console_of);
        assert_eq!(prompts.key(1, b"\r"), Typed::Taken);
        assert_eq!(prompts.shown(1).unwrap().id(), 8);
        assert_eq!(prompts.key(1, b"x"), Typed::Taken);
        assert!(prompts.shown(1).unwrap().typed().is_empty());
        assert_eq!(prompts.key(1, b"\x1b"), Typed::Taken);
        assert!(prompts.shown(1).is_none());
    }

    #[test]
    fn a_question_waits_for_no_key_and_a_prompt_asked_before_the_setting_stays_as_it_was() {
        let mut prompts = Prompts::new(Instant::now());
        let console_of = |terminal: &str| (terminal == "pts/4").then_some(1);
        let now = Instant::now();
        prompts.take(b"ok\nask 7 pts/4 alice /system/commands/id\n", now, &console_of);
        prompts.require_key(true);
        assert_eq!(prompts.key(1, b"pw"), Typed::Taken);
        assert_eq!(prompts.shown(1).unwrap().typed(), b"pw");
        assert_eq!(prompts.shown(1).unwrap().asked(), Asked::Password);
        prompts.key(1, b"\x1b");
        prompts.take(b"choose 9 pts/4 alice grant Give Notes: x\n", now, &console_of);
        assert_eq!(prompts.shown(1).unwrap().asked(), Asked::Question);
        assert_eq!(prompts.key(1, b"y"), Typed::Taken);
        assert!(prompts.shown(1).is_none());
        // Optional again: a password is typed at once.
        prompts.require_key(false);
        prompts.take(b"ask 10 pts/4 alice \n", now, &console_of);
        assert_eq!(prompts.key(1, b"pw"), Typed::Taken);
        assert_eq!(prompts.shown(1).unwrap().typed(), b"pw");
    }

    #[test]
    fn authd_s_lines() {
        let mut prompts = Prompts::new(Instant::now());
        let console_of = |terminal: &str| (terminal == "pts/4").then_some(2);
        let now = Instant::now();
        prompts.take(b"ok\nask 7 pts/4 alice /system/commands/id\n", now, &console_of);
        assert!(prompts.answered);
        let shown = prompts.shown(2).unwrap();
        assert_eq!(shown.id, 7);
        assert!(matches!(&shown.what, Asking::Password { name, .. } if name == "alice"));
        prompts.take(b"ask 8 pts/4 alice \n", now, &console_of);
        // The oldest shows first; done takes one away.
        prompts.take(b"done 7\n", now, &console_of);
        assert_eq!(prompts.shown(2).unwrap().id, 8);
        prompts.take(b"bad line\n", now, &console_of);
        assert_eq!(prompts.asks.len(), 1);
        prompts.take(b"choose 9 pts/4 alice warning Backup asks to: x\n", now, &console_of);
        assert_eq!(prompts.asks.len(), 2);
        let last = &prompts.asks[1];
        assert!(matches!(&last.what, Asking::Choose { question: Question::Warning, text }
            if text == "Backup asks to: x"));
    }

    /// A prompt that a key answers too, with its PIN asked.
    fn at_the_pin() -> Prompts {
        let mut prompts = Prompts::new(Instant::now());
        let console_of = |terminal: &str| (terminal == "pts/4").then_some(1);
        let lines = b"ok\nkey 7\nask 7 pts/4 alice /system/commands/id\nask 8 pts/4 bob \n";
        prompts.take(lines, Instant::now(), &console_of);
        assert_eq!(prompts.key(1, b"half a password"), Typed::Taken);
        assert_eq!(prompts.key(1, b"\t"), Typed::Taken);
        prompts
    }

    /// Has the key be asked, and gives authd's end of that.
    fn asked(prompts: &mut Prompts) -> UnixStream {
        let (ours, authds) = UnixStream::pair().unwrap();
        let Asking::Password { way, .. } = &mut prompts.asks[0].what else { panic!() };
        *way = Way::Asked(Proof::of(ours));
        authds
    }

    #[test]
    fn a_prompt_says_that_a_key_answers_it_only_where_one_does() {
        let mut prompts = at_the_pin();
        let pin = text(&prompts.shown(1).unwrap().cells(80));
        assert!(pin.starts_with(" [elevate] Security key PIN, to run /system/comma...: "), "{pin}");
        assert!(pin.ends_with("   Tab: use your password"), "{pin}");
        assert!(prompts.shown(1).unwrap().typed().is_empty(), "the password went on as a PIN");
        prompts.key(1, b"12");
        prompts.key(1, b"\t");
        let shown = prompts.shown(1).unwrap();
        assert!(shown.typed().is_empty(), "the PIN went on as a password");
        let password = text(&shown.cells(100));
        assert!(password.contains("to run /system/commands/id:     Tab: use your security key"));
        assert!(shown.spoken().ends_with("Tab: use your security key."));
        // The other prompt's person has none: Tab is nothing there.
        prompts.key(1, b"\x1b");
        prompts.key(1, b"\t");
        let other = prompts.shown(1).unwrap();
        assert!(other.spoken().starts_with("Elevate. Password for bob"), "{}", other.spoken());
        assert!(!text(&other.cells(100)).contains("Tab"));
    }

    #[test]
    fn where_the_secure_key_is_required_a_pin_waits_for_it_too() {
        let mut prompts = at_the_pin();
        prompts.key(1, b"\t");
        prompts.asks[0].locked = true;
        prompts.key(1, b"\t");
        assert!(prompts.shown(1).unwrap().spoken().contains("Password for alice"));
        assert!(prompts.clear(1));
        prompts.key(1, b"\t");
        prompts.key(1, b"1234");
        assert_eq!(prompts.shown(1).unwrap().typed(), b"1234");
    }

    #[test]
    fn a_key_s_ticket_answers_the_prompt_and_a_refusal_shows_there() {
        let mut prompts = at_the_pin();
        let mut authd = asked(&mut prompts);
        let line = text(&prompts.shown(1).unwrap().cells(80));
        assert!(line.contains("touch it when it blinks."), "{line}");
        // Nothing is typed while it blinks, and half an answer is none.
        prompts.key(1, b"x");
        prompts.key(1, b"\r");
        authd.write_all(b"no That PIN is").unwrap();
        prompts.read_proof();
        assert!(prompts.proof_fd().is_some());
        assert!(prompts.shown(1).unwrap().typed().is_empty());
        authd.write_all(b" wrong\n").unwrap();
        prompts.read_proof();
        assert!(prompts.proof_fd().is_none());
        let line = text(&prompts.shown(1).unwrap().cells(80));
        assert!(line.starts_with(" That PIN is wrong.   Enter: go on"), "{line}");
        prompts.key(1, b"\r");
        assert!(prompts.shown(1).unwrap().spoken().contains("Security key PIN"));
        let mut authd = asked(&mut prompts);
        authd.write_all(b"ok key-ticket:x\n").unwrap();
        prompts.read_proof();
        assert_eq!(prompts.shown(1).unwrap().id(), 8);
    }

    #[test]
    fn a_key_is_no_longer_asked_for_a_prompt_that_is_left() {
        let leaves: [fn(&mut Prompts); 3] = [
            |prompts| assert_eq!(prompts.key(1, b"\x1b"), Typed::Taken),
            |prompts| assert_eq!(prompts.key(1, b"\t"), Typed::Taken),
            |prompts| prompts.take(b"done 7\n", Instant::now(), &|_| None),
        ];
        for leave in leaves {
            let mut prompts = at_the_pin();
            let mut authd = asked(&mut prompts);
            leave(&mut prompts);
            assert!(prompts.proof_fd().is_none());
            assert_eq!(authd.read(&mut [0; 1]).unwrap(), 0, "authd does not hear of it");
        }
        // authd itself goes: the password is left.
        let mut prompts = at_the_pin();
        drop(asked(&mut prompts));
        prompts.read_proof();
        assert!(prompts.shown(1).unwrap().spoken().contains("Use your password"));
    }
}
