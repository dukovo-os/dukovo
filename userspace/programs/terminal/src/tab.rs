// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tab: a program on a pseudo-terminal, and the screen it writes.
//!
//! The screen is `alacritty_terminal`'s (ADR 0864): the cells, the
//! lines kept above them, the modes a program sets, and the selection.
//! What the program writes is read here and given to the screen; what
//! the screen answers a program (where the cursor is, what a colour
//! is) and what the person types is written back.
//!
//! Neither side waits for the other. The terminal's side does not
//! block: what a program does not take yet is owed to it, up to
//! [`OWED_MOST`], and written when the terminal takes it
//! ([`Tab::write_owed`]); what a program writes is read at most
//! [`READ_MOST`] a turn, so that one tab's flood leaves the others,
//! and the keys, their turn.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener, WindowSize as SizeAnswer};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{ClipboardType, Config, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use laid_line::Line;
use sysapi::terminal::WindowSize;
use sysapi::{Pid, fd};
use window_protocols::shell::Progress;

use crate::access::Names;
use crate::lines::{Laid, ShellLines};
use crate::{label, palette};

/// How much of what a program wrote is read in one turn.
pub const READ_MOST: usize = 1 << 20;

/// How much may be owed to a program that does not read: more is not
/// taken, and the caller is told.
pub const OWED_MOST: usize = 1 << 20;

/// The lines a tab keeps above its screen.
const KEPT_LINES: usize = 10_000;

/// The number the next tab is known by ([`Tab::number`]).
static NEXT: AtomicU32 = AtomicU32::new(1);

/// A screen's size in cells, and a cell's in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// Characters on a line.
    pub columns: u16,
    /// Lines.
    pub lines: u16,
    /// A cell's width and height in pixels.
    pub cell: (u16, u16),
}

impl Size {
    /// The size as a terminal has it (`TIOCSWINSZ`).
    pub fn of_terminal(self) -> WindowSize {
        WindowSize {
            rows: self.lines,
            cols: self.columns,
            width: self.columns.saturating_mul(self.cell.0),
            height: self.lines.saturating_mul(self.cell.1),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        usize::from(self.lines)
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.lines)
    }

    fn columns(&self) -> usize {
        usize::from(self.columns)
    }
}

/// What the screen said while it took in what a program wrote, kept
/// for the tab to act on once the screen is done.
#[derive(Clone, Debug, Default)]
pub struct Heard(Rc<RefCell<Vec<Event>>>);

impl EventListener for Heard {
    fn send_event(&self, event: Event) {
        // What the tab does nothing about is not kept: the screen says
        // some of it each time its view moves, and a tab acts on what
        // was said only when its program writes.
        let unused =
            matches!(event, Event::MouseCursorDirty | Event::CursorBlinkingChange | Event::Wakeup);
        if !unused {
            self.0.borrow_mut().push(event);
        }
    }
}

/// What shows on a tab that is not in front, in place of its close
/// button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    /// Nothing.
    #[default]
    None,
    /// Its program wrote since it was last in front.
    NewText,
    /// Its program rang the bell since it was last in front.
    Bell,
}

/// What came of taking in what a tab's program wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Took {
    /// The screen changed.
    pub changed: bool,
    /// The program set or dropped its title.
    pub titled: bool,
    /// The program rang the bell.
    pub rang: bool,
    /// The program put this on the clipboard (OSC 52).
    pub copied: Option<String>,
}

/// A tab.
pub struct Tab {
    screen: Term<Heard>,
    parser: Processor,
    heard: Heard,
    /// The terminal emulator's side of the pseudo-terminal.
    master: OwnedFd,
    child: Pid,
    /// What the tab was started as: its name when nothing else names
    /// it.
    started: String,
    /// The title its program set.
    title: Option<String>,
    name: String,
    mark: Mark,
    size: Size,
    /// What is owed to the program.
    owed: VecDeque<u8>,
    ended: bool,
    /// Whether it stays once its program ended, until a key.
    stays: bool,
    /// Whether nothing holds the terminal of a tab that stays open any more:
    /// its terminal has no more to read.
    closed: bool,
    /// Whether the program of a tab that stays ended.
    over: bool,
    number: u32,
    /// The pseudo-terminal's number, or 0 before it is set, which is no
    /// pseudo-terminal's.
    terminal: u64,
    names: Names,
    /// The way to put a line at the shell's prompt, where the tab's program
    /// takes any.
    lines: Option<ShellLines>,
}

impl std::fmt::Debug for Tab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tab")
            .field("name", &self.name)
            .field("child", &self.child)
            .field("size", &self.size)
            .field("mark", &self.mark)
            .field("owed", &self.owed.len())
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl Tab {
    /// The tab of the program `child`, started as `started`, on the
    /// pseudo-terminal whose side `master` is, which does not block.
    /// Its screen is `size`.
    pub fn of(master: OwnedFd, child: Pid, started: String, size: Size) -> Tab {
        let heard = Heard::default();
        let config = Config { scrolling_history: KEPT_LINES, ..Config::default() };
        let screen = Term::new(config, &size, heard.clone());
        let name = label::shown(&started);
        Tab {
            screen,
            parser: Processor::new(),
            heard,
            master,
            child,
            started,
            title: None,
            name,
            mark: Mark::None,
            size,
            owed: VecDeque::new(),
            ended: false,
            stays: false,
            closed: false,
            over: false,
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            terminal: 0,
            names: Names::default(),
            lines: None,
        }
    }

    /// The tab's shell takes lines over `lines`.
    pub fn set_lines(&mut self, lines: ShellLines) {
        self.lines = Some(lines);
    }

    /// Asks for `line` to be put at the prompt of the tab's shell, with the
    /// name `from` of who puts it there; `answer` hears what became of it. It
    /// is never run for the person ([`crate::lines`]).
    pub fn lay(&mut self, line: &Line, from: &str, answer: impl FnOnce(Laid) + 'static) {
        match &mut self.lines {
            Some(lines) => lines.lay(line, from, answer),
            None => answer(Laid::NotThisShell),
        }
    }

    /// Has `hears` called each time a command ended in the tab's shell, if it
    /// is one that says so.
    pub fn on_command_ended(&mut self, hears: impl FnMut() + 'static) {
        if let Some(lines) = &mut self.lines {
            lines.on_command_ended(hears);
        }
    }

    /// The connection to the tab's shell, to wait on.
    pub fn waited_lines(&self) -> Option<BorrowedFd<'_>> {
        self.lines.as_ref().and_then(ShellLines::waited)
    }

    /// Takes in what the tab's shell said over that connection.
    pub fn hear_shell(&mut self) {
        if let Some(lines) = &mut self.lines {
            lines.hear();
        }
    }

    /// Whether the program gets a key that is pressed, or `held` since before.
    pub fn takes_key(&mut self, held: bool) -> bool {
        self.lines.as_mut().is_none_or(|lines| lines.takes_key(held))
    }

    /// A text of the person's goes to the program that they did not type.
    pub fn is_given_text(&mut self) {
        if let Some(lines) = &mut self.lines {
            lines.is_given_text();
        }
    }

    /// Whether nothing is lost if the tab closes: its shell waits at a prompt
    /// with nothing typed there, and nothing else runs in it. Of a program
    /// that does not say when it waits nobody knows.
    pub fn is_idle(&self) -> bool {
        self.lines.as_ref().is_some_and(ShellLines::is_untouched)
            && u64::try_from(self.child).is_ok_and(label::is_alone)
    }

    /// The number the tab is known by for as long as it is open, in
    /// whatever window and at whatever place it is: no other tab of
    /// the terminal has it. A screen reader is told of the tab by it.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// The file number of the pseudo-terminal the tab's program is on.
    pub fn terminal(&self) -> u64 {
        self.terminal
    }

    /// The tab's program is on the pseudo-terminal of the file number
    /// `terminal`.
    pub fn set_terminal(&mut self, terminal: u64) {
        self.terminal = terminal;
    }

    /// What the tab's program names for a screen reader.
    pub fn names(&mut self) -> &mut Names {
        &mut self.names
    }

    /// How far the tab's program says it is, and how much of 1000 is done.
    pub fn progress(&self) -> (Progress, u32) {
        self.names.progress()
    }

    /// The screen.
    pub fn screen(&self) -> &Term<Heard> {
        &self.screen
    }

    /// The screen, to scroll it or to select on it.
    pub fn screen_mut(&mut self) -> &mut Term<Heard> {
        &mut self.screen
    }

    /// The tab's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The tab's mark.
    pub fn mark(&self) -> Mark {
        self.mark
    }

    /// The program's process.
    pub fn child(&self) -> Pid {
        self.child
    }

    /// The screen's size.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Whether the program ended, or closed the terminal.
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// The tab stays once its program ended, until a key.
    pub fn stay(&mut self) {
        self.stays = true;
    }

    /// Whether the program of a tab that stays ended.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The program ended as `status` says: the tab takes nothing more. One
    /// that stays says how it ended. Returns whether the screen changed.
    pub fn end(&mut self, status: ExitStatus) -> bool {
        if !self.stays {
            self.ended = true;
            return false;
        }
        self.over = true;
        self.owed.clear();
        self.parser.stop_sync(&mut self.screen);
        // What the program left the screen as does not hide the line: the
        // other screen, its colors, or half a line of its own.
        let line = format!("\x1b[?1049l\x1b[?25l\x1b[0m\r\n{}\r\n", how_it_ended(status));
        self.parser.advance(&mut self.screen, line.as_bytes());
        self.names.hear(line.as_bytes());
        self.heard.0.borrow_mut().clear();
        true
    }

    /// The terminal's side, to wait on, while something may be read of it.
    pub fn waited(&self) -> Option<BorrowedFd<'_>> {
        (!self.closed && !self.over).then(|| self.master.as_fd())
    }

    /// Whether something is owed to the program.
    pub fn owes(&self) -> bool {
        !self.owed.is_empty()
    }

    /// The tab came to the front: its mark has been seen.
    pub fn seen(&mut self) {
        self.mark = Mark::None;
    }

    /// Names the tab anew, from its title or from what runs in it
    /// ([`label::name`]); `home` is the person's home folder. Returns
    /// whether the name changed.
    pub fn rename(&mut self, home: &[u8]) -> bool {
        // The number of a process that ended may be another's.
        if self.over {
            return false;
        }
        let shell = u64::try_from(self.child).unwrap_or(u64::MAX);
        let name = label::name(self.title.as_deref(), shell, &self.started, home);
        let changed = name != self.name;
        self.name = name;
        changed
    }

    /// The folder the tab's shell is in, when the system says it: where
    /// a tab opened from this one starts.
    pub fn folder(&self) -> Option<std::path::PathBuf> {
        use std::os::unix::ffi::OsStringExt;
        if self.over {
            return None;
        }
        let status = label::Status::of(u64::try_from(self.child).ok()?)?;
        status.directory.map(|folder| std::ffi::OsString::from_vec(folder).into())
    }

    /// Takes in what the program wrote, reading through `buffer`, at
    /// most [`READ_MOST`]; `front` says whether the tab is in front,
    /// where it takes no mark. A program that closed the terminal has
    /// [`ended`](Tab::ended).
    pub fn take(&mut self, buffer: &mut [u8], front: bool) -> Took {
        let mut took = Took::default();
        let mut read = 0;
        while self.reads() && read < READ_MOST {
            match fd::read(&self.master, buffer) {
                Ok(0) => self.close(),
                Ok(count) => {
                    self.parser.advance(&mut self.screen, &buffer[..count]);
                    self.names.hear(&buffer[..count]);
                    read += count;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                // A pseudo-terminal whose programs are all gone reads
                // as an error (EIO), not as an end.
                Err(_) => self.close(),
            }
        }
        took.changed = read > 0;
        self.act(&mut took);
        if took.changed && !front && self.mark == Mark::None {
            self.mark = Mark::NewText;
        }
        if took.rang && !front {
            self.mark = Mark::Bell;
        }
        took
    }

    /// Whether more may be read of the terminal.
    fn reads(&self) -> bool {
        !self.ended && !self.closed && !self.over
    }

    /// Nothing holds the terminal open any more. The process says how it
    /// ended as it is taken out of the process table, which a tab that stays
    /// waits for.
    fn close(&mut self) {
        self.closed = true;
        self.ended = !self.stays;
    }

    /// Acts on what the screen said while it took the program's
    /// writing in.
    fn act(&mut self, took: &mut Took) {
        let events = std::mem::take(&mut *self.heard.0.borrow_mut());
        for event in events {
            match event {
                Event::Title(title) => {
                    self.title = Some(title);
                    took.titled = true;
                }
                Event::ResetTitle => {
                    self.title = None;
                    took.titled = true;
                }
                Event::Bell => took.rang = true,
                Event::PtyWrite(answer) => {
                    let _ = self.write(answer.as_bytes());
                }
                Event::ColorRequest(index, answer) => {
                    let colour = match self.screen.colors()[index] {
                        Some(changed) => changed,
                        None => to_rgb(palette::by_number(index)),
                    };
                    let _ = self.write(answer(colour).as_bytes());
                }
                Event::TextAreaSizeRequest(answer) => {
                    let size = SizeAnswer {
                        num_lines: self.size.lines,
                        num_cols: self.size.columns,
                        cell_width: self.size.cell.0,
                        cell_height: self.size.cell.1,
                    };
                    let _ = self.write(answer(size).as_bytes());
                }
                // A program may put text on the clipboard, and never
                // read it: the screen's settings leave OSC 52's read
                // off, so no load is ever asked for.
                Event::ClipboardStore(ClipboardType::Clipboard, text) => took.copied = Some(text),
                Event::Exit => self.ended = true,
                Event::ClipboardStore(ClipboardType::Selection, _)
                | Event::ClipboardLoad(..)
                | Event::CursorBlinkingChange
                | Event::MouseCursorDirty
                | Event::Wakeup
                | Event::ChildExit(_) => {}
            }
        }
    }

    /// When a program's synchronized update (mode 2026) ends by itself
    /// if the program does not end it: until then the screen holds
    /// what the program writes back.
    pub fn held_until(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    /// Ends a synchronized update whose time has passed, at `now`.
    /// Returns whether the screen changed.
    pub fn release_held(&mut self, now: Instant) -> bool {
        if self.held_until().is_none_or(|until| until > now) {
            return false;
        }
        self.parser.stop_sync(&mut self.screen);
        let mut took = Took::default();
        self.act(&mut took);
        true
    }

    /// Sends `bytes` to the program: what the terminal takes now is
    /// written, and the rest is owed.
    ///
    /// # Errors
    ///
    /// `ErrorKind::StorageFull` when that would owe the program more
    /// than [`OWED_MOST`]: nothing of `bytes` is sent then.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !self.reads() {
            return Ok(());
        }
        if self.owed.len() + bytes.len() > OWED_MOST {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.owed.extend(bytes);
        self.write_owed();
        Ok(())
    }

    /// Writes what is owed to the program, as much as the terminal
    /// takes.
    pub fn write_owed(&mut self) {
        while !self.owed.is_empty() && self.reads() {
            let (first, _) = self.owed.as_slices();
            match fd::write(&self.master, first) {
                Ok(count) => drop(self.owed.drain(..count)),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => self.close(),
            }
        }
    }

    /// Gives the screen the size `size`, and tells the program's
    /// terminal, which tells the program (SIGWINCH).
    pub fn resize(&mut self, size: Size) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.screen.resize(size);
        // A terminal that is gone has nobody to tell.
        let _ = sysapi::terminal::set_window_size(&self.master, size.of_terminal());
    }

    /// What of the program's modes the keys and the pointer ask about.
    pub fn mode(&self) -> TermMode {
        *self.screen.mode()
    }
}

/// What a tab that stays says once its program ended as `status` says.
fn how_it_ended(status: ExitStatus) -> String {
    let ended = match (status.code(), status.signal()) {
        (Some(code), _) => format!("The program ended with exit status {code}."),
        (None, Some(signal)) => format!("The program was ended by signal {signal}."),
        (None, None) => "The program ended.".to_owned(),
    };
    format!("{ended} Press a key to close.")
}

/// A colour as the screen's answers take it.
fn to_rgb(colour: window_frame::Colour) -> alacritty_terminal::vte::ansi::Rgb {
    alacritty_terminal::vte::ansi::Rgb { r: colour.red, g: colour.green, b: colour.blue }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use alacritty_terminal::index::{Column, Line, Point};

    use super::*;

    /// A tab on one end of a socket pair, which stands in for the
    /// pseudo-terminal, and the program's end.
    pub(crate) fn tab(columns: u16, lines: u16) -> (Tab, UnixStream) {
        tab_of(0, columns, lines)
    }

    /// As [`tab`], for a program that is the process `child`.
    pub(crate) fn tab_of(child: Pid, columns: u16, lines: u16) -> (Tab, UnixStream) {
        let (master, program) = UnixStream::pair().unwrap();
        master.set_nonblocking(true).unwrap();
        let size = Size { columns, lines, cell: (8, 21) };
        (Tab::of(master.into(), child, "nukesh".into(), size), program)
    }

    /// The text of line `line` of the screen, without the blanks at
    /// its end.
    pub(crate) fn line_of(tab: &Tab, line: i32) -> String {
        let grid = tab.screen().grid();
        let columns = tab.screen().columns();
        let text: String =
            (0..columns).map(|column| grid[Point::new(Line(line), Column(column))].c).collect();
        text.trim_end().to_owned()
    }

    fn take(tab: &mut Tab, front: bool) -> Took {
        tab.take(&mut [0u8; 4096], front)
    }

    #[test]
    fn what_a_program_writes_shows_on_the_screen() {
        let (mut tab, mut program) = tab(20, 4);
        program.write_all(b"one\r\n\x1b[1mtwo\x1b[0m").unwrap();
        let took = take(&mut tab, true);
        assert!(took.changed && !took.rang && !took.titled);
        assert_eq!((line_of(&tab, 0), line_of(&tab, 1)), ("one".into(), "two".into()));
        // Nothing new changes nothing.
        assert_eq!(take(&mut tab, true), Took::default());
        assert!(!tab.ended());
    }

    #[test]
    fn a_tab_that_stays_says_how_its_program_ended_and_takes_nothing_more() {
        // An exit status as waitpid(2) has it: the code above the signal.
        let exited = |code: i32| ExitStatus::from_raw(code << 8);
        let (mut tab, mut program) = tab(60, 6);
        tab.stay();
        program.write_all(b"ls\r\n\x1b[?1049hfull\x1b[31m").unwrap();
        drop(program);
        take(&mut tab, true);
        // Its terminal closes before its process is known to have ended.
        assert!(!tab.ended() && !tab.is_over() && tab.waited().is_none());
        assert!(tab.end(exited(3)) && tab.is_over() && !tab.ended());
        let text: Vec<_> = (0..4).map(|line| line_of(&tab, line)).collect();
        let said = "The program ended with exit status 3. Press a key to close.";
        assert_eq!(text, ["ls", "", said, ""]);
        assert!(!tab.rename(b"/users/ana") && tab.folder().is_none());
        assert!(tab.write(b"x").is_ok() && !tab.owes());
        let said = how_it_ended(ExitStatus::from_raw(9));
        assert_eq!(said, "The program was ended by signal 9. Press a key to close.");
        // Any other tab ends with its program, and says nothing.
        let (mut tab, _program) = tab_of(0, 60, 6);
        assert!(!tab.end(exited(0)) && tab.ended() && line_of(&tab, 1).is_empty());
    }

    #[test]
    fn the_screen_answers_a_program_that_asks() {
        let (mut tab, mut program) = tab(20, 4);
        // Where the cursor is, what the terminal's ground is, and how
        // large the text area is.
        program.write_all(b"ab\x1b[6n\x1b]11;?\x07\x1b[18t").unwrap();
        take(&mut tab, true);
        let mut answered = [0u8; 64];
        let count = program.read(&mut answered).unwrap();
        let answered = std::str::from_utf8(&answered[..count]).unwrap();
        assert_eq!(answered, "\x1b[1;3R\x1b]11;rgb:0b0b/1212/1d1d\x07\x1b[8;4;20t");
    }

    /// What the screen answers to what `program` writes to `tab`.
    fn answer(tab: &mut Tab, program: &mut UnixStream, asked: &str) -> String {
        program.write_all(asked.as_bytes()).unwrap();
        take(tab, true);
        let mut answered = [0u8; 256];
        let count = program.read(&mut answered).unwrap_or(0);
        String::from_utf8(answered[..count].to_vec()).unwrap()
    }

    #[test]
    fn an_answer_to_a_program_holds_fixed_words_and_numbers_and_no_text_of_a_program_s() {
        // A shell takes what it reads for keys, so an answer must not
        // be a way to hand it words (nukesh(1)). Each one starts with
        // Escape, which no line a person typed holds.
        let (mut tab, mut program) = tab(20, 4);
        program.set_nonblocking(true).unwrap();
        // A title and a color of the program's own, to be asked back.
        let set = "\x1b]2;rm -rf\x07\x1b]4;1;#102030\x07\x1b]10;#405060\x07\x1b[22t";
        assert_eq!(answer(&mut tab, &mut program, set), "");
        let answers = [
            ("\x1b[c", "\x1b[?6c"),
            ("\x1bZ", "\x1b[?6c"),
            ("\x1b[>c", "\x1b[>0;2501;1c"),
            ("\x1b[5n", "\x1b[0n"),
            ("ab\x1b[6n", "\x1b[1;3R"),
            ("\x1b[?2004$p", "\x1b[?2004;2$y"),
            ("\x1b[?4242$p", "\x1b[?4242;0$y"),
            ("\x1b[4$p", "\x1b[4;2$y"),
            ("\x1b[14t", "\x1b[4;84;160t"),
            ("\x1b[18t", "\x1b[8;4;20t"),
            ("\x1b]4;1;?\x07", "\x1b]4;1;rgb:1010/2020/3030\x07"),
            ("\x1b]10;?\x1b\\", "\x1b]10;rgb:4040/5050/6060\x1b\\"),
        ];
        for (asked, answered) in answers {
            assert_eq!(answer(&mut tab, &mut program, asked), answered, "{asked:?}");
        }
        // Nothing gives back a title, a setting, a name of the
        // terminal's or the clipboard.
        let silent = [
            "\x1b[20t",
            "\x1b[21t",
            "\x1b[23t\x1b[21t",
            "\x1b]2;?\x07",
            "\x1bP$qm\x1b\\",
            "\x1bP$qrm -rf\x1b\\",
            "\x1bP+q544e\x1b\\",
            "\x1b]52;c;?\x07",
            "\x1b]4;1;rm -rf\x07",
            "\x1b[?u",
            "\x1b[?4m",
            "\x1b_Ga=q\x1b\\",
            "\x05",
            "\x1b[>q",
        ];
        for asked in silent {
            assert_eq!(answer(&mut tab, &mut program, asked), "", "{asked:?}");
        }
    }

    #[test]
    fn a_title_and_a_bell_and_a_copy_are_told() {
        let (mut tab, mut program) = tab(20, 4);
        program.write_all(b"\x1b]2;make: all\x07\x07\x1b]52;c;aGk=\x07").unwrap();
        let took = take(&mut tab, true);
        assert!(took.titled && took.rang);
        assert_eq!(took.copied.as_deref(), Some("hi"));
        assert!(tab.rename(b""));
        assert_eq!(tab.name(), "make: all");
        // A program cannot read the clipboard.
        program.write_all(b"\x1b]52;c;?\x07").unwrap();
        take(&mut tab, true);
        program.set_nonblocking(true).unwrap();
        assert!(program.read(&mut [0u8; 8]).is_err());
    }

    #[test]
    fn a_tab_behind_is_marked_for_new_text_and_for_a_bell() {
        let (mut tab, mut program) = tab(20, 4);
        program.write_all(b"x").unwrap();
        take(&mut tab, true);
        assert_eq!(tab.mark(), Mark::None);
        program.write_all(b"y").unwrap();
        take(&mut tab, false);
        assert_eq!(tab.mark(), Mark::NewText);
        program.write_all(b"\x07").unwrap();
        take(&mut tab, false);
        assert_eq!(tab.mark(), Mark::Bell);
        // New text does not take a bell's mark away.
        program.write_all(b"z").unwrap();
        take(&mut tab, false);
        assert_eq!(tab.mark(), Mark::Bell);
        tab.seen();
        assert_eq!(tab.mark(), Mark::None);
    }

    #[test]
    fn what_a_program_does_not_take_is_owed_up_to_a_megabyte() {
        let (mut tab, mut program) = tab(20, 4);
        tab.write(b"ls\r").unwrap();
        let mut typed = [0u8; 8];
        assert_eq!(program.read(&mut typed).unwrap(), 3);
        assert!(!tab.owes());
        // More than the socket holds is owed, and more than a megabyte
        // is refused whole.
        let much = vec![b'x'; OWED_MOST];
        tab.write(&much).unwrap();
        assert!(tab.owes());
        let refused = tab.write(&much).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::StorageFull);
        // Once the program reads, the rest is written.
        let mut all = 0;
        let mut bytes = vec![0u8; 1 << 16];
        program.set_nonblocking(true).unwrap();
        while all < OWED_MOST {
            tab.write_owed();
            match program.read(&mut bytes) {
                Ok(count) => all += count,
                Err(error) => assert_eq!(error.kind(), io::ErrorKind::WouldBlock),
            }
        }
        assert!(!tab.owes());
    }

    #[test]
    fn a_program_that_closes_the_terminal_ends_the_tab() {
        let (mut tab, mut program) = tab(20, 4);
        program.write_all(b"bye").unwrap();
        drop(program);
        let took = take(&mut tab, true);
        assert!(took.changed && tab.ended());
        assert_eq!(line_of(&tab, 0), "bye");
        // Writing to it then is no error.
        tab.write(b"more").unwrap();
    }

    #[test]
    fn a_flood_is_read_a_megabyte_a_turn() {
        let (mut tab, program) = tab(20, 4);
        let writer = std::thread::spawn(move || {
            let mut program = program;
            program.write_all(&vec![b'x'; 3 * READ_MOST]).unwrap();
        });
        let mut turns = 0;
        let mut buffer = vec![0u8; 1 << 16];
        while !tab.ended() {
            // A turn reads no more than its share, and then the others
            // have theirs.
            let took = tab.take(&mut buffer, true);
            turns += usize::from(took.changed);
        }
        writer.join().unwrap();
        assert!(turns >= 3, "{turns} turns");
    }

    #[test]
    fn a_resize_keeps_the_text_and_reflows_it() {
        let (mut tab, mut program) = tab(10, 4);
        program.write_all(b"0123456789abcde").unwrap();
        take(&mut tab, true);
        assert_eq!((line_of(&tab, 0), line_of(&tab, 1)), ("0123456789".into(), "abcde".into()));
        tab.resize(Size { columns: 20, lines: 4, cell: (8, 21) });
        assert_eq!(line_of(&tab, 0), "0123456789abcde");
        assert_eq!((tab.size().columns, tab.screen().columns()), (20, 20));
    }

    #[test]
    fn a_synchronized_update_that_is_not_ended_ends_by_itself() {
        let (mut tab, mut program) = tab(20, 4);
        program.write_all(b"\x1b[?2026hheld").unwrap();
        take(&mut tab, true);
        assert_eq!(line_of(&tab, 0), "");
        let until = tab.held_until().unwrap();
        assert!(!tab.release_held(until - std::time::Duration::from_millis(1)));
        assert!(tab.release_held(until));
        assert_eq!(line_of(&tab, 0), "held");
        assert_eq!(tab.held_until(), None);
    }
}
