// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `klog`, the kernel log.
//!
//! Every kernel message goes through [`log`] (usually through the [`error!`],
//! [`warn!`], [`info!`] and [`debug!`] macros). A message is stored in a
//! ring of records and written to every registered console ([`Sink`]): the
//! serial port, the screen and the crash log. The first ring is a static,
//! so logging works from the first instruction of Rust code, before any
//! console exists; once the heap is up, the kernel moves the log to a
//! larger ring sized to the machine ([`grow`]). The first quarter of the
//! ring keeps the start of the boot for good, and the rest the newest
//! records (ADR 1160). A console registered later can replay what it
//! missed.
//!
//! The architecture registers a [`Platform`] early, which supplies
//! timestamps, the current CPU and interrupt masking. Until then messages
//! carry time 0 and CPU 0.
//!
//! Also here: [`trace`] points, a lock-free event recorder cheap enough for
//! interrupt handlers, [`Limit`], for a source that could write without end,
//! and [`crashlog`], the format of the log kept in memory across a warm
//! reboot.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod crashlog;
mod limit;
mod text;
pub mod trace;

pub use limit::Limit;
pub use text::TextBuf;

use core::fmt::{self, Write};
use core::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use radix_sync::{Once, SpinLock, in_panic_mode};

/// How important a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    /// Something failed.
    Error = 0,
    /// Something is wrong but the kernel carries on.
    Warn = 1,
    /// Normal progress.
    Info = 2,
    /// Detail for developers.
    Debug = 3,
}

impl Level {
    /// Parses `error`, `warn`, `info` or `debug`.
    pub fn parse(name: &str) -> Option<Level> {
        match name {
            "error" => Some(Level::Error),
            "warn" => Some(Level::Warn),
            "info" => Some(Level::Info),
            "debug" => Some(Level::Debug),
            _ => None,
        }
    }

    /// Lower-case name.
    pub fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }

    fn from_u8(value: u8) -> Level {
        match value {
            0 => Level::Error,
            1 => Level::Warn,
            2 => Level::Info,
            _ => Level::Debug,
        }
    }
}

/// How a console should present a piece of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Ordinary text.
    Plain,
    /// An error message.
    Error,
    /// A warning.
    Warning,
    /// Developer detail, shown dimmed.
    Debug,
    /// A heading or anything that must stand out.
    Emphasis,
    /// The title bar of the panic report: light text on a red band.
    Banner,
}

impl From<Level> for Style {
    fn from(level: Level) -> Style {
        match level {
            Level::Error => Style::Error,
            Level::Warn => Style::Warning,
            Level::Info => Style::Plain,
            Level::Debug => Style::Debug,
        }
    }
}

/// Services the kernel log needs from the architecture.
pub trait Platform: Sync {
    /// Nanoseconds since boot, or 0 before the clock is calibrated.
    fn now_ns(&self) -> u64;
    /// Index of the current CPU.
    fn cpu(&self) -> usize;
    /// Masks interrupts and returns whether they were enabled.
    fn disable_interrupts(&self) -> bool;
    /// Restores the state returned by `disable_interrupts`.
    fn restore_interrupts(&self, were_enabled: bool);
}

/// A console the log writes to.
pub trait Sink: Sync {
    /// Writes `text`, which ends with a newline and may hold several lines.
    fn write(&self, text: &str, style: Style);

    /// Whether the sink takes messages below the console level too. The
    /// crash log does; screens and serial ports do not.
    fn wants_all_levels(&self) -> bool {
        false
    }
}

/// Number of records the ring keeps until the kernel gives it a larger
/// one ([`grow`]): the start of any boot, before the heap is there.
pub const EARLY_RECORDS: usize = 512;
/// Most records a console that comes up late is given again: what the
/// ring held before it was grown, and more than a screen shows.
const REPLAYED: u64 = 512;
/// Longest message text kept per record, in bytes.
pub const RECORD_TEXT: usize = 200;
/// Most consoles at once.
const MAX_SINKS: usize = 8;

/// One message in the ring.
#[derive(Clone, Copy)]
pub struct Record {
    /// Position in the sequence of all messages since boot.
    pub seq: u64,
    /// Time the message was logged.
    pub time_ns: u64,
    /// Its level.
    pub level: Level,
    /// CPU that logged it.
    pub cpu: u16,
    /// The number of the process whose program wrote it, through the
    /// kernel log capability or _/devices/kmsg_; 0 for the kernel's own.
    pub process: u32,
    /// The number of the user that process acted for (ADR 0214); 0 for
    /// the kernel's own.
    pub user: u32,
    /// Its syslog(3) facility (see [`Origin`]).
    pub facility: u8,
    len: u8,
    text: [u8; RECORD_TEXT],
}

impl Record {
    /// A record that holds nothing, to fill a ring with before it is
    /// given to [`grow`].
    pub const EMPTY: Record = Record {
        seq: 0,
        time_ns: 0,
        level: Level::Info,
        cpu: 0,
        process: 0,
        user: 0,
        facility: KERN,
        len: 0,
        text: [0; RECORD_TEXT],
    };

    /// The message text (one line).
    pub fn text(&self) -> &str {
        let bytes = &self.text[..usize::from(self.len)];
        // The text was copied from a `&str` and cut at a character boundary.
        core::str::from_utf8(bytes).unwrap_or("<invalid>")
    }

    /// Formats the record as a console line, without the newline.
    pub fn format(&self, out: &mut impl Write) -> fmt::Result {
        write_prefix(out, self.time_ns, usize::from(self.cpu))?;
        out.write_str(self.text())
    }
}

impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Record")
            .field("seq", &self.seq)
            .field("time_ns", &self.time_ns)
            .field("level", &self.level)
            .field("cpu", &self.cpu)
            .field("process", &self.process)
            .field("user", &self.user)
            .field("facility", &self.facility)
            .field("text", &self.text())
            .finish_non_exhaustive()
    }
}

struct State {
    /// The ring until the kernel gives a larger one.
    early: [Record; EARLY_RECORDS],
    /// The larger ring, once given ([`grow`]).
    grown: Option<&'static mut [Record]>,
    next_seq: u64,
    sinks: [Option<&'static dyn Sink>; MAX_SINKS],
}

impl State {
    /// The log at boot: no records, no sinks, and the ring in the state,
    /// for the static's initializer and the tests' logs on the heap: made
    /// anywhere else, it is far too large for a kernel stack frame.
    #[expect(clippy::large_stack_arrays, reason = "a static's initializer holds it")]
    const EMPTY: State = State {
        early: [Record::EMPTY; EARLY_RECORDS],
        grown: None,
        next_seq: 0,
        sinks: [None; MAX_SINKS],
    };

    fn ring(&self) -> &[Record] {
        self.grown.as_deref().unwrap_or(&self.early)
    }

    fn ring_mut(&mut self) -> &mut [Record] {
        match &mut self.grown {
            Some(ring) => ring,
            None => &mut self.early,
        }
    }

    /// Record `seq`, if the ring still holds it.
    fn kept(&self, seq: u64) -> Option<&Record> {
        let ring = self.ring();
        let record = &ring[slot(seq, ring.len())];
        (record.seq == seq && seq < self.next_seq).then_some(record)
    }

    /// The first record the ring still holds from `seq` on, or the next to
    /// come. Past the boot's first records it is `seq` itself or the oldest
    /// of the rest; only a record lost before the ring was grown is passed
    /// over one by one.
    fn first_kept_from(&self, seq: u64) -> u64 {
        let len = self.ring().len() as u64;
        let head = len / 4;
        let reused_from = self.next_seq.saturating_sub(len - head).max(head);
        let from = if seq < head { seq } else { seq.max(reused_from) };
        (from..self.next_seq).find(|&seq| self.kept(seq).is_some()).unwrap_or(self.next_seq)
    }

    /// Takes the next sequence number and gives its record, which holds an
    /// older one or nothing until the caller fills it in.
    fn next_record(&mut self) -> &mut Record {
        let seq = self.next_seq;
        self.next_seq += 1;
        let ring = self.ring_mut();
        let len = ring.len();
        let record = &mut ring[slot(seq, len)];
        record.seq = seq;
        record
    }

    /// See [`grow`].
    fn grow(&mut self, ring: &'static mut [Record]) {
        if ring.len() <= self.ring().len() {
            return;
        }
        let len = ring.len();
        let mut seq = self.first_kept_from(0);
        while let Some(record) = self.kept(seq) {
            ring[slot(seq, len)] = *record;
            seq = self.first_kept_from(seq + 1);
        }
        self.grown = Some(ring);
    }
}

/// The place of record `seq` in a ring of `len` records. The first quarter
/// keeps the first records of the boot for good, so that the log always
/// tells how the machine started, however much the programs have logged
/// since: they log into the same ring. The rest is reused, oldest first.
fn slot(seq: u64, len: usize) -> usize {
    let head = len as u64 / 4;
    let at = if seq < head { seq } else { head + (seq - head) % (len as u64 - head) };
    at as usize
}

static STATE: SpinLock<State> = SpinLock::new(State::EMPTY);

static PLATFORM: Once<&'static dyn Platform> = Once::new();
static CONSOLE_LEVEL: AtomicU8 = AtomicU8::new(Level::Info as u8);

/// The sequence number the next record will have, as the locked state
/// has it, for [`next_seq`].
static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

/// Registers the architecture's services. Only the first call counts.
pub fn set_platform(platform: &'static dyn Platform) {
    let _ = PLATFORM.set(platform);
}

/// Nanoseconds since boot, from the registered platform.
pub fn now_ns() -> u64 {
    PLATFORM.get().map_or(0, |p| p.now_ns())
}

/// The current CPU, from the registered platform.
pub fn current_cpu() -> usize {
    PLATFORM.get().map_or(0, |p| p.cpu())
}

/// Sets the lowest level written to consoles. Every level is kept in the
/// ring regardless.
pub fn set_console_level(level: Level) {
    CONSOLE_LEVEL.store(level as u8, Ordering::Relaxed);
}

/// The lowest level written to consoles.
pub fn console_level() -> Level {
    Level::from_u8(CONSOLE_LEVEL.load(Ordering::Relaxed))
}

/// Runs `f` with interrupts masked and the log locked.
///
/// A caller whose interrupts are on waits for the lock with them on. The
/// holder may be writing a line to a serial port at 115,200 baud, and when
/// many CPUs log at once (each thread of an exiting process says where it
/// stopped) the last in line waits for every line before its own: with
/// interrupts masked meanwhile, it would not answer what other CPUs ask of
/// it, and a TLB shootdown gives up after 2 seconds and panics. A caller
/// whose interrupts are already masked, or a panic, waits as
/// [`SpinLock::lock`] does.
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let platform = PLATFORM.get();
    loop {
        let were_enabled = platform.is_some_and(|p| p.disable_interrupts());
        let state =
            if were_enabled && !in_panic_mode() { STATE.try_lock() } else { Some(STATE.lock()) };
        if let Some(mut state) = state {
            let result = f(&mut state);
            drop(state);
            if let Some(p) = platform {
                p.restore_interrupts(were_enabled);
            }
            return result;
        }
        if let Some(p) = platform {
            p.restore_interrupts(were_enabled);
        }
        while STATE.is_locked() && !in_panic_mode() {
            core::hint::spin_loop();
        }
    }
}

/// Adds a console. With `replay`, the messages already in the ring are
/// written to it first, so a screen that comes up late still shows the
/// whole boot.
pub fn add_sink(sink: &'static dyn Sink, replay: bool) -> bool {
    with_state(|state| {
        let Some(slot) = state.sinks.iter_mut().find(|slot| slot.is_none()) else {
            return false;
        };
        *slot = Some(sink);
        if replay {
            write_ring(state, sink);
        }
        true
    })
}

/// Writes the last [`REPLAYED`] messages in the ring to `sink`, oldest
/// first, those it takes at the console level. The log stays locked while
/// they are written, so a slow console gets no more than a screen's worth.
fn write_ring(state: &State, sink: &dyn Sink) {
    let level = console_level();
    let first = state.next_seq.saturating_sub(REPLAYED);
    for record in (first..state.next_seq).filter_map(|seq| state.kept(seq)) {
        if record.level <= level || sink.wants_all_levels() {
            let mut line = TextBuf::<{ RECORD_TEXT + 40 }>::new();
            let _ = record.format(&mut line);
            line.push_str("\n");
            sink.write(line.as_str(), record.level.into());
        }
    }
}

/// Runs `before`, and then writes the messages in the ring to `sink` as
/// [`add_sink`] does for a console that comes up late: for a console
/// that starts again with nothing on it, such as a screen whose size
/// changed. The log is locked from before `before` runs until the last
/// message is written, so nothing is logged in between, and `before`
/// logs nothing itself.
pub fn replay(sink: &dyn Sink, before: impl FnOnce()) {
    with_state(|state| {
        before();
        write_ring(state, sink);
    });
}

/// The kernel's facility, of its own records.
pub const KERN: u8 = 0;
/// The facility of a program's records unless it names another.
pub const USER: u8 = 1;
/// The facility of security events (LOG_AUTHPRIV), which logd(8) keeps
/// in the audit log when the kernel or Spark logs them (ADR 0211).
pub const AUTHPRIV: u8 = 10;
/// The facilities there are: 0 to 23, local7 the last.
pub const FACILITIES: u8 = 24;

/// Who a record is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The number of the process whose program wrote it; 0 for the
    /// kernel's own.
    pub process: u32,
    /// The number of the user that process acted for; 0 for the
    /// kernel's own. logd shows a user the records of their own
    /// programs (ADR 0252).
    pub user: u32,
    /// Its syslog(3) facility: [`KERN`] for the kernel's own, [`USER`] for
    /// a program's unless it names another, and [`AUTHPRIV`] for a
    /// security event.
    pub facility: u8,
}

impl Origin {
    /// The kernel's own records.
    pub const KERNEL: Origin = Origin { process: 0, user: 0, facility: KERN };
}

/// Logs a message. Multi-line messages become one record per line.
pub fn log(level: Level, args: fmt::Arguments<'_>) {
    log_from(level, Origin::KERNEL, args);
}

/// Logs a security event of the kernel's, for the audit log (ADR 0211).
pub fn audit(args: fmt::Arguments<'_>) {
    log_from(Level::Info, Origin { process: 0, user: 0, facility: AUTHPRIV }, args);
}

/// Logs a message from `origin`, as [`log`] does: a program's, or one of
/// the kernel's of another facility than its own.
pub fn log_from(level: Level, origin: Origin, args: fmt::Arguments<'_>) {
    let time_ns = now_ns();
    let cpu = current_cpu();
    let mut message = TextBuf::<512>::new();
    let _ = message.write_fmt(args);
    let console = level <= console_level();
    with_state(|state| {
        for line in message.as_str().trim_end_matches('\n').split('\n') {
            let record = state.next_record();
            record.time_ns = time_ns;
            record.level = level;
            record.cpu = u16::try_from(cpu).unwrap_or(u16::MAX);
            record.process = origin.process;
            record.user = origin.user;
            record.facility = origin.facility;
            let kept = text::floor_char_boundary(line, RECORD_TEXT);
            record.text[..kept].copy_from_slice(&line.as_bytes()[..kept]);
            record.len = kept as u8;
            NEXT_SEQ.store(state.next_seq, Ordering::Release);

            let mut out = TextBuf::<600>::new();
            let _ = write_prefix(&mut out, time_ns, cpu);
            out.push_str(line);
            out.push_str("\n");
            for sink in state.sinks.iter().flatten() {
                if console || sink.wants_all_levels() {
                    sink.write(out.as_str(), level.into());
                }
            }
        }
    });
}

/// Writes text to every console without making it a record: used for the
/// panic report and for the kernel debugger's output.
pub fn write_raw(text: &str, style: Style) {
    with_state(|state| {
        for sink in state.sinks.iter().flatten() {
            sink.write(text, style);
        }
    });
}

/// Formats and writes text with [`write_raw`].
pub fn print(style: Style, args: fmt::Arguments<'_>) {
    let mut text = TextBuf::<1024>::new();
    let _ = text.write_fmt(args);
    write_raw(text.as_str(), style);
}

/// Sequence numbers from the oldest record still in the ring to the next
/// to come. Once the ring has gone round, those between the boot's first
/// records and the oldest of the rest are lost: [`record`] gives none of
/// them, and [`first_kept_from`] passes over them.
pub fn record_range() -> core::ops::Range<u64> {
    with_state(|state| state.first_kept_from(0)..state.next_seq)
}

/// The first record still in the ring from `seq` on, or [`next_seq`] if
/// none is: those between the boot's first records and the oldest of the
/// rest are lost.
pub fn first_kept_from(seq: u64) -> u64 {
    with_state(|state| state.first_kept_from(seq))
}

/// Gives the log `ring` in place of the one it starts with, and moves into
/// it the records still kept. The kernel calls it once, when its heap is
/// there, with a ring sized to the machine; a ring no larger than the one
/// in use is not taken.
pub fn grow(ring: &'static mut [Record]) {
    with_state(|state| state.grow(ring));
}

/// The sequence number the next record will have, read without the
/// log's lock: a timer interrupt may ask, which must not wait for a CPU
/// that is writing a record to the consoles. A record numbered below it
/// may still be on its way into the ring; [`record`] waits for it.
pub fn next_seq() -> u64 {
    NEXT_SEQ.load(Ordering::Acquire)
}

/// A copy of record `seq`, if it is still in the ring.
pub fn record(seq: u64) -> Option<Record> {
    with_state(|state| state.kept(seq).copied())
}

/// Writes `[    1.234567] ` and, for CPUs other than the boot CPU,
/// `cpuN: `.
fn write_prefix(out: &mut impl Write, time_ns: u64, cpu: usize) -> fmt::Result {
    let secs = time_ns / 1_000_000_000;
    let micros = (time_ns % 1_000_000_000) / 1_000;
    write!(out, "[{secs:5}.{micros:06}] ")?;
    if cpu != 0 {
        write!(out, "cpu{cpu}: ")?;
    }
    Ok(())
}

/// Logs an error.
#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => { $crate::log($crate::Level::Error, format_args!($($arg)*)) };
}

/// Logs a warning.
#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => { $crate::log($crate::Level::Warn, format_args!($($arg)*)) };
}

/// Logs normal progress.
#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => { $crate::log($crate::Level::Info, format_args!($($arg)*)) };
}

/// Logs developer detail.
#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => { $crate::log($crate::Level::Debug, format_args!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicUsize};
    use std::cell::Cell;
    use std::sync::Mutex;

    /// The log is a global, so tests that use it run one at a time.
    pub(crate) static SERIAL: Mutex<()> = Mutex::new(());

    struct Capture(Mutex<String>);

    impl Sink for Capture {
        fn write(&self, text: &str, _style: Style) {
            self.0.lock().unwrap().push_str(text);
        }
    }

    #[test]
    fn records_and_replays() {
        let _serial = SERIAL.lock().unwrap();
        info!("first {}", 1);
        debug!("hidden detail");
        warn!("two\nlines");
        let range = record_range();
        let texts: Vec<String> =
            range.clone().filter_map(record).map(|r| r.text().to_string()).collect();
        assert!(texts.ends_with(&[
            "first 1".to_string(),
            "hidden detail".to_string(),
            "two".to_string(),
            "lines".to_string()
        ]));

        let sink: &'static Capture = Box::leak(Box::new(Capture(Mutex::new(String::new()))));
        assert!(add_sink(sink, true));
        let replayed = sink.0.lock().unwrap().clone();
        assert!(replayed.contains("[    0.000000] first 1\n"));
        assert!(!replayed.contains("hidden detail"), "debug is below the console level");
        info!("after");
        assert!(sink.0.lock().unwrap().ends_with("after\n"));

        // A console that starts again gets the same messages once more,
        // after what it does to start.
        replay(sink, || sink.0.lock().unwrap().clear());
        let again = sink.0.lock().unwrap().clone();
        assert!(again.starts_with('['), "nothing from before is left");
        assert!(again.contains("[    0.000000] first 1\n"));
        assert!(again.ends_with("after\n"));
        assert_eq!(again.matches("after\n").count(), 1);
        assert!(!again.contains("hidden detail"));
    }

    #[test]
    fn long_messages_are_cut_at_a_character_boundary() {
        let _serial = SERIAL.lock().unwrap();
        let long = "é".repeat(150);
        info!("{long}");
        let last = record(record_range().end - 1).unwrap();
        assert!(last.text().len() <= RECORD_TEXT);
        assert!(last.text().chars().all(|c| c == 'é'));
    }

    #[test]
    fn the_next_sequence_number_is_read_without_the_lock() {
        let _serial = SERIAL.lock().unwrap();
        let before = next_seq();
        assert_eq!(before, record_range().end);
        // A record for each line of a message.
        info!("one\ntwo");
        assert_eq!(next_seq(), before + 2);
        assert_eq!(next_seq(), record_range().end);
    }

    /// A log of its own, with the ring it starts with.
    fn new_state() -> Box<State> {
        Box::new(State::EMPTY)
    }

    fn put(state: &mut State, count: u64) {
        for _ in 0..count {
            state.next_record();
        }
    }

    fn kept(state: &State) -> Vec<u64> {
        (0..state.next_seq).filter(|&seq| state.kept(seq).is_some()).collect()
    }

    #[test]
    fn a_ring_that_has_gone_round_keeps_the_start_of_the_boot() {
        let mut state = new_state();
        let head = EARLY_RECORDS as u64 / 4;
        put(&mut state, EARLY_RECORDS as u64);
        assert_eq!(kept(&state), (0..EARLY_RECORDS as u64).collect::<Vec<_>>());

        // A thousand more: the first quarter stays, and the rest holds the
        // newest.
        put(&mut state, 1000);
        let next = state.next_seq;
        let newest = next - (EARLY_RECORDS as u64 - head);
        let wanted: Vec<u64> = (0..head).chain(newest..next).collect();
        assert_eq!(kept(&state), wanted);
        assert_eq!(state.first_kept_from(0), 0);
        assert_eq!(state.first_kept_from(head - 1), head - 1);
        assert_eq!(state.first_kept_from(head), newest, "the lost records are passed over");
        assert_eq!(state.first_kept_from(newest + 3), newest + 3);
        assert_eq!(state.first_kept_from(next + 5), next);
    }

    #[test]
    fn a_grown_ring_keeps_what_the_first_held() {
        let mut state = new_state();
        let head = EARLY_RECORDS as u64 / 4;
        put(&mut state, 700);
        let before = kept(&state);
        assert_eq!(before.len(), EARLY_RECORDS);

        let ring = Box::leak(vec![Record::EMPTY; 4 * EARLY_RECORDS].into_boxed_slice());
        state.grow(ring);
        assert_eq!(state.ring().len(), 4 * EARLY_RECORDS);
        assert_eq!(kept(&state), before, "the records lost before stay lost");
        assert_eq!(state.first_kept_from(head), before[head as usize]);

        // The larger ring's first quarter keeps for good what falls in it,
        // records the first one held among them.
        put(&mut state, 3000);
        let grown_head = EARLY_RECORDS as u64;
        let first_after_gap = before[head as usize];
        assert!(state.kept(first_after_gap).is_some() && state.kept(grown_head - 1).is_some());
        assert!(state.kept(grown_head).is_none(), "past the head, the ring has gone round");

        // A smaller ring is not taken.
        state.grow(Box::leak(vec![Record::EMPTY; 8].into_boxed_slice()));
        assert_eq!(state.ring().len(), 4 * EARLY_RECORDS);
    }

    /// The host tests' architecture: each thread is a CPU with interrupts
    /// of its own, and [`MASKED`] counts the CPUs that have them masked.
    struct Threads;

    thread_local! {
        static INTERRUPTS_ON: Cell<bool> = const { Cell::new(true) };
    }

    static MASKED: AtomicUsize = AtomicUsize::new(0);

    impl Platform for Threads {
        fn now_ns(&self) -> u64 {
            0
        }

        fn cpu(&self) -> usize {
            0
        }

        fn disable_interrupts(&self) -> bool {
            let were_enabled = INTERRUPTS_ON.with(|on| on.replace(false));
            if were_enabled {
                MASKED.fetch_add(1, Ordering::SeqCst);
            }
            were_enabled
        }

        fn restore_interrupts(&self, were_enabled: bool) {
            if were_enabled && !INTERRUPTS_ON.with(|on| on.replace(true)) {
                MASKED.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    /// A console that takes its time over the line `slow line`, as a serial
    /// port does, and once another CPU waits to log, notes the fewest CPUs
    /// it saw with interrupts masked.
    struct Slow {
        writing: AtomicBool,
        other_waits: AtomicBool,
        fewest_masked: AtomicUsize,
    }

    impl Sink for Slow {
        fn write(&self, text: &str, _style: Style) {
            if !text.contains("slow line") {
                return;
            }
            self.writing.store(true, Ordering::SeqCst);
            while !self.other_waits.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            for _ in 0..20 {
                self.fewest_masked.fetch_min(MASKED.load(Ordering::SeqCst), Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn a_cpu_waits_for_the_log_with_its_interrupts_on() {
        let _serial = SERIAL.lock().unwrap();
        set_platform(&Threads);
        let slow: &'static Slow = Box::leak(Box::new(Slow {
            writing: AtomicBool::new(false),
            other_waits: AtomicBool::new(false),
            fewest_masked: AtomicUsize::new(usize::MAX),
        }));
        assert!(add_sink(slow, false));

        let writer = std::thread::spawn(|| info!("slow line"));
        while !slow.writing.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        let waiter = std::thread::spawn(|| {
            slow.other_waits.store(true, Ordering::SeqCst);
            info!("the next line");
        });
        writer.join().unwrap();
        waiter.join().unwrap();
        assert_eq!(
            slow.fewest_masked.load(Ordering::SeqCst),
            1,
            "the CPU waiting for the log kept its interrupts masked"
        );
        assert_eq!(MASKED.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn prefixes_show_time_and_cpu() {
        let mut out = String::new();
        write_prefix(&mut out, 1_234_567_891, 3).unwrap();
        assert_eq!(out, "[    1.234567] cpu3: ");
        assert_eq!(Level::parse("warn"), Some(Level::Warn));
        assert_eq!(Level::parse("loud"), None);
    }
}
