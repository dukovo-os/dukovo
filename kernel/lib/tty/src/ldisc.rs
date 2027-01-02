// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The line discipline: POSIX's general terminal interface, as Linux's
//! N_TTY behaves for the flags it supports.

use radix_abi::signal::{SIGINT, SIGQUIT, SIGTSTP};
use radix_abi::terminal::{
    ECHO, ECHOCTL, ECHOE, ECHOK, ECHOKE, ECHONL, ICANON, ICRNL, IEXTEN, IGNCR, INLCR, ISIG, ISTRIP,
    IUTF8, IXANY, IXON, NOFLSH, OCRNL, ONLCR, OPOST, Termios, VEOF, VEOL, VEOL2, VERASE, VINTR,
    VKILL, VLNEXT, VMIN, VQUIT, VREPRINT, VSTART, VSTOP, VSUSP, VTIME, VWERASE,
};

use crate::Ring;
use crate::line::{self, cflag};

/// The size of the C library's `struct termios`.
pub const TERMIOS_SIZE: usize = Termios::SIZE;

/// The size of Linux's kernel `struct termios`: the C library's up to its
/// 19th special character.
pub const LINUX_TERMIOS_SIZE: usize = radix_abi::terminal::LINUX_TERMIOS_SIZE as usize;

/// The size of Linux's kernel `struct termios2`: its `struct termios`, then
/// the input and output speed in bits per second.
pub const LINUX_TERMIOS2_SIZE: usize = radix_abi::terminal::LINUX_TERMIOS2_SIZE as usize;

/// Where the input speed is in a `struct termios2`.
const LINUX_ISPEED: usize = LINUX_TERMIOS_SIZE;

/// Where the output speed is in a `struct termios2`.
const LINUX_OSPEED: usize = LINUX_ISPEED + 4;

/// How many bytes of a `struct termios` a buffer of `size` bytes takes:
/// the whole record, or Linux's kernel record when it has room for that
/// and not the whole; `None` when it has room for neither.
pub fn termios_size(size: u64) -> Option<usize> {
    if size >= TERMIOS_SIZE as u64 {
        Some(TERMIOS_SIZE)
    } else if size >= LINUX_TERMIOS_SIZE as u64 {
        Some(LINUX_TERMIOS_SIZE)
    } else {
        None
    }
}

/// The value of a `c_cc` entry that is turned off (POSIX's
/// `_POSIX_VDISABLE`).
const DISABLED: u8 = 0;

/// The most complete lines canonical input holds before more are read.
pub const LINES: usize = 64;

/// A terminal's settings: the fields of `struct termios`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Input flags.
    pub iflag: u32,
    /// Output flags.
    pub oflag: u32,
    /// Control flags.
    pub cflag: u32,
    /// Local flags.
    pub lflag: u32,
    /// The special characters.
    pub cc: [u8; 32],
    /// The input speed: a code, or bits per second where the control flags
    /// say `BOTHER`.
    pub ispeed: u32,
    /// The output speed, in the same form.
    pub ospeed: u32,
}

/// Linux's B38400, the speed a terminal reports when it has none.
const B38400: u32 = 0o17;

impl Default for Settings {
    fn default() -> Settings {
        Settings::new()
    }
}

impl Settings {
    /// What a new terminal starts with: Linux's defaults, with UTF-8 input.
    pub const fn new() -> Settings {
        let mut cc = [DISABLED; 32];
        cc[VINTR as usize] = 0x03;
        cc[VQUIT as usize] = 0x1c;
        cc[VERASE as usize] = 0x7f;
        cc[VKILL as usize] = 0x15;
        cc[VEOF as usize] = 0x04;
        cc[VTIME as usize] = 0;
        cc[VMIN as usize] = 1;
        cc[VSTART as usize] = 0x11;
        cc[VSTOP as usize] = 0x13;
        cc[VSUSP as usize] = 0x1a;
        cc[VREPRINT as usize] = 0x12;
        cc[VWERASE as usize] = 0x17;
        cc[VLNEXT as usize] = 0x16;
        Settings {
            iflag: ICRNL | IXON | IUTF8,
            oflag: OPOST | ONLCR,
            // CS8 | CREAD | HUPCL, at 38400 baud.
            cflag: 0o60 | 0o200 | 0o2000 | B38400,
            lflag: ISIG | ICANON | ECHO | ECHOE | ECHOK | ECHOCTL | ECHOKE | IEXTEN,
            cc,
            ispeed: B38400,
            ospeed: B38400,
        }
    }

    /// A line that carries bytes as they are, as `cfmakeraw(3)` leaves
    /// one: no line editing, echo, signals or translation, a read
    /// returning as soon as a byte comes, with the control flags `cflag`
    /// and the speed they name.
    pub const fn raw(cflag: u32) -> Settings {
        let mut settings = Settings::new();
        settings.iflag = 0;
        settings.oflag = 0;
        settings.lflag = 0;
        settings.cflag = cflag;
        settings.ispeed = cflag & cflag::CBAUD;
        settings.ospeed = cflag & cflag::CBAUD;
        settings
    }

    /// The settings as the C library's `struct termios`.
    pub fn to_bytes(&self) -> [u8; TERMIOS_SIZE] {
        let mut out = [0u8; TERMIOS_SIZE];
        let mut put = |at: usize, value: u32| out[at..at + 4].copy_from_slice(&value.to_le_bytes());
        put(Termios::OFFSET_IFLAG, self.iflag);
        put(Termios::OFFSET_OFLAG, self.oflag);
        put(Termios::OFFSET_CFLAG, self.cflag);
        put(Termios::OFFSET_LFLAG, self.lflag);
        put(Termios::OFFSET_ISPEED, self.ispeed);
        put(Termios::OFFSET_OSPEED, self.ospeed);
        out[Termios::OFFSET_CC..Termios::OFFSET_CC + 32].copy_from_slice(&self.cc);
        out
    }

    /// These settings with the ones `bytes` holds, which are a whole
    /// `struct termios` or the first [`LINUX_TERMIOS_SIZE`] of one, as
    /// [`termios_size`] gives them. From Linux's kernel record, the special
    /// characters past its 19 stay, and the speeds become those the control
    /// flags name or stay where they say `BOTHER`, as Linux's `TCSETS` takes
    /// them.
    pub fn with(&self, bytes: &[u8]) -> Settings {
        let mut whole = self.to_bytes();
        let given = bytes.len().min(TERMIOS_SIZE);
        whole[..given].copy_from_slice(&bytes[..given]);
        let mut settings = Settings::from_bytes(&whole);
        if given < TERMIOS_SIZE {
            settings.set_rates(self.input_rate(), self.output_rate());
        }
        settings
    }

    /// The settings as Linux's kernel `struct termios2`, as its `TCGETS2`
    /// gives them.
    pub fn to_linux(&self) -> [u8; LINUX_TERMIOS2_SIZE] {
        let mut out = [0u8; LINUX_TERMIOS2_SIZE];
        out[..LINUX_TERMIOS_SIZE].copy_from_slice(&self.to_bytes()[..LINUX_TERMIOS_SIZE]);
        out[LINUX_ISPEED..LINUX_OSPEED].copy_from_slice(&self.input_rate().to_le_bytes());
        out[LINUX_OSPEED..].copy_from_slice(&self.output_rate().to_le_bytes());
        out
    }

    /// These settings with the ones a `struct termios2` holds, as Linux's
    /// `TCSETS2` takes them: as [`Settings::with`] takes its start, and a
    /// speed for which the control flags say `BOTHER` is the record's.
    pub fn with_linux(&self, bytes: &[u8; LINUX_TERMIOS2_SIZE]) -> Settings {
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let mut settings = self.with(&bytes[..LINUX_TERMIOS_SIZE]);
        settings.set_rates(word(LINUX_ISPEED), word(LINUX_OSPEED));
        settings
    }

    /// The output speed in bits per second.
    fn output_rate(&self) -> u32 {
        line::rate(self.cflag & cflag::CBAUD, self.ospeed)
    }

    /// The input speed in bits per second: the output's where the control
    /// flags give the input none of its own.
    fn input_rate(&self) -> u32 {
        match self.input_code() {
            0 => self.output_rate(),
            code => line::rate(code, self.ispeed),
        }
    }

    /// The input speed's code in the control flags, 0 for the output's.
    fn input_code(&self) -> u32 {
        (self.cflag >> cflag::IBSHIFT) & cflag::CBAUD
    }

    /// Makes the speeds what the control flags name, and where those say
    /// `BOTHER`, `input` and `output` bits per second.
    fn set_rates(&mut self, input: u32, output: u32) {
        let speed = |code: u32, rate: u32| if code == cflag::BOTHER { rate } else { code };
        self.ospeed = speed(self.cflag & cflag::CBAUD, output);
        self.ispeed = match self.input_code() {
            0 => self.ospeed,
            code => speed(code, input),
        };
    }

    /// The settings a `struct termios` holds.
    pub fn from_bytes(bytes: &[u8; TERMIOS_SIZE]) -> Settings {
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let mut cc = [0u8; 32];
        cc.copy_from_slice(&bytes[Termios::OFFSET_CC..Termios::OFFSET_CC + 32]);
        Settings {
            iflag: word(Termios::OFFSET_IFLAG),
            oflag: word(Termios::OFFSET_OFLAG),
            cflag: word(Termios::OFFSET_CFLAG),
            lflag: word(Termios::OFFSET_LFLAG),
            cc,
            ispeed: word(Termios::OFFSET_ISPEED),
            ospeed: word(Termios::OFFSET_OSPEED),
        }
    }

    fn local(&self, flag: u32) -> bool {
        self.lflag & flag != 0
    }

    fn input(&self, flag: u32) -> bool {
        self.iflag & flag != 0
    }

    /// Whether `byte` is the special character at index `index`, and that
    /// one is on.
    fn is(&self, byte: u8, index: u32) -> bool {
        let special = self.cc[index as usize];
        special != DISABLED && byte == special
    }

    /// Whether input is edited a line at a time.
    pub fn canonical(&self) -> bool {
        self.local(ICANON)
    }

    /// The non-canonical read minimum and timeout (tenths of a second).
    pub fn min_time(&self) -> (u8, u8) {
        (self.cc[VMIN as usize], self.cc[VTIME as usize])
    }
}

/// What [`Ldisc::receive`] did with a byte typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Received {
    /// It was taken: into the input, or acted on (flow, editing).
    Taken,
    /// It was a signal character, taken: the foreground process group
    /// gets this signal.
    Signal(u32),
    /// It was typed past a line that fills the input with no complete
    /// line before it, which nothing could read: dropped, as on Linux.
    Dropped,
    /// It needs room the input lacks until a reader takes some, and was
    /// not taken: it is to be typed again then. (IXANY's restart of
    /// output stands.)
    Full,
}

/// One terminal's line discipline.
pub struct Ldisc<B> {
    /// The settings.
    pub settings: Settings,
    /// Input: complete lines, then (canonical) the line being edited.
    input: Ring<B>,
    /// The lengths of the complete lines, oldest first, from `lines_head`;
    /// in canonical mode only.
    lines: [u16; LINES],
    lines_head: usize,
    lines_count: usize,
    /// The bytes of the complete lines.
    complete: usize,
    /// The next byte is taken as it is (after LNEXT).
    literal: bool,
    /// The cursor's column on the screen, as far as the output shows it.
    column: usize,
    /// The column the line being edited started at.
    edit_column: usize,
    /// Output is stopped (IXON's STOP character).
    pub output_stopped: bool,
}

/// The furthest column a restored line discipline takes, as Linux keeps
/// the column in an unsigned int. Output and erasing add to the column a
/// few at a time, so from any column up to this no count overflows; a
/// line of text longer than 65535 columns is real, and is kept.
pub const COLUMN_MAX: usize = u32::MAX as usize;

/// What a checkpoint keeps of a line discipline besides its settings and
/// its input's bytes ([`Ldisc::saved`], [`Ldisc::restore`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    /// The bytes of the complete lines, at the front of the input.
    pub complete: usize,
    /// Whether the next byte is taken as it is (after LNEXT).
    pub literal: bool,
    /// The cursor's column.
    pub column: usize,
    /// The column the line being edited started at.
    pub edit_column: usize,
    /// Whether output is stopped.
    pub output_stopped: bool,
    /// The lengths of the complete lines, oldest first, in canonical mode.
    pub lines: [u16; LINES],
    /// How many of `lines` there are.
    pub line_count: usize,
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> Ldisc<B> {
    /// A line discipline with the default settings, whose input goes in
    /// `buf` (4 KiB is Linux's).
    ///
    /// # Panics
    ///
    /// If `buf` is 64 KiB or longer.
    pub fn new(buf: B) -> Ldisc<B> {
        // A line can fill the buffer, and its length is kept in `lines`.
        assert!(buf.as_ref().len() <= usize::from(u16::MAX), "line discipline buffer too big");
        Ldisc {
            settings: Settings::new(),
            input: Ring::new(buf),
            lines: [0; LINES],
            lines_head: 0,
            lines_count: 0,
            complete: 0,
            literal: false,
            column: 0,
            edit_column: 0,
            output_stopped: false,
        }
    }

    /// Changes the settings. Leaving canonical mode makes what was typed
    /// readable as it is; entering it makes it a complete line, readable
    /// at once, as Linux does. Either way a pending LNEXT is forgotten.
    pub fn set(&mut self, settings: Settings) {
        let was = self.settings.canonical();
        self.settings = settings;
        if was != settings.canonical() {
            self.lines_head = 0;
            self.lines_count = 0;
            if settings.canonical() && !self.input.is_empty() {
                // The input holds no more than a line's length (u16).
                self.lines[0] = self.input.len() as u16;
                self.lines_count = 1;
            }
            self.complete = self.input.len();
            self.literal = false;
            self.edit_column = self.column;
        }
        if settings.iflag & IXON == 0 {
            self.output_stopped = false;
        }
    }

    /// What a checkpoint keeps of it besides its settings and its input's
    /// bytes, which [`Ldisc::input`] shows.
    pub fn saved(&self) -> Saved {
        let mut lines = [0u16; LINES];
        for (at, len) in lines.iter_mut().take(self.lines_count).enumerate() {
            *len = self.lines[(self.lines_head + at) % LINES];
        }
        Saved {
            complete: self.complete,
            literal: self.literal,
            column: self.column,
            edit_column: self.edit_column,
            output_stopped: self.output_stopped,
            lines,
            line_count: self.lines_count,
        }
    }

    /// Its input, oldest first, without taking it.
    pub fn input(&self) -> &Ring<B> {
        &self.input
    }

    /// Makes it hold `input`, typed and not read, as `saved` says it was
    /// edited, keeping its settings: what a restore gives a new terminal.
    /// `false`, and nothing changed, if they do not fit together: more
    /// input than it holds, complete lines that are not the input's first
    /// bytes, or, in canonical mode, whose lengths do not add up to them,
    /// or a column past [`COLUMN_MAX`]. The column may be left of where the
    /// line being edited started: a program's `\r` moves it there.
    pub fn restore(&mut self, saved: &Saved, input: &[u8]) -> bool {
        let lines = saved.lines.get(..saved.line_count).unwrap_or_default();
        let sum: usize = lines.iter().map(|&len| usize::from(len)).sum();
        let fits = input.len() <= self.input.capacity()
            && saved.complete <= input.len()
            && saved.line_count <= LINES
            && saved.column <= COLUMN_MAX
            && saved.edit_column <= COLUMN_MAX
            && if self.settings.canonical() { sum == saved.complete } else { lines.is_empty() };
        if !fits {
            return false;
        }
        self.input.clear();
        self.input.push(input);
        self.lines = saved.lines;
        self.lines_head = 0;
        self.lines_count = saved.line_count;
        self.complete = saved.complete;
        self.literal = saved.literal;
        self.column = saved.column;
        self.edit_column = saved.edit_column;
        self.output_stopped = saved.output_stopped;
        true
    }

    /// Drops the input not read yet.
    pub fn flush_input(&mut self) {
        self.input.clear();
        self.lines_count = 0;
        self.lines_head = 0;
        self.complete = 0;
        self.literal = false;
    }

    /// The bytes of the line being edited.
    fn editing(&self) -> usize {
        self.input.len() - self.complete
    }

    /// How many bytes a read could take now: in canonical mode the first
    /// complete line's (which may be 0, for an end of file), otherwise all
    /// of them. `None` in canonical mode when no line is complete.
    pub fn readable(&self) -> Option<usize> {
        if !self.settings.canonical() {
            return Some(self.input.len());
        }
        (self.lines_count > 0).then(|| usize::from(self.lines[self.lines_head]))
    }

    /// How many bytes are waiting to be read, as FIONREAD counts them.
    pub fn pending(&self) -> usize {
        if self.settings.canonical() { self.complete } else { self.input.len() }
    }

    /// Whether `poll` finds the terminal readable, as Linux's
    /// `input_available_p` decides: in canonical mode when a line is
    /// complete; otherwise when VMIN bytes wait if VMIN is set and VTIME
    /// is not, and a byte otherwise.
    pub fn ready(&self) -> bool {
        match self.readable() {
            None => false,
            Some(_) if self.settings.canonical() => true,
            Some(n) => {
                let (min, time) = self.settings.min_time();
                n >= if min > 0 && time == 0 { usize::from(min) } else { 1 }
            }
        }
    }

    /// Whether a byte typed now would be taken (or dropped), not left
    /// [`Received::Full`]: in canonical mode there is room for it and its
    /// line's end and a line slot, or no complete line a reader could
    /// take to make room; otherwise there is room for it.
    pub fn has_room(&self) -> bool {
        if !self.settings.canonical() {
            return self.input.free() > 0;
        }
        self.lines_count == 0 || (self.lines_count < LINES && self.input.free() > 1)
    }

    /// Takes up to `max` bytes of input through `sink` (as
    /// [`Ring::read_with`]): in canonical mode at most the first complete
    /// line, and an end of file as a read of 0.
    pub fn read_with<E>(
        &mut self,
        max: usize,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<usize, E> {
        if !self.settings.canonical() {
            let n = self.input.read_with(max, sink)?;
            self.complete = self.complete.saturating_sub(n).min(self.input.len());
            return Ok(n);
        }
        let Some(line) = self.readable() else { return Ok(0) };
        let n = self.input.read_with(max.min(line), sink)?;
        self.complete -= n;
        let left = line - n;
        if left == 0 {
            self.lines_head = (self.lines_head + 1) % LINES;
            self.lines_count -= 1;
        } else {
            self.lines[self.lines_head] = left as u16;
        }
        Ok(n)
    }

    /// Completes the line being edited.
    fn end_line(&mut self) {
        let len = self.editing();
        let at = (self.lines_head + self.lines_count) % LINES;
        self.lines[at] = len as u16;
        self.lines_count += 1;
        self.complete += len;
        self.edit_column = self.column;
    }

    /// Takes a byte typed at the terminal, if there is room for it:
    /// echoes through `echo` (already processed for output), and says
    /// what it did ([`Received`]). Signal, flow and editing characters
    /// need no room, so they reach a terminal whose input is full.
    pub fn receive(&mut self, byte: u8, echo: &mut dyn FnMut(&[u8])) -> Received {
        let s = self.settings;
        let mut byte = byte;
        if s.input(ISTRIP) {
            byte &= 0x7f;
        }
        let literal = core::mem::take(&mut self.literal);
        if !literal {
            if s.input(IXON) {
                if s.is(byte, VSTOP) {
                    self.output_stopped = true;
                    return Received::Taken;
                }
                if s.is(byte, VSTART) {
                    self.output_stopped = false;
                    return Received::Taken;
                }
                if s.input(IXANY) {
                    self.output_stopped = false;
                }
            }
            if s.local(ISIG) {
                let signal = if s.is(byte, VINTR) {
                    Some(SIGINT)
                } else if s.is(byte, VQUIT) {
                    Some(SIGQUIT)
                } else if s.is(byte, VSUSP) {
                    Some(SIGTSTP)
                } else {
                    None
                };
                if let Some(signal) = signal {
                    if !s.local(NOFLSH) {
                        self.flush_input();
                    }
                    if s.local(ECHO) {
                        self.echo_char(byte, echo);
                    }
                    return Received::Signal(signal);
                }
            }
            if byte == b'\r' {
                if s.input(IGNCR) {
                    return Received::Taken;
                }
                if s.input(ICRNL) {
                    byte = b'\n';
                }
            } else if byte == b'\n' && s.input(INLCR) {
                byte = b'\r';
            }
        }
        if !s.canonical() {
            if !self.input.push_byte(byte) {
                self.literal = literal;
                return Received::Full;
            }
            self.complete = self.input.len();
            if s.local(ECHO) || (byte == b'\n' && s.local(ECHONL)) {
                self.echo_char(byte, echo);
            }
            return Received::Taken;
        }
        if !literal {
            if s.is(byte, VERASE) {
                self.erase(false, echo);
                return Received::Taken;
            }
            if s.local(IEXTEN) && s.is(byte, VWERASE) {
                self.erase(true, echo);
                return Received::Taken;
            }
            if s.is(byte, VKILL) {
                self.kill(echo);
                return Received::Taken;
            }
            if s.local(IEXTEN) && s.is(byte, VLNEXT) {
                self.literal = true;
                if s.local(ECHO) && s.local(ECHOCTL) {
                    self.output_echo(b"^\x08", echo);
                }
                return Received::Taken;
            }
            if s.local(IEXTEN) && s.is(byte, VREPRINT) {
                self.reprint(byte, echo);
                return Received::Taken;
            }
            if s.is(byte, VEOF) {
                if self.lines_count == LINES {
                    return Received::Full;
                }
                self.end_line();
                return Received::Taken;
            }
        }
        let ends = byte == b'\n' || (!literal && (s.is(byte, VEOL) || s.is(byte, VEOL2)));
        // A line keeps room for its end, so that a full line can still be
        // finished. Past that, or with every line slot used, the byte waits
        // for a reader to take a line; with no line to take, nothing could
        // make room, and it is dropped.
        let room = self.input.free();
        if self.lines_count == LINES || room == 0 || (!ends && room == 1) {
            if self.lines_count == 0 {
                return Received::Dropped;
            }
            self.literal = literal;
            return Received::Full;
        }
        self.input.push_byte(byte);
        if s.local(ECHO) || (byte == b'\n' && s.local(ECHONL)) {
            self.echo_char(byte, echo);
        }
        if ends {
            self.end_line();
        }
        Received::Taken
    }

    /// Echoes `byte` as typed: a control character as `^X` with ECHOCTL.
    fn echo_char(&mut self, byte: u8, echo: &mut dyn FnMut(&[u8])) {
        if self.settings.local(ECHOCTL) && is_control(byte) {
            self.output_echo(&[b'^', byte ^ 0x40], echo);
        } else {
            self.output_echo(&[byte], echo);
        }
    }

    /// Echoes `bytes` through output processing.
    fn output_echo(&mut self, bytes: &[u8], echo: &mut dyn FnMut(&[u8])) {
        let mut done = 0;
        while done < bytes.len() {
            done += self.output(&bytes[done..], usize::MAX, echo);
        }
    }

    /// The width on screen of the line being edited, from its start
    /// column, without its last `drop` bytes.
    fn width_without(&self, drop: usize) -> usize {
        let mut column = self.edit_column;
        let start = self.complete;
        let end = self.input.len() - drop;
        for i in start..end {
            let byte = self.input.get(i).unwrap_or(0);
            column = match byte {
                b'\t' => (column | 7) + 1,
                _ if is_control(byte) && self.settings.local(ECHOCTL) => column + 2,
                _ if is_control(byte) => column,
                0x80..=0xbf if self.settings.input(IUTF8) => column,
                _ => column + 1,
            };
        }
        column
    }

    /// Erases the last character (or with `word`, the last word and the
    /// blanks after it) of the line being edited.
    fn erase(&mut self, word: bool, echo: &mut dyn FnMut(&[u8])) {
        let mut seen_word = false;
        while self.editing() > 0 {
            let last = self.input.get(self.input.len() - 1).unwrap_or(0);
            if word {
                let blank = last == b' ' || last == b'\t';
                if blank && seen_word {
                    break;
                }
                seen_word |= !blank;
            }
            // A UTF-8 character goes whole.
            let mut take = 1;
            if self.settings.input(IUTF8) && last & 0xc0 == 0x80 {
                while take < self.editing()
                    && self.input.get(self.input.len() - 1 - take).is_some_and(|b| b & 0xc0 == 0x80)
                {
                    take += 1;
                }
                if take < self.editing() {
                    take += 1;
                }
            }
            let before = self.width_without(0);
            let after = self.width_without(take);
            for _ in 0..take {
                self.input.pop_back();
            }
            if self.settings.local(ECHO) && self.settings.local(ECHOE) {
                for _ in 0..before.saturating_sub(after) {
                    if last == b'\t' {
                        self.output_echo(b"\x08", echo);
                    } else {
                        self.output_echo(b"\x08 \x08", echo);
                    }
                }
            } else if self.settings.local(ECHO) {
                let erase = self.settings.cc[VERASE as usize];
                self.echo_char(erase, echo);
            }
            if !word {
                break;
            }
        }
    }

    /// Erases the line being edited.
    fn kill(&mut self, echo: &mut dyn FnMut(&[u8])) {
        let s = self.settings;
        if s.local(ECHO) && s.local(ECHOK) && s.local(ECHOKE) && s.local(ECHOE) {
            while self.editing() > 0 {
                self.erase(false, echo);
            }
            return;
        }
        while self.editing() > 0 {
            self.input.pop_back();
        }
        if s.local(ECHO) {
            let kill = s.cc[VKILL as usize];
            self.echo_char(kill, echo);
            if s.local(ECHOK) {
                self.output_echo(b"\n", echo);
            }
        }
        self.edit_column = self.column;
    }

    /// Echoes the REPRINT character, a new line and the line being edited.
    fn reprint(&mut self, byte: u8, echo: &mut dyn FnMut(&[u8])) {
        if !self.settings.local(ECHO) {
            return;
        }
        self.echo_char(byte, echo);
        self.output_echo(b"\n", echo);
        self.edit_column = self.column;
        for i in self.complete..self.input.len() {
            let byte = self.input.get(i).unwrap_or(0);
            self.echo_char(byte, echo);
        }
    }

    /// Processes what a program writes for the screen (OPOST: NL to CR NL
    /// with ONLCR, CR to NL with OCRNL), giving `emit` the result in runs,
    /// at most `room` bytes of it. Returns how many bytes of `data` it
    /// took: fewer when `room` ran out.
    pub fn output(&mut self, data: &[u8], room: usize, emit: &mut dyn FnMut(&[u8])) -> usize {
        let post = self.settings.oflag & OPOST != 0;
        let onlcr = post && self.settings.oflag & ONLCR != 0;
        let ocrnl = post && self.settings.oflag & OCRNL != 0;
        let mut taken = 0;
        let mut left = room;
        let mut run_start = 0;
        while taken < data.len() {
            let byte = data[taken];
            let special = (onlcr && byte == b'\n') || (ocrnl && byte == b'\r');
            if special {
                let need = if byte == b'\n' { 2 } else { 1 };
                // The plain run before it, then it.
                if taken > run_start {
                    emit(&data[run_start..taken]);
                }
                if left < need {
                    return taken;
                }
                emit(if byte == b'\n' { b"\r\n" } else { b"\n" });
                left -= need;
                self.column = 0;
                taken += 1;
                run_start = taken;
                continue;
            }
            if left == 0 {
                break;
            }
            self.column = match byte {
                b'\r' | b'\n' => 0,
                b'\t' => (self.column | 7) + 1,
                0x08 => self.column.saturating_sub(1),
                _ if is_control(byte) => self.column,
                0x80..=0xbf => self.column,
                _ => self.column + 1,
            };
            left -= 1;
            taken += 1;
        }
        if taken > run_start {
            emit(&data[run_start..taken]);
        }
        taken
    }
}

/// Whether `byte` is a control character echoed as `^X`: below space or
/// DEL, but for tab and NL.
fn is_control(byte: u8) -> bool {
    (byte < 0x20 && byte != b'\t' && byte != b'\n') || byte == 0x7f
}
