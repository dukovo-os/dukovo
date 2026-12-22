// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ACPI test hook: `/kernel/test/acpi-method`, a file of a kernel
//! started with `selftest=acpi-method`, which only boot tests do.
//!
//! The path of an AML method written to it, as `\_SB.TEST.LIDC`, is run
//! in the thread `acpi-notify`, where the firmware's own work runs. The
//! `acpi-power` boot test's SSDT has methods that change a state the
//! firmware answers from and raise the notify that tells the kernel, as a
//! laptop's embedded controller does when a lid closes or a charger is
//! pulled. A write ends once the method has run: it fails with not_found
//! for a path that names no node, and with an I/O error for a method that
//! fails or does not finish in [`ANSWER_WAIT_NS`]. The file is the root's:
//! mode 0200. Each method that runs is in the log.
//!
//! With a number of milliseconds after the path, as `\_SB.TEST.LIDO 3000`,
//! the write ends at once, and the method runs that much later if the
//! machine sleeps then, or else once it sleeps: no program runs while it
//! does, to open its lid.

use core::any::Any;
use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_klog::{TextBuf, info, warn};
use radix_sync::{Mutex, SpinLock};
use radix_vfs::{Access, Error, In, Kind, Node, NodeRef, Out, Result, Stat, mem, next_id};

use crate::sched;

/// The longest path the file takes.
const PATH_MAX: usize = 64;
/// How long a write waits for its method to finish.
const ANSWER_WAIT_NS: u64 = 5_000_000_000;

/// What the thread ran a method as.
const RAN: u8 = 1;
const NO_METHOD: u8 = 2;
const FAILED: u8 = 3;

/// Whether the kernel was started with `selftest=acpi-method`.
static ALLOWED: AtomicBool = AtomicBool::new(false);
/// A write holds this until its method has run: one asks at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
/// The path the thread is to run, and the number of the write that asked.
static ASKED: SpinLock<Option<(u64, TextBuf<PATH_MAX>)>> = SpinLock::new(None);
/// The number of the last write, counted from 1.
static WRITES: AtomicU64 = AtomicU64::new(0);
/// What the thread last ran: the number of the write that asked, times
/// 256, plus what it ran as. A write waits for its own number, so that a
/// method that ran past the wait of the write before is not taken for
/// the next's.
static ANSWER: AtomicU64 = AtomicU64::new(0);

/// The path to run while the machine sleeps, and when, on the boot time
/// clock.
static LATER: SpinLock<Option<(u64, TextBuf<PATH_MAX>)>> = SpinLock::new(None);

/// When [`run_due`] next has a method to run, on the boot time clock.
pub fn due_ns() -> Option<u64> {
    LATER.lock().as_ref().map(|&(due, _)| due)
}

/// Has the thread `acpi-notify` run the method a write left for a machine
/// that sleeps, if it is due. Called by the thread that sleeps.
pub fn run_due() {
    let due = {
        let mut later = LATER.lock();
        if later.as_ref().is_none_or(|&(due, _)| crate::sleep::boot_ns() < due) {
            return;
        }
        later.take()
    };
    if let Some((_, path)) = due {
        *ASKED.lock() = Some((WRITES.fetch_add(1, Ordering::AcqRel) + 1, path));
        super::wake_work();
    }
}

/// Allows the file, for `/kernel/test` to hold it: `selftest=acpi-method`.
pub fn allow() {
    ALLOWED.store(true, Ordering::Release);
}

/// Whether the file is allowed.
pub fn allowed() -> bool {
    ALLOWED.load(Ordering::Acquire)
}

/// The node of the file.
pub fn node() -> radix_vfs::Result<NodeRef> {
    Ok(mem::arc(Hook { id: next_id() })?)
}

struct Hook {
    id: u64,
}

impl Node for Hook {
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o200 }
    }

    fn stat(&self) -> Stat {
        Stat {
            kind: Kind::File,
            size: 0,
            allocated: 0,
            id: self.id,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn read(&self, _offset: u64, _out: &mut dyn Out) -> Result<usize> {
        Ok(0)
    }

    /// It holds nothing, so a cut to nothing, as a shell's `>` asks, is
    /// done at once, as on Linux's sysfs.
    fn set_size(&self, size: u64) -> Result<()> {
        if size == 0 { Ok(()) } else { Err(Error::NotSupported) }
    }

    fn write(&self, _offset: u64, data: &dyn In) -> Result<usize> {
        let len = data.len();
        // A line's end is allowed after the path, as `echo` writes it.
        let mut bytes = [0u8; PATH_MAX + 1];
        let text = bytes.get_mut(..len).ok_or(Error::NameTooLong)?;
        data.get(0, text)?;
        let path = core::str::from_utf8(text).map_err(|_| Error::BadName)?;
        let path = path.strip_suffix('\n').unwrap_or(path);
        match path.split_once(' ') {
            None => ask(path)?,
            Some((path, after_ms)) => {
                let after_ms: u32 = after_ms.parse().map_err(|_| Error::BadName)?;
                let due = crate::sleep::boot_ns() + u64::from(after_ms) * 1_000_000;
                let mut later = TextBuf::new();
                later.push_str(path);
                *LATER.lock() = Some((due, later));
            }
        }
        Ok(len)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Has the thread `acpi-notify` run the method at `path`, and waits.
fn ask(path: &str) -> Result<()> {
    if path.len() > PATH_MAX {
        return Err(Error::NameTooLong);
    }
    let mut asked = TextBuf::<PATH_MAX>::new();
    asked.push_str(path);
    let _one = ONE_AT_A_TIME.lock();
    let number = WRITES.fetch_add(1, Ordering::AcqRel) + 1;
    *ASKED.lock() = Some((number, asked));
    if !super::wake_work() {
        // `aml=off`: no thread runs AML, so nothing would.
        *ASKED.lock() = None;
        return Err(Error::NotSupported);
    }
    let deadline = sched::now_ns().saturating_add(ANSWER_WAIT_NS);
    loop {
        let answer = ANSWER.load(Ordering::Acquire);
        if answer >> 8 != number {
            if sched::now_ns() >= deadline {
                *ASKED.lock() = None;
                warn!("ACPI: the test hook's {path} did not run in time");
                return Err(Error::Io);
            }
            sched::sleep_ns(1_000_000);
            continue;
        }
        return match answer as u8 {
            RAN => Ok(()),
            NO_METHOD => Err(Error::NotFound),
            _ => Err(Error::Io),
        };
    }
}

/// Runs the method a write asked for, if one did. Called by the thread
/// `acpi-notify` each time it wakes.
pub fn serve() {
    let asked = ASKED.lock().take();
    let Some((number, asked)) = asked else { return };
    let answer = run(asked.as_str());
    match answer {
        RAN => info!("ACPI: the test hook ran {asked}"),
        NO_METHOD => warn!("ACPI: the test hook found no method {asked}"),
        _ => warn!("ACPI: the test hook's {asked} failed"),
    }
    ANSWER.store(number << 8 | u64::from(answer), Ordering::Release);
}

/// Runs the method at `path`, an absolute path of names as AML spells
/// them: the node of its device, then the method evaluated on it.
fn run(path: &str) -> u8 {
    let Some((device, name)) = path.rsplit_once('.') else { return NO_METHOD };
    let spelled = path.starts_with('\\')
        && (1..=4).contains(&name.len())
        && path
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"_.\\".contains(&b));
    if !spelled || radix_uacpi::find_node(path).is_none() {
        return NO_METHOD;
    }
    // A name has four characters at most, so there is always a NUL after.
    let mut nul_ended = [0u8; 5];
    nul_ended[..name.len()].copy_from_slice(name.as_bytes());
    let Ok(method) = CStr::from_bytes_until_nul(&nul_ended) else { return NO_METHOD };
    let Some(device) = radix_uacpi::find_node(device) else { return NO_METHOD };
    match device.run(method) {
        Ok(()) => RAN,
        Err(_) => FAILED,
    }
}
