// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A thread record, written field by field as the kernel saves a thread
//! and read whole as it restores one ([`ThreadRecord::read`]), each value
//! checked on its own ([`check`]). Fields a record may leave out read as a
//! thread that has just started has them.

use radix_abi::checkpoint::RecordKind;
use radix_abi::number_space::NUMBER_LIMIT;
use radix_abi::process::NAME_MAX;
use radix_abi::signal::StackFlags;
use radix_posix::signal::{UNBLOCKABLE, valid};

use crate::check::{self, REGISTERS};
use crate::process::INSTRUCTION;
use crate::tags::thread as tag;
use crate::{Field, RecordError, Signal, Writer, each_field, read};

/// The bytes of the legacy region and the header of an XSAVE image, the
/// least extended state there is.
pub const EXTENDED_HEAD: usize = 576;

/// The system call a thread runs again as it goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restart {
    /// Its number and argument words, as it was made.
    pub call: [u64; 11],
    /// Whether it runs again only if no handler runs first.
    pub no_handler: bool,
}

/// The end that a relative wait a signal interrupted keeps for the call
/// that runs it again, as Linux's `restart_syscall` keeps a `nanosleep`'s:
/// a stop, a continue or a checkpoint between the two does not start the
/// wait over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline {
    /// The nanoseconds the call asked to wait, which the call that runs
    /// again asks too.
    pub asked_ns: u64,
    /// Where the wait ends, on the container's CLOCK_MONOTONIC.
    pub monotonic_ns: u64,
}

impl Deadline {
    /// Writes it as the [`tag::RESTART_DEADLINE`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        writer.words(tag::RESTART_DEADLINE, &[self.asked_ns, self.monotonic_ns]);
    }
}

/// A thread's Linux addresses: those `clone` and `set_tid_address` set,
/// and its robust list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Linux {
    /// Where its number is written as it starts (CLONE_CHILD_SETTID).
    pub set_child_tid: u64,
    /// Where 0 is written, and a futex woken, as it ends.
    pub clear_child_tid: u64,
    /// Its robust list's head.
    pub robust_list: u64,
    /// That head's length.
    pub robust_len: u64,
}

impl Linux {
    /// Writes it as the [`tag::LINUX`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let &Linux { set_child_tid, clear_child_tid, robust_list, robust_len } = self;
        writer.words(tag::LINUX, &[set_child_tid, clear_child_tid, robust_list, robust_len]);
    }
}

/// A thread's seccomp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seccomp {
    /// Its mode, as Linux numbers them: 0 off, 1 strict, 2 filter.
    pub mode: u8,
    /// Whether it has `no_new_privs`.
    pub no_new_privs: bool,
    /// The newest filter of its chain, by its place in its process
    /// record's list; a thread in filter mode has one, and no other does.
    pub head: Option<usize>,
    /// Its chain's [`ChainPrint`], 0 with no chain. The list is made
    /// again for each thread's record, and a thread that ends between its
    /// process's record and this one leaves a list whose places name
    /// other chains: a restore takes the chain at `head` only if its
    /// filters give the same print.
    pub chain: u64,
}

impl Seccomp {
    /// Linux's SECCOMP_MODE_FILTER.
    pub const FILTER: u8 = 2;

    /// Writes it as the [`tag::SECCOMP`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let &Seccomp { mode, no_new_privs, head, chain } = self;
        let head = head.map_or(0, |at| at as u64 + 1);
        writer.words(tag::SECCOMP, &[u64::from(mode), u64::from(no_new_privs), head, chain]);
    }

    /// The seccomp a [`tag::SECCOMP`] entry holds.
    fn read(field: &Field<'_>) -> Result<Seccomp, RecordError> {
        let [mode, no_new_privs, head, chain] = field.words::<4>()?;
        let filtered = mode == u64::from(Seccomp::FILTER);
        if mode > u64::from(Seccomp::FILTER)
            || !check::yes_or_no(no_new_privs)
            || filtered != (head != 0)
            || (!filtered && chain != 0)
            || u32::try_from(head).is_err()
        {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(Seccomp {
            mode: mode as u8,
            no_new_privs: no_new_privs == 1,
            head: head.checked_sub(1).map(|at| at as usize),
            chain,
        })
    }
}

/// A print of a seccomp chain's filters, which a thread record keeps with
/// the place of its chain ([`Seccomp::chain`]): 64-bit FNV-1a over each
/// filter, newest first, as its number of instructions, whether it logs,
/// and its program. Not a proof against a chain made to match another:
/// a record can name any chain of its process's list anyway, and every
/// chain starts with the container's own filter, which the kernel checks
/// apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainPrint(u64);

impl ChainPrint {
    /// FNV-1a's offset basis.
    const BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    /// FNV-1a's prime.
    const PRIME: u64 = 0x0100_0000_01b3;

    /// The print of no filters, to which [`ChainPrint::add`] adds them.
    pub const EMPTY: ChainPrint = ChainPrint(ChainPrint::BASIS);

    /// Adds the next filter of the chain, the one the filter added before
    /// was added to: its `instructions` instructions of `program`, each
    /// as its 8 bytes, and whether it logs.
    pub fn add(
        &mut self,
        log: bool,
        instructions: usize,
        program: impl Iterator<Item = [u8; INSTRUCTION]>,
    ) {
        self.bytes(&(instructions as u64).to_le_bytes());
        self.bytes(&[u8::from(log)]);
        for instruction in program {
            self.bytes(&instruction);
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(ChainPrint::PRIME);
        }
    }

    /// The print of the filters added.
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// A fault's signal a thread has yet to take, with what its frame tells
/// the handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trap {
    /// The signal.
    pub signal: u32,
    /// The processor's vector.
    pub vector: u64,
    /// Its error code.
    pub error: u64,
    /// The address it was on.
    pub address: u64,
}

/// A thread's scheduling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scheduling {
    /// Its policy, by SchedulingPolicy.
    pub policy: u32,
    /// Its real-time priority.
    pub priority: u8,
    /// Its nice level.
    pub nice: i8,
}

impl Scheduling {
    /// Writes it as the [`tag::SCHEDULING`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let &Scheduling { policy, priority, nice } = self;
        writer.words(
            tag::SCHEDULING,
            &[u64::from(policy), u64::from(priority), i64::from(nice) as u64],
        );
    }
}

/// A thread record, read and checked.
#[derive(Clone, Copy, Debug)]
pub struct ThreadRecord<'a> {
    /// The record, for the fields that repeat.
    bytes: &'a [u8],
    /// Its number in the container's number space.
    pub number: u32,
    /// Its name.
    pub name: &'a [u8],
    /// Its user registers ([`check::registers`]).
    pub registers: [u64; REGISTERS],
    /// The processor's enabled components it was saved with (XCR0), and
    /// its extended state in XSAVE's standard form, at least
    /// [`EXTENDED_HEAD`] bytes.
    pub extended: Option<(u64, &'a [u8])>,
    /// The call it runs again.
    pub restart: Option<Restart>,
    /// Its signal mask.
    pub mask: u64,
    /// The mask a `sigsuspend` saved, which comes back once a handler ran.
    pub saved_mask: Option<u64>,
    /// Its alternate signal stack: base, size and flags.
    pub stack: (u64, u64, u32),
    /// Its Linux addresses.
    pub linux: Linux,
    /// Its seccomp.
    pub seccomp: Seccomp,
    /// Its scheduling, if the record has it.
    pub scheduling: Option<Scheduling>,
    /// A fault's signal it has yet to take.
    pub trap: Option<Trap>,
    /// The end its call that runs again waits until.
    pub deadline: Option<Deadline>,
    /// Its signal frames pushed with the program counter in the vDSO and
    /// not yet returned from.
    pub vdso_frames: u32,
    /// The CPUs it asked to run on, 64 to a word ([`ThreadRecord::affinity`]).
    affinity: Option<&'a [u8]>,
}

impl<'a> ThreadRecord<'a> {
    /// Reads the thread record at the start of `bytes`, checking each
    /// value as [`check`] says.
    ///
    /// # Errors
    ///
    /// What makes the bytes no thread record, a field of the wrong size,
    /// one twice, [`RecordError::Missing`] without its number, registers
    /// or seccomp, and [`RecordError::Invalid`] for a value a restore
    /// refuses. Its seccomp is never left out: read as none, it would
    /// free the thread of its filters.
    pub fn read(bytes: &'a [u8]) -> Result<ThreadRecord<'a>, RecordError> {
        let mut record = ThreadRecord {
            bytes,
            number: 0,
            name: &[],
            registers: [0; REGISTERS],
            extended: None,
            restart: None,
            mask: 0,
            saved_mask: None,
            stack: (0, 0, StackFlags::DISABLED.0),
            linux: Linux::default(),
            seccomp: Seccomp::default(),
            scheduling: None,
            trap: None,
            deadline: None,
            vdso_frames: 0,
            affinity: None,
        };
        let (mut has_registers, mut has_seccomp) = (false, false);
        each_field(bytes, RecordKind::Thread, |field| {
            let invalid = RecordError::Invalid(field.tag);
            match field.tag {
                tag::NUMBER => {
                    let number = field.u64()?;
                    if number == 0 || number >= u64::from(NUMBER_LIMIT) {
                        return Err(invalid);
                    }
                    record.number = number as u32;
                }
                tag::NAME if field.value.len() as u64 <= NAME_MAX => record.name = field.value,
                tag::NAME => return Err(invalid),
                tag::REGISTERS => {
                    record.registers = field.words::<REGISTERS>()?;
                    if !check::registers(&record.registers) {
                        return Err(invalid);
                    }
                    has_registers = true;
                }
                tag::EXTENDED => {
                    let value = field.value;
                    if value.len() < 8 + EXTENDED_HEAD || !value.len().is_multiple_of(8) {
                        return Err(RecordError::Size(field.tag));
                    }
                    let (xcr0, image) = value.split_at(8);
                    let xcr0 = u64::from_le_bytes(xcr0.try_into().unwrap_or([0; 8]));
                    record.extended = Some((xcr0, image));
                }
                tag::RESTART => {
                    let words = field.words::<12>()?;
                    let kind = words[11];
                    // The instruction pointer is checked once the
                    // registers are read, which may come later.
                    if !check::restart(2, kind) {
                        return Err(invalid);
                    }
                    let mut call = [0u64; 11];
                    call.copy_from_slice(&words[..11]);
                    record.restart = Some(Restart { call, no_handler: kind == 1 });
                }
                tag::MASKS => {
                    let [mask, saved, saved_mask] = field.words::<3>()?;
                    let blockable = |mask: u64| mask & UNBLOCKABLE == 0;
                    if !check::yes_or_no(saved)
                        || !blockable(mask)
                        || !blockable(saved_mask)
                        || (saved == 0 && saved_mask != 0)
                    {
                        return Err(invalid);
                    }
                    record.mask = mask;
                    record.saved_mask = (saved == 1).then_some(saved_mask);
                }
                tag::PENDING => {
                    Signal::read(&field)?;
                }
                tag::STACK => {
                    let [base, size, flags] = field.words::<3>()?;
                    if !check::signal_stack(base, size, flags) {
                        return Err(invalid);
                    }
                    // Checked above: flags is 0 or DISABLED.
                    record.stack = (base, size, flags as u32);
                }
                tag::LINUX => {
                    let [set_child_tid, clear_child_tid, robust_list, robust_len] =
                        field.words::<4>()?;
                    if !check::robust_len(robust_len) {
                        return Err(invalid);
                    }
                    record.linux =
                        Linux { set_child_tid, clear_child_tid, robust_list, robust_len };
                }
                tag::SECCOMP => {
                    record.seccomp = Seccomp::read(&field)?;
                    has_seccomp = true;
                }
                tag::SCHEDULING => {
                    let [policy, priority, nice] = field.words::<3>()?;
                    if !check::scheduling(policy, priority, nice as i64) {
                        return Err(invalid);
                    }
                    // Checked above: each fits.
                    record.scheduling = Some(Scheduling {
                        policy: policy as u32,
                        priority: priority as u8,
                        nice: nice as i64 as i8,
                    });
                }
                tag::TRAP => {
                    let [signal, vector, error, address] = field.words::<4>()?;
                    if !u32::try_from(signal).is_ok_and(valid) || vector > 0xff {
                        return Err(invalid);
                    }
                    record.trap = Some(Trap { signal: signal as u32, vector, error, address });
                }
                tag::RESTART_DEADLINE => {
                    let [asked_ns, monotonic_ns] = field.words::<2>()?;
                    // A wait of no time ends before a signal can cut it.
                    if asked_ns == 0 {
                        return Err(invalid);
                    }
                    record.deadline = Some(Deadline { asked_ns, monotonic_ns });
                }
                tag::VDSO_FRAMES => record.vdso_frames = field.u32()?,
                tag::AFFINITY => {
                    if field.value.is_empty() || !field.value.len().is_multiple_of(8) {
                        return Err(RecordError::Size(field.tag));
                    }
                    record.affinity = Some(field.value);
                }
                other => return Err(RecordError::Tag(other)),
            }
            Ok(())
        })?;
        if record.number == 0 {
            return Err(RecordError::Missing(tag::NUMBER));
        }
        if !has_registers {
            return Err(RecordError::Missing(tag::REGISTERS));
        }
        if !has_seccomp {
            return Err(RecordError::Missing(tag::SECCOMP));
        }
        if record.restart.is_some()
            && !check::restart(record.registers[check::RIP], u64::from(record.no_handler()))
        {
            return Err(RecordError::Invalid(tag::RESTART));
        }
        // Only a call that runs again when no handler runs keeps an end:
        // a handler makes it fail with EINTR.
        if record.deadline.is_some() && !record.no_handler() {
            return Err(RecordError::Invalid(tag::RESTART_DEADLINE));
        }
        Ok(record)
    }

    /// Whether its restart waits for no handler: for the check against
    /// its instruction pointer.
    fn no_handler(&self) -> bool {
        self.restart.is_some_and(|restart| restart.no_handler)
    }

    /// The signals pending for the thread alone, in the order they were
    /// written.
    pub fn pending(&self) -> impl Iterator<Item = Signal> + 'a {
        read(self.bytes, RecordKind::Thread)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|field| field.tag == tag::PENDING)
            .filter_map(|field| Signal::read(&field).ok())
    }

    /// The CPUs it asked to run on, 64 to a word, if the record has them.
    pub fn affinity(&self) -> Option<impl Iterator<Item = u64> + 'a> {
        let bytes = self.affinity?;
        Some(bytes.as_chunks::<8>().0.iter().map(|word| u64::from_le_bytes(*word)))
    }
}

/// Writes a thread's restart as the [`tag::RESTART`] entry.
pub fn write_restart(writer: &mut Writer<'_>, restart: &Restart) {
    let &Restart { call, no_handler } = restart;
    let mut words = [0u64; 12];
    words[..11].copy_from_slice(&call);
    words[11] = u64::from(no_handler);
    writer.words(tag::RESTART, &words);
}

/// Writes a thread's masks as the [`tag::MASKS`] entry.
pub fn write_masks(writer: &mut Writer<'_>, mask: u64, saved_mask: Option<u64>) {
    writer.words(tag::MASKS, &[mask, u64::from(saved_mask.is_some()), saved_mask.unwrap_or(0)]);
}

/// Writes a thread's trap as the [`tag::TRAP`] entry.
pub fn write_trap(writer: &mut Writer<'_>, trap: &Trap) {
    let &Trap { signal, vector, error, address } = trap;
    writer.words(tag::TRAP, &[u64::from(signal), vector, error, address]);
}
