// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A process record, written field by field as the kernel saves a process
//! and read whole as it restores one ([`ProcessRecord::read`]), each value
//! checked on its own ([`check`]). Fields a record may leave out read as a
//! process that has just started has them.

use radix_abi::checkpoint::RecordKind;
use radix_abi::number_space::NUMBER_LIMIT;
use radix_abi::process::{ClockKind, Credentials, LimitKind, NAME_MAX, TIMERS_MAX, TimerNotify};
use radix_abi::signal::SIGNALS;
use radix_posix::confine::Confinement;
use radix_posix::signal::{Action, valid};
use radix_posix::status::Ended;

use crate::tags::process as tag;
use crate::{Field, RecordError, Signal, Writer, check, each_field, read};

/// How many resource limits a process has.
pub const LIMITS: usize = LimitKind::RealtimeTime as usize + 1;

/// The words of one signal action: handler, flags, mask and restorer.
const ACTION_WORDS: usize = 4;

/// The bytes of a process's signal actions.
const ACTIONS_LEN: usize = SIGNALS as usize * ACTION_WORDS * 8;

/// The bytes before a filter's program: the filter it was added to and
/// whether it logs.
const FILTER_HEAD: usize = 16;

/// The bytes of one instruction of a classic BPF program.
pub const INSTRUCTION: usize = 8;

/// A process's numbers in its number space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    /// Its own.
    pub pid: u32,
    /// Its parent's, 0 for a parent outside the space.
    pub parent: u32,
    /// Its process group's, 0 for a group outside the space, which
    /// `getpgrp` in the space reads as 0, as it does in a Linux PID
    /// namespace.
    pub group: u32,
    /// Its session's, 0 for a session outside the space.
    pub session: u32,
}

/// What a restored process's process group or session is, by the number
/// its record gives it ([`Numbers::group`], [`Numbers::session`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leader {
    /// The record's 0: one outside the space, which is the caller's own,
    /// the keeper's, as a container's process 1 was started in it.
    Outside,
    /// The process's own number: it leads it.
    Own,
    /// Another number of the space.
    Number(u32),
}

impl Leader {
    /// The group or session numbered `local` of the process numbered
    /// `own`, with `outside_in_space` whether the caller's own group or
    /// session, which a 0 stands for, has a number in the space.
    ///
    /// # Errors
    ///
    /// [`RecordError::Invalid`] of the numbers for a 0 when it has one: the
    /// restored process would read that number for it, not 0 again.
    pub fn of(local: u32, own: u32, outside_in_space: bool) -> Result<Leader, RecordError> {
        match local {
            0 if outside_in_space => Err(RecordError::Invalid(tag::NUMBERS)),
            0 => Ok(Leader::Outside),
            _ if local == own => Ok(Leader::Own),
            _ => Ok(Leader::Number(local)),
        }
    }
}

/// One resource limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    /// The soft limit.
    pub current: u64,
    /// The hard limit.
    pub max: u64,
}

/// An interval timer, or the timer of a POSIX one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timer {
    /// Whether it is set.
    pub set: bool,
    /// The nanoseconds until it expires: below 0 for one that is due, or
    /// whose signal waits to be taken.
    pub until_ns: i64,
    /// How long after it expires it expires again, 0 for never.
    pub interval_ns: u64,
}

impl Timer {
    /// Its three words.
    fn words(self) -> [u64; 3] {
        [u64::from(self.set), self.until_ns as u64, self.interval_ns]
    }

    /// The timer three words describe.
    fn from_words(words: [u64; 3], tag: u32) -> Result<Timer, RecordError> {
        let [set, until, interval_ns] = words;
        if !check::yes_or_no(set) {
            return Err(RecordError::Invalid(tag));
        }
        Ok(Timer { set: set == 1, until_ns: until as i64, interval_ns })
    }
}

/// A POSIX timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PosixTimer {
    /// Its number, which `timer_create` gave.
    pub number: u32,
    /// The clock it counts.
    pub clock: ClockKind,
    /// What it does when it expires.
    pub notify: TimerNotify,
    /// Its signal.
    pub signal: u32,
    /// What its signal carries.
    pub value: u64,
    /// The number of the thread it signals, for TimerNotify::Thread.
    pub thread: u64,
    /// When it expires.
    pub timer: Timer,
    /// Whether its signal is pending and not yet taken.
    pub fired: bool,
    /// The overrun of its signal last taken.
    pub overrun: u32,
}

impl PosixTimer {
    /// Writes it as a [`tag::POSIX_TIMER`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let &PosixTimer { number, clock, notify, signal, value, thread, timer, fired, overrun } =
            self;
        let [set, until, interval] = timer.words();
        writer.words(
            tag::POSIX_TIMER,
            &[
                u64::from(number),
                u64::from(clock.raw()),
                u64::from(notify.raw()),
                u64::from(signal),
                value,
                thread,
                set,
                until,
                interval,
                u64::from(fired),
                u64::from(overrun),
            ],
        );
    }

    /// The timer a [`tag::POSIX_TIMER`] entry holds.
    fn read(field: &Field<'_>) -> Result<PosixTimer, RecordError> {
        let [number, clock, notify, signal, value, thread, set, until, interval, fired, overrun] =
            field.words::<11>()?;
        let invalid = RecordError::Invalid(field.tag);
        if number >= u64::from(TIMERS_MAX)
            || !check::posix_timer(clock, notify, signal)
            || !check::yes_or_no(fired)
            || overrun > i32::MAX as u64
        {
            return Err(invalid);
        }
        Ok(PosixTimer {
            number: number as u32,
            // Checked above: both are known.
            clock: ClockKind::from_raw(clock as u32).ok_or(invalid)?,
            notify: TimerNotify::from_raw(notify as u32).ok_or(invalid)?,
            signal: signal as u32,
            value,
            thread,
            timer: Timer::from_words([set, until, interval], field.tag)?,
            fired: fired == 1,
            overrun: overrun as u32,
        })
    }
}

/// A process's place in the process tree beyond its numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    /// Whether it adopts its descendants' orphans.
    pub subreaper: bool,
    /// The signal it gets when its parent ends, 0 for none.
    pub parent_death: u32,
    /// Whether it has run `exec` since it was forked.
    pub execed: bool,
    /// The stop its parent's `wait` has yet to hear of.
    pub stopped: Option<u32>,
    /// Whether its parent's `wait` has yet to hear it continued.
    pub continued: bool,
}

impl Tree {
    /// Writes it as the [`tag::TREE`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let &Tree { subreaper, parent_death, execed, stopped, continued } = self;
        writer.words(
            tag::TREE,
            &[
                u64::from(subreaper),
                u64::from(parent_death),
                u64::from(execed),
                u64::from(stopped.unwrap_or(0)),
                u64::from(continued),
            ],
        );
    }

    /// The place a [`tag::TREE`] entry holds.
    fn read(field: &Field<'_>) -> Result<Tree, RecordError> {
        let [subreaper, parent_death, execed, stopped, continued] = field.words::<5>()?;
        let signal_or_none = |word: u64| word == 0 || u32::try_from(word).is_ok_and(valid);
        if !check::yes_or_no(subreaper)
            || !check::yes_or_no(execed)
            || !check::yes_or_no(continued)
            || !signal_or_none(parent_death)
            || !(stopped == 0 || u32::try_from(stopped).is_ok_and(check::stopped))
        {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(Tree {
            subreaper: subreaper == 1,
            parent_death: parent_death as u32,
            execed: execed == 1,
            stopped: (stopped != 0).then_some(stopped as u32),
            continued: continued == 1,
        })
    }
}

/// How a zombie ended, and the CPU time it used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    /// How it ended.
    pub ended: Ended,
    /// Its CPU time in user mode and in all, in nanoseconds.
    pub times: (u64, u64),
}

impl Ending {
    /// Writes it as the [`tag::ENDED`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let &Ending { ended, times: (user, all) } = self;
        let (killed, value) = match ended {
            Ended::Exited(code) => (0, code),
            Ended::Killed(signal) => (1, u64::from(signal)),
        };
        writer.words(tag::ENDED, &[killed, value, user, all]);
    }

    /// The end a [`tag::ENDED`] entry holds: an exit code fits a byte, as
    /// `exit` keeps it.
    fn read(field: &Field<'_>) -> Result<Ending, RecordError> {
        let [killed, value, user, all] = field.words::<4>()?;
        let ended = match killed {
            0 if value <= 0xff => Ended::Exited(value),
            1 if u32::try_from(value).is_ok_and(valid) => Ended::Killed(value as u32),
            _ => return Err(RecordError::Invalid(field.tag)),
        };
        Ok(Ending { ended, times: (user, all) })
    }
}

/// A seccomp filter of a process's threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter<'a> {
    /// The number, in the process's list, of the filter it was added to:
    /// an earlier one. None for the first of a chain.
    pub parent: Option<usize>,
    /// Whether the calls it refuses are logged (SECCOMP_FILTER_FLAG_LOG).
    pub log: bool,
    /// Its program: classic BPF instructions, 8 bytes each.
    pub program: &'a [u8],
}

impl Filter<'_> {
    /// Writes a filter as a [`tag::FILTER`] entry, given its program's
    /// `instructions` instructions in order, each as its 8 bytes.
    pub fn write(
        writer: &mut Writer<'_>,
        parent: Option<usize>,
        log: bool,
        instructions: usize,
        program: impl Iterator<Item = [u8; INSTRUCTION]>,
    ) {
        let head = [parent.map_or(0, |at| at as u64 + 1), u64::from(log)].map(u64::to_le_bytes);
        let len = FILTER_HEAD + instructions * INSTRUCTION;
        writer.parts(tag::FILTER, len, head.into_iter().chain(program));
    }

    /// The filter a [`tag::FILTER`] entry holds, the `index`th of its
    /// record's.
    fn read<'a>(field: &Field<'a>, index: usize) -> Result<Filter<'a>, RecordError> {
        let invalid = RecordError::Invalid(field.tag);
        if field.value.len() <= FILTER_HEAD
            || !(field.value.len() - FILTER_HEAD).is_multiple_of(INSTRUCTION)
        {
            return Err(RecordError::Size(field.tag));
        }
        let word =
            |at: usize| u64::from_le_bytes(field.value[at..at + 8].try_into().unwrap_or([0; 8]));
        let (parent, log) = (word(0), word(8));
        // Its parent is one before it.
        if !check::yes_or_no(log) || parent > index as u64 {
            return Err(invalid);
        }
        Ok(Filter {
            parent: parent.checked_sub(1).map(|at| at as usize),
            log: log == 1,
            program: &field.value[FILTER_HEAD..],
        })
    }
}

/// A process record, read and checked.
#[derive(Clone, Copy, Debug)]
pub struct ProcessRecord<'a> {
    /// The record, for the fields that repeat.
    bytes: &'a [u8],
    /// Its numbers.
    pub numbers: Numbers,
    /// Its name.
    pub name: &'a [u8],
    /// The path of the file it last ran.
    pub image: &'a [u8],
    /// Its working folder's path.
    pub directory: &'a [u8],
    /// Its program's arguments, if it keeps them.
    pub args: Option<&'a [u8]>,
    /// Whether it runs a Linux program.
    pub linux: bool,
    /// Whether it has run `exec` since it was forked.
    pub execed: bool,
    /// Its break: start and end.
    pub program_break: (u64, u64),
    /// Its credentials block, for a process in a user map.
    pub credentials: Option<&'a [u8]>,
    /// Its file mode mask.
    pub file_mask: u32,
    /// Its resource limits, by LimitKind, if the record has them.
    pub limits: Option<[Limit; LIMITS]>,
    /// The bytes of its signal actions, if the record has them
    /// ([`ProcessRecord::actions`]).
    actions: Option<&'a [u8]>,
    /// The signal it is stopped with for job control.
    pub stopped: Option<u32>,
    /// Its interval timers: real, user and profiling time.
    pub itimers: [Timer; 3],
    /// Its place in the tree.
    pub tree: Tree,
    /// Whether it has memory.jit.
    pub jit: bool,
    /// Whether it was refused memory.jit.
    pub jit_refused: bool,
    /// How it confined itself.
    pub confinement: Confinement,
    /// How it ended, for a zombie.
    pub ended: Option<Ending>,
    /// The CPU time of the children it waited for.
    pub children_times: (u64, u64),
    /// Its I/O class and level.
    pub io_priority: (u32, u32),
    /// The token of its session's controlling terminal, if it has one.
    pub terminal: Option<u64>,
}

impl<'a> ProcessRecord<'a> {
    /// Reads the process record at the start of `bytes`, checking each
    /// value as [`check`] says.
    ///
    /// # Errors
    ///
    /// What makes the bytes no process record, a field of the wrong size,
    /// one twice, [`RecordError::Missing`] without its numbers, and
    /// [`RecordError::Invalid`] for a value a restore refuses.
    pub fn read(bytes: &'a [u8]) -> Result<ProcessRecord<'a>, RecordError> {
        let mut record = ProcessRecord {
            bytes,
            numbers: Numbers::default(),
            name: &[],
            image: &[],
            directory: &[],
            args: None,
            linux: false,
            execed: false,
            program_break: (0, 0),
            credentials: None,
            file_mask: 0o022,
            limits: None,
            actions: None,
            stopped: None,
            itimers: [Timer::default(); 3],
            tree: Tree::default(),
            jit: false,
            jit_refused: false,
            confinement: Confinement::NONE,
            ended: None,
            children_times: (0, 0),
            io_priority: (0, 0),
            terminal: None,
        };
        let mut numbered = false;
        let mut filters = 0;
        each_field(bytes, RecordKind::Process, |field| {
            let invalid = RecordError::Invalid(field.tag);
            match field.tag {
                tag::NUMBERS => {
                    record.numbers = read_numbers(&field)?;
                    numbered = true;
                }
                tag::NAME if field.value.len() as u64 <= NAME_MAX => record.name = field.value,
                tag::NAME => return Err(invalid),
                tag::IMAGE => record.image = field.value,
                tag::DIRECTORY if field.value.first().is_none_or(|&first| first == b'/') => {
                    record.directory = field.value;
                }
                tag::DIRECTORY => return Err(invalid),
                tag::ARGS => record.args = Some(field.value),
                tag::LINUX => {
                    let [on, execed] = field.words::<2>()?;
                    if !check::yes_or_no(on) || !check::yes_or_no(execed) {
                        return Err(invalid);
                    }
                    (record.linux, record.execed) = (on == 1, execed == 1);
                }
                tag::BREAK => {
                    let [start, end] = field.words::<2>()?;
                    if !check::program_break(start, end) {
                        return Err(invalid);
                    }
                    record.program_break = (start, end);
                }
                tag::CREDENTIALS if field.value.len() == Credentials::SIZE => {
                    record.credentials = Some(field.value);
                }
                tag::CREDENTIALS => return Err(RecordError::Size(field.tag)),
                tag::FILE_MASK => {
                    record.file_mask = field.u32()?;
                    if !check::file_mask(record.file_mask) {
                        return Err(invalid);
                    }
                }
                tag::LIMITS => record.limits = Some(read_limits(&field)?),
                tag::ACTIONS => record.actions = Some(read_actions(&field)?),
                tag::PENDING => {
                    Signal::read(&field)?;
                }
                tag::STOPPED => {
                    let signal = field.u32()?;
                    if !check::stopped(signal) {
                        return Err(invalid);
                    }
                    record.stopped = Some(signal);
                }
                tag::ITIMERS => {
                    let words = field.words::<9>()?;
                    for (index, timer) in record.itimers.iter_mut().enumerate() {
                        let at = index * 3;
                        *timer = Timer::from_words(
                            [words[at], words[at + 1], words[at + 2]],
                            field.tag,
                        )?;
                    }
                }
                tag::POSIX_TIMER => {
                    PosixTimer::read(&field)?;
                }
                tag::TREE => record.tree = Tree::read(&field)?,
                tag::JIT => {
                    let [jit, refused] = field.words::<2>()?;
                    if !check::yes_or_no(jit) || !check::yes_or_no(refused) {
                        return Err(invalid);
                    }
                    (record.jit, record.jit_refused) = (jit == 1, refused == 1);
                }
                tag::CONFINEMENT => {
                    record.confinement = Confinement::from_bits(field.u32()?).ok_or(invalid)?;
                }
                tag::FILTER => {
                    Filter::read(&field, filters)?;
                    filters += 1;
                }
                tag::ENDED => record.ended = Some(Ending::read(&field)?),
                tag::CHILDREN_TIMES => {
                    let [user, all] = field.words::<2>()?;
                    record.children_times = (user, all);
                }
                tag::TERMINAL => record.terminal = Some(field.u64()?),
                tag::IO_PRIORITY => {
                    let [class, level] = field.words::<2>()?;
                    let (Ok(class), Ok(level)) = (u32::try_from(class), u32::try_from(level))
                    else {
                        return Err(invalid);
                    };
                    record.io_priority = (class, level);
                }
                other => return Err(RecordError::Tag(other)),
            }
            Ok(())
        })?;
        if !numbered {
            return Err(RecordError::Missing(tag::NUMBERS));
        }
        Ok(record)
    }

    /// The signal actions, by signal from 1, if the record has them.
    pub fn actions(&self) -> Option<impl Iterator<Item = (u32, Action)> + 'a> {
        let bytes = self.actions?;
        Some(bytes.as_chunks::<{ ACTION_WORDS * 8 }>().0.iter().zip(1..).map(|(chunk, signal)| {
            let word = |at: usize| {
                u64::from_le_bytes(chunk[at * 8..at * 8 + 8].try_into().unwrap_or([0; 8]))
            };
            let action =
                Action { handler: word(0), flags: word(1), mask: word(2), restorer: word(3) };
            (signal, action)
        }))
    }

    /// The signals pending for the process, in the order they are taken.
    pub fn pending(&self) -> impl Iterator<Item = Signal> + 'a {
        entries(self.bytes, tag::PENDING).filter_map(|field| Signal::read(&field).ok())
    }

    /// Its POSIX timers.
    pub fn posix_timers(&self) -> impl Iterator<Item = PosixTimer> + 'a {
        entries(self.bytes, tag::POSIX_TIMER).filter_map(|field| PosixTimer::read(&field).ok())
    }

    /// Its threads' seccomp filters, each after the one it was added to.
    pub fn filters(&self) -> impl Iterator<Item = Filter<'a>> + 'a {
        entries(self.bytes, tag::FILTER)
            .enumerate()
            .filter_map(|(index, field)| Filter::read(&field, index).ok())
    }
}

/// The entries of `tag` in the process record `bytes`, which
/// [`ProcessRecord::read`] checked.
fn entries(bytes: &[u8], tag: u32) -> impl Iterator<Item = Field<'_>> {
    read(bytes, RecordKind::Process)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(move |field| field.tag == tag)
}

/// The numbers a [`tag::NUMBERS`] entry holds: each below the number
/// space's limit, and the process's own not 0. A group outside the space
/// is in a session outside it: a session that a process of the space
/// started holds only that process's descendants, which are in the space
/// too.
fn read_numbers(field: &Field<'_>) -> Result<Numbers, RecordError> {
    let [pid, parent, group, session] = field.words::<4>()?;
    let number = |word: u64| word < u64::from(NUMBER_LIMIT);
    if pid == 0
        || (group == 0 && session != 0)
        || ![pid, parent, group, session].into_iter().all(number)
    {
        return Err(RecordError::Invalid(field.tag));
    }
    // Each is below NUMBER_LIMIT, checked above.
    Ok(Numbers {
        pid: pid as u32,
        parent: parent as u32,
        group: group as u32,
        session: session as u32,
    })
}

/// Writes `numbers` as the [`tag::NUMBERS`] entry.
pub fn write_numbers(writer: &mut Writer<'_>, numbers: &Numbers) {
    let &Numbers { pid, parent, group, session } = numbers;
    writer.words(tag::NUMBERS, &[pid, parent, group, session].map(u64::from));
}

/// Writes `limits` as the [`tag::LIMITS`] entry.
pub fn write_limits(writer: &mut Writer<'_>, limits: &[Limit; LIMITS]) {
    let mut words = [0u64; LIMITS * 2];
    for (pair, limit) in words.as_chunks_mut::<2>().0.iter_mut().zip(limits) {
        *pair = [limit.current, limit.max];
    }
    writer.words(tag::LIMITS, &words);
}

/// The limits a [`tag::LIMITS`] entry holds.
fn read_limits(field: &Field<'_>) -> Result<[Limit; LIMITS], RecordError> {
    let words = field.words::<{ LIMITS * 2 }>()?;
    let mut limits = [Limit::default(); LIMITS];
    for (limit, pair) in limits.iter_mut().zip(words.as_chunks::<2>().0) {
        let [current, max] = *pair;
        if !check::limit(current, max) {
            return Err(RecordError::Invalid(field.tag));
        }
        *limit = Limit { current, max };
    }
    Ok(limits)
}

/// Writes the actions `action` gives for each signal from 1 to SIGNALS as
/// the [`tag::ACTIONS`] entry.
pub fn write_actions(writer: &mut Writer<'_>, action: impl Fn(u32) -> Action) {
    let words = (1..=SIGNALS).flat_map(|signal| {
        let Action { handler, flags, mask, restorer } = action(signal);
        [handler, flags, mask, restorer]
    });
    writer.word_iter(tag::ACTIONS, SIGNALS as usize * ACTION_WORDS, words);
}

/// The bytes of a [`tag::ACTIONS`] entry, checked as `sigaction` checks
/// each handler.
fn read_actions<'a>(field: &Field<'a>) -> Result<&'a [u8], RecordError> {
    if field.value.len() != ACTIONS_LEN {
        return Err(RecordError::Size(field.tag));
    }
    for (chunk, signal) in field.value.as_chunks::<{ ACTION_WORDS * 8 }>().0.iter().zip(1..) {
        let handler = u64::from_le_bytes(chunk[..8].try_into().unwrap_or([0; 8]));
        if !check::action(signal, handler) {
            return Err(RecordError::Invalid(field.tag));
        }
    }
    Ok(field.value)
}

/// Writes the interval timers as the [`tag::ITIMERS`] entry.
pub fn write_itimers(writer: &mut Writer<'_>, timers: &[Timer; 3]) {
    let mut words = [0u64; 9];
    for (three, timer) in words.as_chunks_mut::<3>().0.iter_mut().zip(timers) {
        *three = timer.words();
    }
    writer.words(tag::ITIMERS, &words);
}
