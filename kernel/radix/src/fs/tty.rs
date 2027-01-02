// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Terminals (Phase 8, radix-terminal(2)): pseudo-terminals, and the
//! controlling terminal of a session.
//!
//! A pseudo-terminal ([`Tty`]) is a line discipline (`radix_tty::Ldisc`)
//! between two sides. What is written to the master is typed: edited into
//! lines, echoed, and turned into signals for the foreground process
//! group. What programs write to the terminal (`/devices/pts/N`) goes through
//! output processing to the master's reads. Opening `/devices/ptmx` makes one
//! ([`Ptmx`]) and gives the opener its master; `/devices/pts/N` appears until
//! the master goes, which hangs the terminal up.
//!
//! Each open of either side is a node of its own ([`Handle`]), so the
//! terminal counts how many descriptions each side has: a master read
//! fails with io once the terminal is no longer open, and a terminal read
//! finds the end of the file once the master has gone.
//!
//! A terminal may be the controlling terminal of one session: the one
//! whose leader opened it first without `no_terminal` while it had none,
//! or asked for it (SET_CONTROLLING). The terminal keeps its session and
//! foreground process group; each process keeps the terminal its session
//! had when it looked (`PosixState::terminal`), which forks inherit. A
//! process of the session in a background process group that reads from
//! it gets SIGTTIN, and one that writes to it with TOSTOP, or changes its
//! settings, SIGTTOU, as `radix-posix(7)` describes; `/devices/tty` opens the
//! caller's controlling terminal. When the session leader ends, or the
//! master goes, the foreground process group gets SIGHUP (and SIGCONT)
//! and the terminal belongs to no session.
//!
//! A serial line (Phase 11g, ADR 0246) is a terminal whose master is its
//! driver in the kernel ([`make_line`]): a USB serial port's, which gives
//! what the line received as typing ([`Tty::line_give`]), takes what
//! programs wrote to send it ([`Tty::line_take`]) and says when it has
//! handed that to the line ([`Tty::line_sent`]), which a drain
//! (`tcdrain`) waits for (ADR 0909), and sets the line as the terminal's
//! settings say ([`Tty::line_settings`]). Its node is
//! `/devices/ttyACM0` or `/devices/ttyUSB0`, as Linux names it, and it
//! starts at 9600 baud with CLOCAL, as Linux's serial ports do. A PC's own
//! serial ports are `/devices/ttyS0` and on (ADRs 0318 and 0480,
//! `crate::serial`), which keep the line the kernel log runs them at,
//! 115200 baud or their `console=` line. The terminal wakes its
//! driver whenever something changes; when the device goes, the node
//! goes, and the terminal hangs up as when a master goes
//! ([`Tty::line_gone`]).
//!
//! A terminal has an owner and a mode, as Linux's devpts gives its nodes
//! (ADR 0066): a pseudo-terminal is its maker's, mode 0600, so that nobody
//! else opens it by its name and reads what is typed there. Either side
//! changes them, and a program that made it for someone else, as sshd(8)
//! does for who signs in, has it given to them. A PC's own serial ports
//! and a virtio console's are root's until someone signs in there; a port
//! on USB is for whoever plugged it in, anyone's.
//!
//! Lock order: a terminal's state, then the process tree. Signals are sent
//! with neither held.

use alloc::sync::Weak;
use alloc::vec::Vec;
use core::any::Any;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_abi::Status;
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::process::ProcessState;
use radix_abi::signal::{SIGCONT, SIGHUP, SIGINT, SIGQUIT, SIGTSTP, SIGTTIN, SIGTTOU, SIGWINCH};
use radix_abi::terminal::{self as abi, TOSTOP, WindowSize};
use radix_hal::UserMode;
use radix_mm::Kmalloc;
use radix_sync::Mutex;
use radix_tty::numbers::{self, Place};
use radix_tty::{LINUX_TERMIOS2_SIZE, Ldisc, Received, Ring, Settings, TERMIOS_SIZE, termios_size};
use radix_vfs::owners::OwnerRecord;
use radix_vfs::synthetic::FixedDir;
use radix_vfs::{
    Access, AccessChange, In, KArc, Kind, Node, NodeRef, Out, Setting, Stat, mem, next_id,
};

use crate::Arch;
use crate::sched::{self, wait};
use crate::user::UserThread;
use crate::user::posix::poll::Polled;
use crate::user::posix::signal::{Restart, interrupted};
use crate::user::posix::{self, poll};
use crate::user::process::ProcessRef;

use super::shm::RecordCell;

/// A terminal, shared.
pub type TtyRef = KArc<Tty>;

/// The input a terminal holds, typed and not read: Linux's 4 KiB.
const INPUT: usize = 4096;

/// The output a terminal holds for its master.
const OUTPUT: usize = 16384;

/// The room in the output that makes the terminal side writable for
/// `poll`: Linux's WAKEUP_CHARS.
const WRITE_ROOM: usize = 256;

/// The most pseudo-terminals of one folder at once: its numbers are below
/// this. The machine's in all folders together are bounded too
/// ([`numbers::may_make`]).
const MAX_PTYS: usize = 256;

/// The mode of a terminal that is its owner's alone. Linux adds the write
/// bit of its `tty` group, which Dukovo has none of.
pub const OWN_MODE: u16 = 0o600;

/// The mode of a terminal anyone may open: a serial port on USB.
pub const SHARED_MODE: u16 = 0o666;

/// How many pseudo-terminals the machine has, in all its folders.
static PTYS: AtomicUsize = AtomicUsize::new(0);

/// A pseudo-terminal.
pub struct Tty {
    /// N, of `/devices/pts/N`: a restore may give it another
    /// ([`Tty::take_number`]).
    number: AtomicU32,
    /// The folder of terminals it is in; none for a serial line.
    instance: Option<InstanceRef>,
    /// The node number `/devices/pts/N` shows.
    id: u64,
    /// Whose it is and who may open it, which its node and both its sides
    /// show and change.
    access: Mutex<Access>,
    /// What it shows of that through a user map (ADR 0632).
    record: RecordCell,
    state: Mutex<State>,
    /// Whether `poll` finds the terminal side readable, how many bytes a
    /// read could take, whether typing would be taken, and whether output
    /// is stopped, as the line discipline says, for the waits.
    input_ready: AtomicBool,
    input_pending: AtomicUsize,
    input_room: AtomicBool,
    output_stopped: AtomicBool,
    /// How many bytes of output wait for the master.
    output_len: AtomicUsize,
    /// How many descriptions of the master and of the terminal are open,
    /// and whether the terminal ever was.
    masters: AtomicU32,
    slaves: AtomicU32,
    opened: AtomicBool,
    /// Whether a restore gave it a checkpoint's state: through one side's
    /// record, once ([`Tty::restore`]).
    restored: AtomicBool,
    /// The session it controls (0: none) and that session's foreground
    /// process group.
    session: AtomicU64,
    foreground: AtomicU64,
    /// Its pollers, on either side.
    polled: Polled,
    /// If it is a serial line, what its driver needs.
    line: Option<LineSide>,
}

/// What a serial line's terminal keeps for its driver.
struct LineSide {
    /// Its node's name in `/devices`.
    name: radix_klog::TextBuf<16>,
    /// Wakes the driver, with its argument.
    wake: fn(usize),
    argument: usize,
    /// Counts the changes of the settings.
    generation: AtomicU64,
    /// Bytes the driver took ([`Tty::line_take`]) and has not handed to
    /// the line yet ([`Tty::line_sent`]), which a drain waits for.
    unsent: AtomicUsize,
}

/// A terminal's state.
struct State {
    ldisc: Ldisc<Vec<u8, Kmalloc>>,
    output: Ring<Vec<u8, Kmalloc>>,
    window: [u16; 4],
    /// `/devices/pts/N` may not be opened (SET_PTY_LOCK).
    locked: bool,
}

/// A folder of pseudo-terminals, as Linux's devpts: the machine's
/// `/devices/pts`, or one of a container's own (radix-directory(2)'s
/// `pts_instance`, ADR 0957), whose `ptmx` numbers its terminals among its
/// own alone, from 0.
///
/// The folder holds its `ptmx` and an entry for each terminal; the
/// `ptmx` and each terminal hold the instance, which holds the folder
/// weakly, so it all goes with the last capability to the folder or to
/// anything in it.
pub struct Instance {
    /// Its folder.
    dir: Weak<FixedDir, Kmalloc>,
    /// Its terminals, by number.
    ptys: Mutex<Vec<Weak<Tty, Kmalloc>, Kmalloc>>,
    /// Whether it is the machine's own `/devices/pts`, which may take the
    /// terminals no container's folder can ([`numbers::RESERVE`]).
    reserved: bool,
}

/// A folder of pseudo-terminals, shared.
type InstanceRef = KArc<Instance>;

fn heap() -> Kmalloc {
    radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP)
}

/// A buffer of `len` zero bytes.
fn buffer(len: usize) -> Option<Vec<u8, Kmalloc>> {
    let mut bytes = Vec::new_in(heap());
    bytes.try_reserve_exact(len).ok()?;
    while bytes.len() < len {
        // Room was reserved above.
        let _ = bytes.push_within_capacity(0);
    }
    Some(bytes)
}

/// When a request that sets the settings takes effect.
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    /// At once.
    Now,
    /// Once what was written has been sent.
    Sent,
    /// Then too, and the input not read yet is dropped.
    SentAndFlushed,
}

/// The status of a terminal that has hung up.
fn hung_up() -> Status {
    FileError::Io.status(0)
}

impl Tty {
    fn key(&self) -> usize {
        core::ptr::from_ref::<Tty>(self) as usize
    }

    /// Something changed: the waits look again, and so do its pollers, and
    /// a serial line's driver.
    fn changed(&self) {
        self.changed_here();
        if let Some(line) = &self.line {
            (line.wake)(line.argument);
        }
    }

    /// Something changed that a serial line's driver did: the waits and
    /// the pollers look again.
    fn changed_here(&self) {
        wait::wake_all(self.key());
        self.polled.changed();
    }

    /// Updates the atomics the waits read, with the state locked.
    fn mirror(&self, state: &State) {
        self.input_ready.store(state.ldisc.ready(), Ordering::Release);
        self.input_pending.store(state.ldisc.pending(), Ordering::Release);
        self.input_room.store(state.ldisc.has_room(), Ordering::Release);
        self.output_stopped.store(state.ldisc.output_stopped, Ordering::Release);
        self.output_len.store(state.output.len(), Ordering::Release);
    }

    /// Whether the terminal side was opened and is open no more.
    fn closed(&self) -> bool {
        self.opened.load(Ordering::Acquire) && self.slaves.load(Ordering::Acquire) == 0
    }

    /// Whose it is, and its mode.
    fn access(&self) -> Access {
        *self.access.lock()
    }

    fn set_access(&self, change: &AccessChange) {
        let mut access = self.access.lock();
        *access = change.apply(*access);
    }

    /// What it shows through a user map. The record says what a node is
    /// too, and one that says a device opens for nobody through a map: that
    /// is for the devices of a container's image, and a terminal is one its
    /// folder made.
    fn owner_record(&self) -> Option<OwnerRecord> {
        self.record.shown().map(|record| OwnerRecord { kind: None, ..record })
    }

    /// Its node's number, which names it in a checkpoint's records.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// N, of its `/devices/pts/N`.
    pub fn number(&self) -> u32 {
        self.number.load(Ordering::Acquire)
    }

    /// The session it controls, 0 for none.
    pub fn session(&self) -> u64 {
        self.session.load(Ordering::Acquire)
    }

    /// Its session's foreground process group, 0 for none.
    pub fn foreground(&self) -> u64 {
        self.foreground.load(Ordering::Acquire)
    }

    /// The events `poll` finds on a side of it, as Linux's: the terminal
    /// side is readable when the line discipline says so
    /// (`Ldisc::ready`) and writable while output is not stopped and the
    /// master's output has room, and once the master has gone, readable,
    /// writable, in error and hung up at once. The master is readable
    /// while output waits, writable while typing would be taken, and hung
    /// up (and writable, typing then going nowhere) once the terminal,
    /// opened before, is open no more.
    pub fn events(&self, master: bool) -> u16 {
        let mut events = 0;
        if master {
            if self.output_len.load(Ordering::Acquire) > 0 {
                events |= poll::READABLE;
            }
            if self.closed() {
                events |= poll::HANG_UP | poll::WRITABLE;
            } else if self.input_room.load(Ordering::Acquire) {
                events |= poll::WRITABLE;
            }
        } else if self.masters.load(Ordering::Acquire) == 0 {
            events = poll::READABLE | poll::WRITABLE | poll::ERROR | poll::HANG_UP;
        } else {
            if self.input_ready.load(Ordering::Acquire) {
                events |= poll::READABLE;
            }
            if !self.output_stopped.load(Ordering::Acquire)
                && self.output_len.load(Ordering::Acquire) + WRITE_ROOM <= OUTPUT
            {
                events |= poll::WRITABLE;
            }
        }
        events
    }

    /// Sends `signal` to its foreground process group, if it has one.
    fn signal_foreground(&self, signal: u32) {
        let group = self.foreground.load(Ordering::Acquire);
        if group != 0 && self.session() != 0 {
            let info = radix_posix::signal::Info {
                code: radix_posix::signal::SI_KERNEL,
                errno: 0,
                pid: 0,
                status: 0,
            };
            posix::signal::send_group(group, signal, info);
        }
    }

    /// Hangs it up: its foreground process group gets SIGHUP and SIGCONT,
    /// and it controls no session.
    fn hang_up(&self) {
        if self.session() == 0 {
            return;
        }
        self.signal_foreground(SIGHUP);
        self.signal_foreground(SIGCONT);
        self.session.store(0, Ordering::Release);
        self.foreground.store(0, Ordering::Release);
        self.changed();
    }

    /// The leader of session `session` has ended: if it controlled this
    /// terminal, the terminal hangs up.
    pub fn leader_exited(&self, session: u64) {
        if self.session() == session {
            self.hang_up();
        }
    }

    /// `process` opened the terminal without `no_terminal`: if it leads a
    /// session with no controlling terminal and the terminal controls none,
    /// it becomes that session's.
    pub fn opened_by(this: &TtyRef, process: &ProcessRef) {
        let _ = Self::make_controlling(this, process);
    }

    /// Makes the terminal the controlling terminal of `process`'s session,
    /// which `process` must lead, with no controlling terminal yet; if it
    /// already is that, nothing changes, as on Linux.
    fn make_controlling(this: &TtyRef, process: &ProcessRef) -> Result<(), Status> {
        let (pid, group, session) = posix::ids_of(process)?;
        if pid != session {
            return Err(Kernel::NotPermitted.status(0));
        }
        let mut posix = process.posix.lock();
        let current = posix.terminal.as_ref().filter(|tty| tty.session() == session);
        if let Some(tty) = current {
            return if KArc::ptr_eq(tty, this) {
                Ok(())
            } else {
                Err(Kernel::NotPermitted.status(0))
            };
        }
        // Claimed in one step, so that of two session leaders asking for
        // the same terminal at once, one fails.
        if this.session.compare_exchange(0, session, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return Err(Kernel::NotPermitted.status(0));
        }
        this.foreground.store(group, Ordering::Release);
        posix.terminal = Some(this.clone());
        Ok(())
    }

    /// The caller's relation to it: `None` if it is not the caller's
    /// controlling terminal; otherwise whether the caller is in its
    /// foreground process group, and its own group.
    fn relation(&self, process: &ProcessRef) -> Option<(bool, u64)> {
        let session = self.session();
        if session == 0 {
            return None;
        }
        let (_, group, mine) = posix::ids_of(process).ok()?;
        (mine == session).then(|| (self.foreground.load(Ordering::Acquire) == group, group))
    }

    /// Its foreground process group, by its machine number, as `process` asks
    /// for it: on the terminal side only of its controlling terminal
    /// (not_terminal otherwise), on the `master` side of any.
    pub fn foreground_for(&self, master: bool, process: &ProcessRef) -> Result<u64, Status> {
        self.told_to(master, process)?;
        Ok(self.foreground())
    }

    /// The session it controls, by its machine number, as
    /// [`Tty::foreground_for`] gives the group.
    pub fn session_for(&self, master: bool, process: &ProcessRef) -> Result<u64, Status> {
        self.told_to(master, process)?;
        Ok(self.session())
    }

    /// Whether `process` may be told what it controls.
    fn told_to(&self, master: bool, process: &ProcessRef) -> Result<(), Status> {
        if master || self.relation(process).is_some() {
            return Ok(());
        }
        Err(Kernel::NotTerminal.status(0))
    }

    /// Puts the process group whose machine number `group` gives, one of the
    /// session, in the foreground, for `user`'s thread, whose controlling
    /// terminal it must be (not_terminal otherwise). `group` is asked after
    /// job control has let the thread change the terminal, as on Linux.
    pub fn set_foreground<E: From<Status>>(
        &self,
        user: &UserThread,
        group: impl FnOnce() -> Result<u64, E>,
    ) -> Result<(), E> {
        self.told_to(false, &user.process)?;
        self.job_control(user, SIGTTOU)?;
        let group = group()?;
        if !posix::group_in_session(group, self.session()) {
            return Err(Kernel::NotPermitted.status(0).into());
        }
        self.foreground.store(group, Ordering::Release);
        Ok(())
    }

    /// Job control: `user`'s thread may read (`signal` SIGTTIN) or write
    /// or change it (SIGTTOU) only from the foreground; from the
    /// background its process group gets the signal, and the call runs
    /// again once it continues.
    fn job_control(&self, user: &UserThread, signal: u32) -> Result<(), Status> {
        match self.relation(&user.process) {
            None | Some((true, _)) => Ok(()),
            Some((false, group)) => posix::signal::job_control(user, group, signal),
        }
    }

    /// The terminal side's read: in canonical mode a line. Otherwise, as
    /// POSIX's four cases go on Linux: with VMIN, until VMIN bytes have
    /// come (or as many as asked for), or with VTIME too, until VTIME has
    /// passed since the last byte once one came; with VTIME alone, what
    /// comes within VTIME; with neither, what there is.
    fn read(
        &self,
        user: &UserThread,
        out: &mut dyn Out,
        non_blocking: bool,
    ) -> Result<usize, Status> {
        self.job_control(user, SIGTTIN)?;
        let want = out.len();
        if want == 0 {
            return Ok(0);
        }
        let mut got = 0;
        let mut deadline = None;
        loop {
            {
                let mut state = self.state.lock();
                let (min, time) = state.ldisc.settings.min_time();
                let tenths = |time: u8| sched::now_ns() + u64::from(time) * 100_000_000;
                if state.ldisc.settings.canonical() {
                    // Settings changed under a read that has bytes already.
                    if got > 0 {
                        return Ok(got);
                    }
                    if state.ldisc.ready() {
                        let mut at = 0;
                        let read = state.ldisc.read_with(want, &mut |run| {
                            out.put(at, run)?;
                            at += run.len();
                            Ok::<(), radix_vfs::Error>(())
                        });
                        self.mirror(&state);
                        drop(state);
                        self.changed();
                        return read.map_err(super::status);
                    }
                } else if state.ldisc.pending() > 0 {
                    let mut at = got;
                    let read = state.ldisc.read_with(want - got, &mut |run| {
                        out.put(at, run)?;
                        at += run.len();
                        Ok::<(), radix_vfs::Error>(())
                    });
                    self.mirror(&state);
                    drop(state);
                    self.changed();
                    match read {
                        Ok(n) => got += n,
                        Err(_) if got > 0 => return Ok(got),
                        Err(err) => return Err(super::status(err)),
                    }
                    let enough = if min == 0 { 1 } else { usize::from(min).min(want) };
                    if got >= enough {
                        return Ok(got);
                    }
                    // With VMIN, VTIME runs again from each byte.
                    if time > 0 {
                        deadline = Some(tenths(time));
                    }
                    continue;
                } else if min == 0 {
                    // VTIME alone runs from the read's start; with neither,
                    // there is nothing to wait for.
                    if time == 0 || deadline.is_some_and(|d| sched::now_ns() >= d) {
                        return Ok(got);
                    }
                    deadline.get_or_insert_with(|| tenths(time));
                } else if deadline.is_some_and(|d| sched::now_ns() >= d) {
                    // VMIN and VTIME: no byte came for VTIME.
                    return Ok(got);
                }
            }
            if self.masters.load(Ordering::Acquire) == 0 {
                return Ok(got);
            }
            if non_blocking {
                return if got > 0 { Ok(got) } else { Err(Kernel::WouldBlock.status(0)) };
            }
            let ready = || {
                self.input_ready.load(Ordering::Acquire)
                    || self.input_pending.load(Ordering::Acquire) > 0
                    || self.masters.load(Ordering::Acquire) == 0
                    || sched::interrupted()
            };
            match deadline {
                Some(deadline) => {
                    wait::wait_until_or_timeout(self.key(), "terminal read", deadline, ready);
                }
                None => wait::wait_until(self.key(), "terminal read", ready),
            }
            if sched::interrupted() {
                if got > 0 {
                    return Ok(got);
                }
                if !self.input_ready.load(Ordering::Acquire)
                    && self.input_pending.load(Ordering::Acquire) == 0
                {
                    return Err(interrupted(Restart::Always));
                }
            }
        }
    }

    /// The terminal side's write: processed for the screen, into the
    /// master's output.
    fn write(&self, user: &UserThread, data: &dyn In, non_blocking: bool) -> Result<usize, Status> {
        if self.state.lock().ldisc.settings.lflag & TOSTOP != 0 {
            self.job_control(user, SIGTTOU)?;
        }
        let total = data.len();
        let mut done = 0;
        let mut chunk = [0u8; 256];
        while done < total {
            if self.masters.load(Ordering::Acquire) == 0 {
                return if done > 0 { Ok(done) } else { Err(hung_up()) };
            }
            let n = (total - done).min(chunk.len());
            data.get(done, &mut chunk[..n]).map_err(super::status)?;
            let taken = {
                let mut state = self.state.lock();
                let State { ldisc, output, .. } = &mut *state;
                let room = output.free();
                let taken = if ldisc.output_stopped {
                    0
                } else {
                    ldisc.output(&chunk[..n], room, &mut |run| {
                        output.push(run);
                    })
                };
                self.mirror(&state);
                taken
            };
            if taken > 0 {
                done += taken;
                self.changed();
                continue;
            }
            if non_blocking {
                return if done > 0 { Ok(done) } else { Err(Kernel::WouldBlock.status(0)) };
            }
            // Until output may go on (^Q, or tcflow) and has room.
            wait::wait_until(self.key(), "terminal write", || {
                (!self.output_stopped.load(Ordering::Acquire)
                    && self.output_len.load(Ordering::Acquire) + 2 <= OUTPUT)
                    || self.masters.load(Ordering::Acquire) == 0
                    || sched::interrupted()
            });
            if sched::interrupted() {
                return if done > 0 { Ok(done) } else { Err(interrupted(Restart::Always)) };
            }
        }
        Ok(done)
    }

    /// The master's read: the terminal's output.
    fn master_read(&self, out: &mut dyn Out, non_blocking: bool) -> Result<usize, Status> {
        let want = out.len();
        loop {
            {
                let mut state = self.state.lock();
                if !state.output.is_empty() {
                    let mut at = 0;
                    let read = state.output.read_with(want, &mut |run| {
                        out.put(at, run)?;
                        at += run.len();
                        Ok::<(), radix_vfs::Error>(())
                    });
                    self.mirror(&state);
                    drop(state);
                    self.changed();
                    return read.map_err(super::status);
                }
            }
            if self.opened.load(Ordering::Acquire) && self.slaves.load(Ordering::Acquire) == 0 {
                return Err(hung_up());
            }
            if non_blocking {
                return Err(Kernel::WouldBlock.status(0));
            }
            wait::wait_until(self.key(), "terminal output", || {
                self.output_len.load(Ordering::Acquire) > 0
                    || (self.opened.load(Ordering::Acquire)
                        && self.slaves.load(Ordering::Acquire) == 0)
                    || sched::interrupted()
            });
            if sched::interrupted() && self.output_len.load(Ordering::Acquire) == 0 {
                return Err(interrupted(Restart::Always));
            }
        }
    }

    /// The master's write: typing. Signal characters send their signals
    /// to the foreground process group, unless a confined process types
    /// them, which signals nobody (ADR 1400). Typing the terminal has no room
    /// for (`Ldisc::receive`) waits for a read there to make some, as on
    /// Linux; `non_blocking`, the write stops there, failing with
    /// would_block if it took nothing. Once the terminal side, opened
    /// before, is open no more, such typing goes nowhere.
    fn master_write(&self, data: &dyn In, non_blocking: bool) -> Result<usize, Status> {
        let total = data.len();
        let mut done = 0;
        let mut chunk = [0u8; 256];
        while done < total {
            let n = (total - done).min(chunk.len());
            data.get(done, &mut chunk[..n]).map_err(super::status)?;
            let mut signals = [0u32; 4];
            let mut count = 0;
            let mut taken = 0;
            {
                let mut state = self.state.lock();
                let closed = self.closed();
                let State { ldisc, output, .. } = &mut *state;
                for &byte in &chunk[..n] {
                    match ldisc.receive(byte, &mut |echo| {
                        output.push(echo);
                    }) {
                        Received::Full if !closed => break,
                        Received::Signal(signal) => {
                            signals[count] = signal;
                            count += 1;
                        }
                        _ => {}
                    }
                    taken += 1;
                    // The rest after the signals are sent.
                    if count == signals.len() {
                        break;
                    }
                }
                self.mirror(&state);
            }
            if taken > 0 {
                self.changed();
                if count > 0 && !typist_is_confined() {
                    for &signal in &signals[..count] {
                        debug_assert!(matches!(signal, SIGINT | SIGQUIT | SIGTSTP));
                        self.signal_foreground(signal);
                    }
                }
                done += taken;
                continue;
            }
            if non_blocking {
                return if done > 0 { Ok(done) } else { Err(Kernel::WouldBlock.status(0)) };
            }
            wait::wait_until(self.key(), "terminal input", || {
                self.input_room.load(Ordering::Acquire) || self.closed() || sched::interrupted()
            });
            if sched::interrupted() {
                return if done > 0 { Ok(done) } else { Err(interrupted(Restart::Always)) };
            }
        }
        Ok(done)
    }

    /// A request of radix-file(2)'s `control`, from `user`'s thread, on the
    /// master side or the terminal side.
    fn control(
        this: &TtyRef,
        master: bool,
        user: &UserThread,
        request: u32,
        argument: u64,
        buffer: u64,
        size: u64,
    ) -> Result<u64, Status> {
        let word_in = || -> Result<u32, Status> {
            let mut bytes = [0u8; 4];
            if size < 4 || !Arch::copy_from_user(&mut bytes, buffer) {
                return Err(Kernel::BadAddress.status(0));
            }
            Ok(u32::from_le_bytes(bytes))
        };
        let put = |bytes: &[u8]| -> Result<u64, Status> {
            if size < bytes.len() as u64 || !Arch::copy_to_user(buffer, bytes) {
                return Err(Kernel::BadAddress.status(0));
            }
            Ok(0)
        };
        let process = &user.process;
        // A terminal that a confined process holds is there to be read and
        // written: the other requests signal processes, tell their numbers
        // or change what they see (ADR 1400).
        if process.confinement().confined()
            && !matches!(
                request,
                abi::GET_ATTRIBUTES
                    | abi::GET_LINUX_ATTRIBUTES
                    | abi::GET_WINDOW_SIZE
                    | abi::READABLE
                    | abi::DRAIN
            )
        {
            return Err(Kernel::NotPermitted.status(0));
        }
        match request {
            // A whole `struct termios`, or Linux's kernel one (its start).
            abi::GET_ATTRIBUTES => {
                let Some(length) = termios_size(size) else {
                    return Err(Kernel::BadAddress.status(0));
                };
                let bytes = this.state.lock().ldisc.settings.to_bytes();
                put(&bytes[..length])
            }
            // Linux's kernel one with the speeds in bits per second.
            abi::GET_LINUX_ATTRIBUTES => {
                let bytes = this.state.lock().ldisc.settings.to_linux();
                put(&bytes)
            }
            abi::SET_ATTRIBUTES | abi::SET_ATTRIBUTES_DRAIN | abi::SET_ATTRIBUTES_FLUSH => {
                let mut bytes = [0u8; TERMIOS_SIZE];
                let Some(length) = termios_size(size) else {
                    return Err(Kernel::BadAddress.status(0));
                };
                if !Arch::copy_from_user(&mut bytes[..length], buffer) {
                    return Err(Kernel::BadAddress.status(0));
                }
                let when = match request {
                    abi::SET_ATTRIBUTES => When::Now,
                    abi::SET_ATTRIBUTES_DRAIN => When::Sent,
                    _ => When::SentAndFlushed,
                };
                this.set_attributes(user, master, when, |old| old.with(&bytes[..length]))
            }
            abi::SET_LINUX_ATTRIBUTES
            | abi::SET_LINUX_ATTRIBUTES_DRAIN
            | abi::SET_LINUX_ATTRIBUTES_FLUSH => {
                let mut bytes = [0u8; LINUX_TERMIOS2_SIZE];
                if size < bytes.len() as u64 || !Arch::copy_from_user(&mut bytes, buffer) {
                    return Err(Kernel::BadAddress.status(0));
                }
                let when = match request {
                    abi::SET_LINUX_ATTRIBUTES => When::Now,
                    abi::SET_LINUX_ATTRIBUTES_DRAIN => When::Sent,
                    _ => When::SentAndFlushed,
                };
                this.set_attributes(user, master, when, |old| old.with_linux(&bytes))
            }
            abi::FLOW => {
                let mut state = this.state.lock();
                match argument {
                    0 => state.ldisc.output_stopped = true,
                    1 => state.ldisc.output_stopped = false,
                    2 | 3 => {}
                    _ => return Err(Kernel::InvalidArgument.status(1)),
                }
                this.mirror(&state);
                drop(state);
                this.changed();
                Ok(0)
            }
            abi::DRAIN => {
                if !master {
                    this.job_control(user, SIGTTOU)?;
                }
                // As Linux's TCSBRK, which a signal ends for good.
                this.drain(Restart::Never).map(|()| 0)
            }
            abi::FLUSH => {
                let mut state = this.state.lock();
                match argument {
                    0 => state.ldisc.flush_input(),
                    1 => state.output.clear(),
                    2 => {
                        state.ldisc.flush_input();
                        state.output.clear();
                    }
                    _ => return Err(Kernel::InvalidArgument.status(1)),
                }
                this.mirror(&state);
                drop(state);
                this.changed();
                Ok(0)
            }
            abi::SET_CONTROLLING => Tty::make_controlling(this, process).map(|()| 0),
            abi::GET_FOREGROUND => {
                put(&(this.foreground_for(master, process)? as u32).to_le_bytes())
            }
            abi::SET_FOREGROUND => {
                this.set_foreground(user, || word_in().map(u64::from)).map(|()| 0)
            }
            abi::GET_WINDOW_SIZE => {
                let window = this.state.lock().window;
                let mut bytes = [0u8; WindowSize::SIZE];
                for (i, value) in window.iter().enumerate() {
                    bytes[2 * i..2 * i + 2].copy_from_slice(&value.to_le_bytes());
                }
                put(&bytes)
            }
            abi::SET_WINDOW_SIZE => {
                let mut bytes = [0u8; WindowSize::SIZE];
                if size < WindowSize::SIZE as u64 || !Arch::copy_from_user(&mut bytes, buffer) {
                    return Err(Kernel::BadAddress.status(0));
                }
                let window: [u16; 4] =
                    core::array::from_fn(|i| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]));
                let changed = {
                    let mut state = this.state.lock();
                    core::mem::replace(&mut state.window, window) != window
                };
                if changed {
                    this.signal_foreground(SIGWINCH);
                }
                Ok(0)
            }
            abi::READABLE => {
                let state = this.state.lock();
                let pending = if master { state.output.len() } else { state.ldisc.pending() };
                drop(state);
                put(&(pending as u32).to_le_bytes())
            }
            abi::DETACH => {
                if this.relation(process).is_none() {
                    return Err(Kernel::NotTerminal.status(0));
                }
                let (pid, _, session) = posix::ids_of(process)?;
                process.posix.lock().terminal = None;
                if pid == session {
                    this.hang_up();
                }
                Ok(0)
            }
            abi::GET_SESSION => put(&(this.session_for(master, process)? as u32).to_le_bytes()),
            // Both sides tell, the terminal's for `ttyname`.
            // A serial line is no pseudo-terminal.
            abi::GET_PTY_NUMBER if this.line.is_none() => put(&this.number().to_le_bytes()),
            // A serial line tells its own name instead, for `ttyname`.
            abi::GET_LINE_NAME => {
                let line = this.line.as_ref().ok_or(Kernel::NotTerminal.status(0))?;
                let mut name = [0u8; abi::LINE_NAME_SIZE as usize];
                let text = line.name.as_str().as_bytes();
                let length = text.len().min(name.len());
                name[..length].copy_from_slice(&text[..length]);
                put(&name)
            }
            abi::SET_PTY_LOCK if master => {
                let lock = word_in()? != 0;
                this.state.lock().locked = lock;
                Ok(0)
            }
            _ => Err(Kernel::NotTerminal.status(0)),
        }
    }
}

/// One open of a side of a terminal: what a file description of it
/// holds.
pub struct Handle {
    tty: TtyRef,
    /// Whether it is the master side.
    pub master: bool,
}

impl Handle {
    /// The terminal.
    pub fn tty(&self) -> &TtyRef {
        &self.tty
    }

    /// What its pollers count themselves in: the terminal's, for either
    /// side.
    pub fn polled(&self) -> &Polled {
        &self.tty.polled
    }

    /// Reads, as `user`'s thread.
    pub fn read(
        &self,
        user: &UserThread,
        out: &mut dyn Out,
        non_blocking: bool,
    ) -> Result<usize, Status> {
        if self.master {
            self.tty.master_read(out, non_blocking)
        } else {
            self.tty.read(user, out, non_blocking)
        }
    }

    /// Writes, as `user`'s thread.
    pub fn write(
        &self,
        user: &UserThread,
        data: &dyn In,
        non_blocking: bool,
    ) -> Result<usize, Status> {
        if self.master {
            self.tty.master_write(data, non_blocking)
        } else {
            self.tty.write(user, data, non_blocking)
        }
    }

    /// A `control` request.
    pub fn control(
        &self,
        user: &UserThread,
        request: u32,
        argument: u64,
        buffer: u64,
        size: u64,
    ) -> Result<u64, Status> {
        Tty::control(&self.tty, self.master, user, request, argument, buffer, size)
    }

    /// The events `poll` finds.
    pub fn events(&self) -> u16 {
        self.tty.events(self.master)
    }
}

impl Drop for Tty {
    /// A pseudo-terminal is counted out of the machine's ([`PTYS`]).
    fn drop(&mut self) {
        if self.instance.is_some() {
            PTYS.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if self.master {
            if self.tty.masters.fetch_sub(1, Ordering::AcqRel) == 1 {
                // The terminal goes with its master.
                self.tty.hang_up();
                remove_entry(&self.tty);
            }
        } else {
            self.tty.slaves.fetch_sub(1, Ordering::AcqRel);
        }
        self.tty.changed();
    }
}

/// The status of a terminal's device numbered `id`, which stands for
/// device number `device`: Linux's for `/devices/tty` (5:0) and
/// `/devices/ptmx` (5:2), as devfs's own devices have theirs; 0 for
/// `pts/N`.
fn char_device(id: u64, device: u64) -> Stat {
    Stat {
        kind: Kind::CharDevice,
        size: 0,
        allocated: 0,
        id,
        created: 0,
        modified: 0,
        accessed: 0,
        changed: 0,
        links: 1,
        device,
    }
}

impl Node for Handle {
    fn stat(&self) -> Stat {
        char_device(self.tty.id, 0)
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    fn access(&self) -> Access {
        self.tty.access()
    }

    fn set_access(&self, change: &AccessChange) -> radix_vfs::Result<()> {
        self.tty.set_access(change);
        Ok(())
    }

    fn set_attribute(&self, name: &[u8], value: &[u8], how: Setting) -> radix_vfs::Result<()> {
        self.tty.record.set(name, value, how)
    }

    fn owner_record(&self) -> Option<OwnerRecord> {
        self.tty.owner_record()
    }

    fn made_by_open(&self) -> bool {
        self.master
    }

    // The kernel's own reads and writes (a ring's) go through
    // `user::files`, which knows the caller; through the node they fail.
    fn read(&self, _offset: u64, _out: &mut dyn Out) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn write(&self, _offset: u64, _data: &dyn In) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn set_size(&self, _size: u64) -> radix_vfs::Result<()> {
        Ok(())
    }

    fn poll_events(&self) -> Option<u16> {
        Some(self.events())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A new open of `tty`'s side.
fn open_side(tty: &TtyRef, master: bool) -> radix_vfs::Result<NodeRef> {
    let handle: NodeRef = mem::arc(Handle { tty: tty.clone(), master })?;
    if master {
        tty.masters.fetch_add(1, Ordering::AcqRel);
    } else {
        tty.slaves.fetch_add(1, Ordering::AcqRel);
        tty.opened.store(true, Ordering::Release);
        // A serial line's driver raises the modem lines.
        if tty.line.is_some() {
            tty.changed();
        }
    }
    Ok(handle)
}

/// `/devices/pts/N`: the terminal side of pseudo-terminal N.
struct Entry {
    tty: TtyRef,
}

impl Node for Entry {
    fn stat(&self) -> Stat {
        char_device(self.tty.id, 0)
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    fn access(&self) -> Access {
        self.tty.access()
    }

    fn set_access(&self, change: &AccessChange) -> radix_vfs::Result<()> {
        self.tty.set_access(change);
        Ok(())
    }

    fn set_attribute(&self, name: &[u8], value: &[u8], how: Setting) -> radix_vfs::Result<()> {
        self.tty.record.set(name, value, how)
    }

    fn owner_record(&self) -> Option<OwnerRecord> {
        self.tty.owner_record()
    }

    fn open(&self, _want: u16) -> radix_vfs::Result<Option<NodeRef>> {
        if self.tty.state.lock().locked || self.tty.masters.load(Ordering::Acquire) == 0 {
            return Err(radix_vfs::Error::Io);
        }
        open_side(&self.tty, false).map(Some)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `/devices/ptmx`: opening it makes a pseudo-terminal in its folder.
struct Ptmx {
    id: u64,
    instance: InstanceRef,
}

impl Node for Ptmx {
    fn stat(&self) -> Stat {
        char_device(self.id, radix_vfs::device_number(5, 2))
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    fn open(&self, _want: u16) -> radix_vfs::Result<Option<NodeRef>> {
        let tty = make(&self.instance)?;
        // Without its master, nothing would ever take the terminal's
        // `/devices/pts/N` away, and its number with it.
        open_side(&tty, true).inspect_err(|_| remove_entry(&tty)).map(Some)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `/devices/tty`: opening it opens the caller's controlling terminal.
pub struct Current(pub u64);

impl Node for Current {
    fn stat(&self) -> Stat {
        char_device(self.0, radix_vfs::device_number(5, 0))
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    fn open(&self, _want: u16) -> radix_vfs::Result<Option<NodeRef>> {
        let thread = sched::current().ok_or(radix_vfs::Error::NoDevice)?;
        let user = thread.user().ok_or(radix_vfs::Error::NoDevice)?;
        let tty = controlling(&user.process).ok_or(radix_vfs::Error::NoDevice)?;
        open_side(&tty, false).map(Some)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `process`'s controlling terminal, if its session has one.
pub fn controlling(process: &ProcessRef) -> Option<TtyRef> {
    let tty = process.posix.lock().terminal.clone()?;
    let (_, _, session) = posix::ids_of(process).ok()?;
    (tty.session() == session).then_some(tty)
}

/// The name of terminal `number` in its folder.
fn entry_name(number: u32) -> radix_klog::TextBuf<12> {
    let mut name = radix_klog::TextBuf::<12>::new();
    let _ = core::fmt::Write::write_fmt(&mut name, format_args!("{number}"));
    name
}

/// Puts `tty` in `list` at `place`, growing it with free places to reach
/// it.
fn put_at(
    list: &mut Vec<Weak<Tty, Kmalloc>, Kmalloc>,
    place: Place,
    tty: &TtyRef,
) -> radix_vfs::Result<()> {
    let number = place.number();
    if number >= list.len() {
        let more = number + 1 - list.len();
        list.try_reserve(more).map_err(|_| radix_vfs::Error::NoMemory)?;
        for _ in 0..more {
            // Room was reserved above.
            let _ = list.push_within_capacity(Weak::new_in(heap()));
        }
    }
    list[number] = KArc::downgrade(tty);
    Ok(())
}

/// Whose a pseudo-terminal made by the running program is: the name it acts
/// for, as a file it makes is, and root's with none.
fn makers() -> Access {
    let thread = sched::current();
    let name = thread.as_ref().and_then(|thread| thread.user()).map(|user| user.process.identity());
    let (owner, group) = name.map_or((0, 0), |name| (name.user, name.group));
    Access { owner, group, mode: OWN_MODE }
}

/// Whether the running program confined itself.
fn typist_is_confined() -> bool {
    let thread = sched::current();
    let user = thread.as_ref().and_then(|thread| thread.user());
    user.is_some_and(|user| user.process.confinement().confined())
}

/// Makes a pseudo-terminal in `instance`, with the lowest free number, and
/// its entry in the folder.
fn make(instance: &InstanceRef) -> radix_vfs::Result<TtyRef> {
    let pts = instance.dir.upgrade().ok_or(radix_vfs::Error::NotFound)?;
    let input = buffer(INPUT).ok_or(radix_vfs::Error::NoMemory)?;
    let output = buffer(OUTPUT).ok_or(radix_vfs::Error::NoMemory)?;
    let mut ldisc = Ldisc::new(input);
    ldisc.set(Settings::new());
    let mut list = instance.ptys.lock();
    let taken = |at: usize| list[at].strong_count() != 0;
    let place =
        numbers::lowest_free(list.len(), MAX_PTYS, taken).ok_or(radix_vfs::Error::NoSpace)?;
    let number = place.number();
    // Counted before it is made: its drop counts it out, whether it is
    // made or not.
    PTYS.try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
        numbers::may_make(count, instance.reserved).then_some(count + 1)
    })
    .map_err(|_| radix_vfs::Error::NoSpace)?;
    let tty = mem::arc(Tty {
        number: AtomicU32::new(number as u32),
        instance: Some(instance.clone()),
        id: next_id(),
        access: Mutex::new(makers()),
        record: RecordCell::new(),
        state: Mutex::new(State {
            ldisc,
            output: Ring::new(output),
            window: [24, 80, 0, 0],
            locked: false,
        }),
        input_ready: AtomicBool::new(false),
        input_pending: AtomicUsize::new(0),
        input_room: AtomicBool::new(true),
        output_stopped: AtomicBool::new(false),
        output_len: AtomicUsize::new(0),
        masters: AtomicU32::new(0),
        slaves: AtomicU32::new(0),
        opened: AtomicBool::new(false),
        restored: AtomicBool::new(false),
        session: AtomicU64::new(0),
        foreground: AtomicU64::new(0),
        polled: Polled::new(),
        line: None,
    })?;
    put_at(&mut list, place, &tty)?;
    drop(list);
    let entry: NodeRef = mem::arc(Entry { tty: tty.clone() })?;
    pts.add(entry_name(number as u32).as_str(), entry)?;
    Ok(tty)
}

/// What a checkpoint keeps of a pseudo-terminal (ADR 0957), besides its
/// input and output, which [`Tty::save`] copies.
pub struct Saved {
    /// Its node's number, which names it.
    pub id: u64,
    /// N, of its `/dev/pts/N`.
    pub number: u32,
    /// Whether its terminal side may not be opened.
    pub locked: bool,
    /// The session it controls and that session's foreground group, by
    /// machine number: 0 for none.
    pub session: u64,
    pub foreground: u64,
    /// Its window size.
    pub window: [u16; 4],
    /// Its settings, as `get_attributes` gives them.
    pub termios: [u8; TERMIOS_SIZE],
    /// Its line discipline's state.
    pub line: radix_tty::Saved,
}

/// How many bytes a terminal's input and its output hold at most: room
/// for what [`Tty::save`] copies.
pub const QUEUES: (usize, usize) = (INPUT, OUTPUT);

impl Tty {
    /// What a checkpoint keeps of it: its state, with its input copied to
    /// `input` and its output to `output`, which have room for
    /// [`QUEUES`]' bytes.
    pub fn save(
        &self,
        input: &mut Vec<u8, Kmalloc>,
        output: &mut Vec<u8, Kmalloc>,
    ) -> Result<Saved, Status> {
        let state = self.state.lock();
        if input.capacity() - input.len() < state.ldisc.input().len()
            || output.capacity() - output.len() < state.output.len()
        {
            return Err(Kernel::Busy.status(0));
        }
        fn copy(into: &mut Vec<u8, Kmalloc>) -> impl FnMut(&[u8]) -> Result<(), ()> + '_ {
            move |run| {
                for &byte in run {
                    // Room was looked for above.
                    let _ = into.push_within_capacity(byte);
                }
                Ok(())
            }
        }
        let _ = state.ldisc.input().peek_with(usize::MAX, &mut copy(input));
        let _ = state.output.peek_with(usize::MAX, &mut copy(output));
        Ok(Saved {
            id: self.id,
            number: self.number(),
            locked: state.locked,
            session: self.session(),
            foreground: self.foreground(),
            window: state.window,
            termios: state.ldisc.settings.to_bytes(),
            line: state.ldisc.saved(),
        })
    }

    /// Whether it is a pseudo-terminal as its master's open made it: no
    /// other master, its terminal side never opened, and no restore given.
    /// Only such a one takes a checkpoint's state ([`Tty::restore`]), as
    /// nobody else has seen it or can type into it.
    pub fn untouched(&self) -> bool {
        self.masters.load(Ordering::Acquire) == 1
            && !self.opened.load(Ordering::Acquire)
            && !self.restored.load(Ordering::Acquire)
    }

    /// Whether a restore has given it a checkpoint's state.
    pub fn is_restored(&self) -> bool {
        self.restored.load(Ordering::Acquire)
    }

    /// Gives it, new, what a checkpoint kept of a terminal: its settings,
    /// window, lock, input and output and line state, and the session it
    /// controls, whose processes have it as theirs again. Both sides'
    /// records carry it, and only the master's restore gives all of it, on a
    /// terminal still [`Tty::untouched`] (busy otherwise). A terminal side is
    /// opened by anyone its folder lets in, and its restore must not type
    /// into a terminal another program reads ([`Tty::restore_console`]).
    /// invalid_argument if the queues do not fit what the state says.
    pub fn restore(
        this: &TtyRef,
        saved: &Saved,
        input: &[u8],
        output: &[u8],
    ) -> Result<(), Status> {
        let invalid = Kernel::InvalidArgument.status(0);
        if this.line.is_some() || output.len() > OUTPUT {
            return Err(invalid);
        }
        let members =
            if saved.session != 0 { Some(posix::session_members(saved.session)?) } else { None };
        {
            let mut state = this.state.lock();
            if !this.untouched() || !state.ldisc.input().is_empty() || !state.output.is_empty() {
                return Err(Kernel::Busy.status(0));
            }
            let settings = Settings::from_bytes(&saved.termios);
            state.ldisc.set(settings);
            if !state.ldisc.restore(&saved.line, input) {
                return Err(invalid);
            }
            state.output.push(output);
            state.window = saved.window;
            state.locked = saved.locked;
            this.mirror(&state);
            this.restored.store(true, Ordering::Release);
        }
        if let Some(members) = members {
            this.session.store(saved.session, Ordering::Release);
            this.foreground.store(saved.foreground, Ordering::Release);
            for member in &members {
                member.posix.lock().terminal = Some(this.clone());
            }
        }
        this.changed();
        Ok(())
    }

    /// Gives a terminal whose master is no part of the checkpoint, as the
    /// new console of a restored container, what one who may read its
    /// terminal side may do to it anyway: the settings and window that
    /// `saved` has, and the control of its session, whose leader has no
    /// other terminal, by the rule for a leader that opens one
    /// (not_permitted when another session has it), with its foreground
    /// process group. What was typed or written and not read stays behind.
    /// invalid_argument if the session has no leader, and for a serial
    /// line. Once in its life: a second changes nothing.
    pub fn restore_console(this: &TtyRef, saved: &Saved) -> Result<(), Status> {
        if this.is_restored() {
            return Ok(());
        }
        if this.line.is_some() {
            return Err(Kernel::InvalidArgument.status(0));
        }
        if saved.session != 0 {
            let members = posix::session_members(saved.session)?;
            let leader = members.iter().find(|member| member.number() == saved.session);
            let leader = leader.ok_or(Kernel::InvalidArgument.status(0))?;
            Self::make_controlling(this, leader)?;
            // One that ended meanwhile no longer looks for its terminal.
            if leader.state().0 == ProcessState::Exited {
                this.leader_exited(saved.session);
                return Err(Kernel::InvalidArgument.status(0));
            }
            if posix::group_in_session(saved.foreground, saved.session) {
                this.foreground.store(saved.foreground, Ordering::Release);
            }
            for member in &members {
                member.posix.lock().terminal = Some(this.clone());
            }
        }
        {
            let mut state = this.state.lock();
            state.ldisc.set(Settings::from_bytes(&saved.termios));
            state.window = saved.window;
            this.mirror(&state);
            this.restored.store(true, Ordering::Release);
        }
        this.changed();
        Ok(())
    }

    /// Gives the pseudo-terminal, whose master a restore just opened from
    /// its folder's `ptmx`, the number `number` it had when it was
    /// checkpointed: occupied if another terminal of the folder has it, or
    /// it is past the most; invalid_argument for a serial line.
    ///
    /// The folder's entries change with the list of numbers locked, the
    /// entry for `number` first: a terminal `ptmx` makes meanwhile takes
    /// the number it leaves, and adds its entry, only once that number's
    /// entry is gone, and a failure leaves the terminal the number and
    /// entry it had.
    pub fn take_number(this: &TtyRef, number: u32) -> Result<(), Status> {
        let instance = this.instance.as_ref().ok_or(Kernel::InvalidArgument.status(0))?;
        let pts = instance.dir.upgrade().ok_or(Kernel::Gone.status(0))?;
        let old = this.number();
        if old == number {
            return Ok(());
        }
        let entry: NodeRef =
            mem::arc(Entry { tty: this.clone() }).map_err(|_| Kernel::NoMemory.status(0))?;
        let mut list = instance.ptys.lock();
        let taken = |at: usize| list[at].strong_count() != 0;
        let place = numbers::exactly(list.len(), MAX_PTYS, number as usize, taken)
            .ok_or(Kernel::Occupied.status(0))?;
        put_at(&mut list, place, this).map_err(super::status)?;
        if let Err(err) = pts.add(entry_name(number).as_str(), entry) {
            list[place.number()] = Weak::new_in(heap());
            return Err(super::status(err));
        }
        if let Some(was) = list.get_mut(old as usize) {
            *was = Weak::new_in(heap());
        }
        this.number.store(number, Ordering::Release);
        pts.remove_entry(entry_name(old).as_str());
        Ok(())
    }
}

/// The control flags a serial line starts with, as Linux's: B9600, CS8,
/// CREAD, HUPCL and CLOCAL.
pub const LINE_CFLAG: u32 = 0o15 | 0o60 | 0o200 | 0o2000 | 0o4000;

/// Makes the terminal of a serial line, whose driver is its master, and
/// its node `/devices/{name}`, with the control flags `cflag` and the
/// speed they name (as [`LINE_CFLAG`] for a USB adapter; a PC's serial
/// port keeps the line it already runs at, 115200 baud or its `console=`
/// line, ADRs 0318 and 0480), root's with the mode `mode`;
/// `wake(argument)` wakes the driver whenever the terminal changes. The
/// driver lets go of it with [`Tty::line_gone`].
pub fn make_line(
    name: &str,
    cflag: u32,
    mode: u16,
    wake: fn(usize),
    argument: usize,
) -> radix_vfs::Result<TtyRef> {
    let mut settings = Settings::new();
    settings.cflag = cflag;
    let speed = cflag & radix_tty::line::cflag::CBAUD;
    settings.ispeed = speed;
    settings.ospeed = speed;
    make_line_with(name, settings, mode, wake, argument)
}

/// [`make_line`] for a line that carries bytes as they are
/// ([`Settings::raw`]), as a program that speaks a protocol on it wants:
/// a virtio console's port (ADR 0327), which on Linux is no terminal at
/// all. A program may still change its settings. It is root's alone, as
/// Linux's are: what speaks on it speaks for the machine.
pub fn make_raw_line(
    name: &str,
    cflag: u32,
    wake: fn(usize),
    argument: usize,
) -> radix_vfs::Result<TtyRef> {
    make_line_with(name, Settings::raw(cflag), OWN_MODE, wake, argument)
}

/// [`make_line`], with the terminal's first `settings`.
fn make_line_with(
    name: &str,
    settings: Settings,
    mode: u16,
    wake: fn(usize),
    argument: usize,
) -> radix_vfs::Result<TtyRef> {
    let input = buffer(INPUT).ok_or(radix_vfs::Error::NoMemory)?;
    let output = buffer(OUTPUT).ok_or(radix_vfs::Error::NoMemory)?;
    let mut ldisc = Ldisc::new(input);
    ldisc.set(settings);
    let mut text = radix_klog::TextBuf::<16>::new();
    let _ = core::fmt::Write::write_str(&mut text, name);
    let tty = mem::arc(Tty {
        number: AtomicU32::new(u32::MAX),
        instance: None,
        id: next_id(),
        access: Mutex::new(Access { owner: 0, group: 0, mode }),
        record: RecordCell::new(),
        state: Mutex::new(State {
            ldisc,
            output: Ring::new(output),
            window: [0; 4],
            locked: false,
        }),
        input_ready: AtomicBool::new(false),
        input_pending: AtomicUsize::new(0),
        input_room: AtomicBool::new(true),
        output_stopped: AtomicBool::new(false),
        output_len: AtomicUsize::new(0),
        // The driver.
        masters: AtomicU32::new(1),
        slaves: AtomicU32::new(0),
        opened: AtomicBool::new(false),
        restored: AtomicBool::new(false),
        session: AtomicU64::new(0),
        foreground: AtomicU64::new(0),
        polled: Polled::new(),
        line: Some(LineSide {
            name: text,
            wake,
            argument,
            generation: AtomicU64::new(1),
            unsent: AtomicUsize::new(0),
        }),
    })?;
    let entry: NodeRef = mem::arc(Entry { tty: tty.clone() })?;
    super::devfs::add(name, entry)?;
    Ok(tty)
}

impl Tty {
    /// A serial line's driver: copies what programs wrote, processed for
    /// the line, to `out`, taking it from the terminal; says how much. The
    /// driver says with [`Tty::line_sent`] when it has handed those bytes
    /// to the line, which a drain waits for.
    pub fn line_take(&self, out: &mut [u8]) -> usize {
        let mut state = self.state.lock();
        let n = state.output.pop(out);
        if let Some(line) = &self.line {
            // Counted before the output shows them gone, so that a drain
            // never finds them in neither.
            line.unsent.fetch_add(n, Ordering::AcqRel);
        }
        self.mirror(&state);
        drop(state);
        if n > 0 {
            self.changed_here();
        }
        n
    }

    /// A serial line's driver: `count` of the bytes it took have gone to
    /// the line, or are lost with it; a drain waits until all have.
    pub fn line_sent(&self, count: usize) {
        let Some(line) = &self.line else { return };
        if count == 0 {
            return;
        }
        // Never fails: the update always gives a value.
        let Ok(before) = line.unsent.try_update(Ordering::AcqRel, Ordering::Acquire, |unsent| {
            Some(unsent.saturating_sub(count))
        }) else {
            return;
        };
        if before <= count {
            self.changed_here();
        }
    }

    /// Makes the settings what `change` makes of the ones there are, `when`
    /// the request says, for `user`'s thread on the master side or the
    /// terminal side: the SET_ATTRIBUTES and SET_LINUX_ATTRIBUTES requests.
    fn set_attributes(
        &self,
        user: &UserThread,
        master: bool,
        when: When,
        change: impl FnOnce(&Settings) -> Settings,
    ) -> Result<u64, Status> {
        if !master {
            self.job_control(user, SIGTTOU)?;
        }
        if when != When::Now {
            self.drain(Restart::Always)?;
        }
        let mut state = self.state.lock();
        let settings = change(&state.ldisc.settings);
        state.ldisc.set(settings);
        if when == When::SentAndFlushed {
            state.ldisc.flush_input();
        }
        if let Some(line) = &self.line {
            line.generation.fetch_add(1, Ordering::AcqRel);
        }
        self.mirror(&state);
        drop(state);
        self.changed();
        Ok(0)
    }

    /// Waits until what was written has been sent (DRAIN, and the
    /// requests that set the settings and wait for it): on a serial line,
    /// until its output is empty and its driver has handed all it took to
    /// the line, as a PC's serial port does only once the kernel log it owed
    /// from before the opening has gone (ADR 0909); on a pseudo-terminal
    /// at once, as its output is the master's to read. Fails with io once
    /// the line is gone, and with interrupted, to run again as `restart`
    /// says, when a signal came.
    fn drain(&self, restart: Restart) -> Result<(), Status> {
        let Some(line) = &self.line else { return Ok(()) };
        let sent = || {
            self.output_len.load(Ordering::Acquire) == 0 && line.unsent.load(Ordering::Acquire) == 0
        };
        let gone = || self.masters.load(Ordering::Acquire) == 0;
        wait::wait_until(self.key(), "terminal drain", || sent() || gone() || sched::interrupted());
        if sent() {
            Ok(())
        } else if gone() {
            Err(hung_up())
        } else {
            Err(interrupted(restart))
        }
    }

    /// A serial line's driver: `data` came on the line, and is typed;
    /// says how much the terminal took, which is less than all once its
    /// input is full. While the terminal is not open, what comes is
    /// dropped, as on Linux.
    pub fn line_give(&self, data: &[u8]) -> usize {
        if self.slaves.load(Ordering::Acquire) == 0 {
            return data.len();
        }
        let mut taken = 0;
        while taken < data.len() {
            let mut signals = [0u32; 4];
            let mut count = 0;
            let start = taken;
            {
                let mut state = self.state.lock();
                let State { ldisc, output, .. } = &mut *state;
                for &byte in &data[taken..] {
                    match ldisc.receive(byte, &mut |echo| {
                        output.push(echo);
                    }) {
                        Received::Full => break,
                        Received::Signal(signal) => {
                            signals[count] = signal;
                            count += 1;
                        }
                        _ => {}
                    }
                    taken += 1;
                    if count == signals.len() {
                        break;
                    }
                }
                self.mirror(&state);
            }
            if taken > start {
                // Echoes go out on the line too.
                self.changed_here();
            }
            for &signal in &signals[..count] {
                self.signal_foreground(signal);
            }
            if taken == start || count < signals.len() {
                break;
            }
        }
        taken
    }

    /// A serial line's driver: how many times the settings changed, and
    /// the control flags and output speed they now say.
    pub fn line_settings(&self) -> (u64, u32, u32) {
        let generation = self.line.as_ref().map_or(0, |l| l.generation.load(Ordering::Acquire));
        let state = self.state.lock();
        (generation, state.ldisc.settings.cflag, state.ldisc.settings.ospeed)
    }

    /// A serial line's driver: whether a program has the terminal open.
    pub fn line_open(&self) -> bool {
        self.slaves.load(Ordering::Acquire) > 0
    }

    /// A serial line's driver: whether there is output to take.
    pub fn line_output(&self) -> bool {
        self.output_len.load(Ordering::Acquire) > 0
    }

    /// A serial line's driver: the device is gone. Its node goes, and the
    /// terminal hangs up: reads find the end of the file, and writes fail.
    pub fn line_gone(&self) {
        if let Some(line) = &self.line {
            super::devfs::remove(line.name.as_str());
        }
        self.masters.store(0, Ordering::Release);
        self.hang_up();
        self.changed_here();
    }
}

/// Takes `tty`'s `/devices/pts/N` away.
fn remove_entry(tty: &Tty) {
    if let Some(pts) = tty.instance.as_ref().and_then(|instance| instance.dir.upgrade()) {
        pts.remove_entry(entry_name(tty.number()).as_str());
    }
}

/// A folder of pseudo-terminals and its `ptmx`, for `instance` to be: the
/// machine's own if `reserved`.
fn folder(reserved: bool) -> radix_vfs::Result<(KArc<FixedDir>, InstanceRef)> {
    let pts = FixedDir::new(next_id())?;
    let ptys = Mutex::new(Vec::new_in(heap()));
    let instance = mem::arc(Instance { dir: KArc::downgrade(&pts), ptys, reserved })?;
    let ptmx: NodeRef = mem::arc(Ptmx { id: next_id(), instance: instance.clone() })?;
    pts.add("ptmx", ptmx)?;
    Ok((pts, instance))
}

/// A folder of pseudo-terminals of its own, as a container's `devpts`
/// mount is on Linux (`newinstance`): its root, on a mount in no tree, for
/// a view to attach at the container's `/dev/pts`.
pub fn instance() -> radix_vfs::Result<(NodeRef, radix_vfs::mount::MountRef)> {
    let (pts, _) = folder(false)?;
    let root: NodeRef = pts;
    let fs = radix_vfs::synthetic::SyntheticFs::make(radix_vfs::FsKind::Dev, root.clone())?;
    let mount = radix_vfs::mount::Mount::apart(fs, "devpts")?;
    Ok((root, mount))
}

/// Makes `/devices/pts` in the device tree `root`, with `/devices/ptmx`,
/// also `/devices/pts/ptmx`, as Linux's devpts has it and a container's
/// `/dev/ptmx` leads to, and `/devices/tty`.
pub fn init(root: &FixedDir) -> radix_vfs::Result<()> {
    let (pts, instance) = folder(true)?;
    let dir: NodeRef = pts.clone();
    root.add("pts", dir)?;
    // The folder holds its `ptmx`, which holds the instance.
    drop(instance);
    root.add("ptmx", pts.lookup("ptmx")?)?;
    let current: NodeRef = mem::arc(Current(next_id()))?;
    root.add("tty", current)
}

/// The side of a terminal `node` is, if it is one.
pub fn handle_of(node: &NodeRef) -> Option<&Handle> {
    radix_vfs::downcast::<Handle>(&**node)
}
