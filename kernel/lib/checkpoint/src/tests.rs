// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Round trips, and every way bytes fail to be a record.

extern crate std;

use std::vec::Vec;

use radix_abi::address_space::USER_TOP;
use radix_abi::checkpoint::{RECORD_VERSION, RecordKind};
use radix_abi::process::{ClockKind, LimitKind, TimerNotify};
use radix_abi::signal::StackFlags;
use radix_posix::confine::Confinement;
use radix_posix::signal::{Action, Info};
use radix_posix::status::Ended;

use super::check::{FS_BASE, REGISTERS, RFLAGS, RIP, RSP};
use super::process::{
    Ending, Filter, LIMITS, Leader, Limit, Numbers, PosixTimer, ProcessRecord, Timer, Tree,
    write_actions, write_itimers, write_limits, write_numbers,
};
use super::tags::{file, ipc, known, process, repeats, socket, thread};
use super::thread::{
    ChainPrint, Deadline, Linux, Restart, Scheduling, Seccomp, ThreadRecord, Trap, write_masks,
    write_restart, write_trap,
};
use super::{HEADER, MAX, RecordError, Signal, Writer, header, read};

/// A process record with a name, numbers and words.
fn sample(buf: &mut [u8]) -> usize {
    let mut writer = Writer::new(buf, RecordKind::Process);
    writer.words(process::NUMBERS, &[5, 1, 5, 1]);
    writer.bytes(process::NAME, b"sleep");
    writer.u32(process::FILE_MASK, 0o022);
    writer.u64(process::STOPPED, 19);
    writer.finish().unwrap()
}

#[test]
fn a_record_reads_back_as_written() {
    let mut buf = [0xaau8; 256];
    let len = sample(&mut buf);
    // 16 header, 8 + 32, 8 + 8 (5 padded), 8 + 8 (4 padded), 8 + 8.
    assert_eq!(len, 16 + 40 + 16 + 16 + 16);
    assert_eq!(header(&buf), Ok((RecordKind::Process, len)));
    let fields: Vec<_> = read(&buf, RecordKind::Process).unwrap().collect();
    assert_eq!(fields.len(), 4);
    let fields: Vec<_> = fields.into_iter().map(Result::unwrap).collect();
    assert_eq!(fields[0].words::<4>(), Ok([5, 1, 5, 1]));
    assert_eq!(fields[1].value, b"sleep");
    assert_eq!(fields[2].u32(), Ok(0o022));
    assert_eq!(fields[3].u64(), Ok(19));
    assert_eq!(fields[0].word_list().unwrap().collect::<Vec<_>>(), [5, 1, 5, 1]);
    // Sizes are checked.
    assert_eq!(fields[2].u64(), Err(RecordError::Size(process::FILE_MASK)));
    assert_eq!(fields[1].u32(), Err(RecordError::Size(process::NAME)));
    assert_eq!(fields[0].words::<3>(), Err(RecordError::Size(process::NUMBERS)));
    assert!(fields[1].word_list().is_err());
    // Bytes past the record's length are not read.
    let fields = read(&buf[..len + 8], RecordKind::Process).unwrap().count();
    assert_eq!(fields, 4);
}

#[test]
fn a_record_that_does_not_fit_is_refused_whole() {
    let mut buf = [0u8; 40];
    let mut writer = Writer::new(&mut buf, RecordKind::Thread);
    writer.u64(thread::NUMBER, 7);
    writer.bytes(thread::NAME, b"a name too long to fit");
    // A field that would fit after the one that did not is not written.
    writer.u32(thread::VDSO_FRAMES, 1);
    assert_eq!(writer.finish(), Err(RecordError::Full));
    let mut small = [0u8; 8];
    assert_eq!(Writer::new(&mut small, RecordKind::Thread).finish(), Err(RecordError::Full));
    // Nothing past the most a record may be, however large the buffer.
    let mut big = std::vec![0u8; MAX + 64];
    let mut writer = Writer::new(&mut big, RecordKind::Process);
    writer.bytes(process::NAME, &std::vec![1u8; MAX - HEADER - 8]);
    assert!(writer.finish().is_ok());
    let mut writer = Writer::new(&mut big, RecordKind::Process);
    writer.bytes(process::NAME, &std::vec![1u8; MAX - HEADER - 7]);
    assert_eq!(writer.finish(), Err(RecordError::Full));
}

#[test]
fn bytes_that_are_no_record_are_refused() {
    let mut buf = [0u8; 256];
    let len = sample(&mut buf);
    let refused = |bytes: &[u8], kind| read(bytes, kind).err();
    assert_eq!(refused(&buf[..HEADER - 1], RecordKind::Process), Some(RecordError::Truncated));
    assert_eq!(refused(&buf[..len - 8], RecordKind::Process), Some(RecordError::Truncated));
    assert_eq!(refused(&buf, RecordKind::Thread), Some(RecordError::Kind));
    let changed = |at: usize, value: u32| {
        let mut copy = buf;
        copy[at..at + 4].copy_from_slice(&value.to_le_bytes());
        copy
    };
    assert_eq!(refused(&changed(0, 0x1234), RecordKind::Process), Some(RecordError::Magic));
    for version in [1, RECORD_VERSION + 1] {
        assert_eq!(refused(&changed(4, version), RecordKind::Process), Some(RecordError::Version));
    }
    assert_eq!(refused(&changed(8, 99), RecordKind::Process), Some(RecordError::Kind));
    assert_eq!(refused(&changed(12, 7), RecordKind::Process), Some(RecordError::Length));
    assert_eq!(refused(&changed(12, 8), RecordKind::Process), Some(RecordError::Length));
    let past = u32::try_from(MAX).unwrap() + 8;
    assert_eq!(refused(&changed(12, past), RecordKind::Process), Some(RecordError::Length));
}

#[test]
fn a_bad_entry_ends_the_reading() {
    let mut buf = [0u8; 256];
    let len = sample(&mut buf);
    let first = |bytes: &[u8]| read(bytes, RecordKind::Process).unwrap().find_map(Result::err);
    // The name's length runs past the end.
    let name = HEADER + 40;
    let mut copy = buf;
    copy[name + 4..name + 8].copy_from_slice(&200u32.to_le_bytes());
    assert_eq!(first(&copy[..len]), Some(RecordError::Entry));
    // Its padding is not zero.
    let mut copy = buf;
    copy[name + 8 + 5] = 1;
    assert_eq!(first(&copy[..len]), Some(RecordError::Padding));
    // A tag no process field has.
    let mut copy = buf;
    copy[name..name + 4].copy_from_slice(&999u32.to_le_bytes());
    assert_eq!(first(&copy[..len]), Some(RecordError::Tag(999)));
    // Nothing is read after a bad entry.
    let mut entries = read(&copy[..len], RecordKind::Process).unwrap();
    assert!(entries.next().unwrap().is_ok());
    assert!(entries.next().unwrap().is_err());
    assert!(entries.next().is_none());
}

#[test]
fn no_bytes_make_the_reader_go_out_of_bounds() {
    // A small deterministic walk over many inputs: every prefix of a
    // record, and each byte of it changed in turn.
    let mut buf = [0u8; 256];
    let len = sample(&mut buf);
    for end in 0..=len {
        if let Ok(reader) = read(&buf[..end], RecordKind::Process) {
            reader.for_each(drop);
        }
    }
    for at in 0..len {
        for value in [0u8, 1, 7, 0x80, 0xff] {
            let mut copy = buf;
            copy[at] = value;
            if let Ok(reader) = read(&copy[..len], RecordKind::Process) {
                reader.for_each(drop);
            }
        }
    }
}

/// Writes a record of `kind` with `write`'s fields into a new buffer.
fn record(kind: RecordKind, write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    let mut buf = std::vec![0u8; 4096];
    let mut writer = Writer::new(&mut buf, kind);
    write(&mut writer);
    let len = writer.finish().unwrap();
    buf.truncate(len);
    buf
}

/// A process record with its numbers, then `write`'s fields.
fn process_record(write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    record(RecordKind::Process, |writer| {
        let numbers = Numbers { pid: 7, parent: 1, group: 7, session: 1 };
        write_numbers(writer, &numbers);
        write(writer);
    })
}

/// A thread record with its number, registers and seccomp, then
/// `write`'s fields.
fn thread_record(write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    thread_record_with(&Seccomp::default(), write)
}

/// A thread record with its number, registers and `seccomp`, then
/// `write`'s fields.
fn thread_record_with(seccomp: &Seccomp, write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    record(RecordKind::Thread, |writer| {
        writer.u64(thread::NUMBER, 9);
        writer.words(thread::REGISTERS, &registers());
        seccomp.write(writer);
        write(writer);
    })
}

/// Registers a thread may go on with.
fn registers() -> [u64; REGISTERS] {
    let mut registers = core::array::from_fn(|at| at as u64);
    registers[RIP] = 0x40_1000;
    registers[RSP] = 0x7fff_0000;
    registers[FS_BASE] = 0x7000_0000;
    registers
}

/// What reading a process record with `write`'s fields fails with.
fn process_refusal(write: impl FnOnce(&mut Writer<'_>)) -> Option<RecordError> {
    ProcessRecord::read(&process_record(write)).err()
}

/// What reading a thread record with `write`'s fields fails with.
fn thread_refusal(write: impl FnOnce(&mut Writer<'_>)) -> Option<RecordError> {
    ThreadRecord::read(&thread_record(write)).err()
}

#[test]
fn a_process_record_reads_back_whole() {
    let timer = PosixTimer {
        number: 3,
        clock: ClockKind::Monotonic,
        notify: TimerNotify::Thread,
        signal: 34,
        value: 77,
        thread: 9,
        timer: Timer { set: true, until_ns: -5, interval_ns: 1000 },
        fired: true,
        overrun: 2,
    };
    let tree = Tree {
        subreaper: true,
        parent_death: 9,
        execed: true,
        stopped: Some(20),
        continued: false,
    };
    let ending = Ending { ended: Ended::Killed(15), times: (10, 20) };
    let mut limits = [Limit { current: 8, max: 9 }; LIMITS];
    limits[LimitKind::Files as usize] = Limit { current: 1024, max: 4096 };
    let itimers =
        [Timer { set: true, until_ns: 50, interval_ns: 0 }, Timer::default(), Timer::default()];
    let signals = [
        Signal { number: 10, info: Info { code: -1, errno: 0, pid: 5, status: 1 } },
        Signal { number: 34, info: Info { code: -2, errno: 3, pid: 0, status: 2 } },
    ];
    let bytes = process_record(|writer| {
        writer.bytes(process::NAME, b"sleep");
        writer.bytes(process::DIRECTORY, b"/home");
        writer.words(process::LINUX, &[1, 1]);
        writer.words(process::BREAK, &[0x1000, 0x3000]);
        writer.u32(process::FILE_MASK, 0o027);
        write_limits(writer, &limits);
        write_actions(writer, |signal| Action {
            handler: if signal == 10 { 0x40_2000 } else { 0 },
            flags: u64::from(signal),
            mask: 0,
            restorer: 0,
        });
        for signal in &signals {
            signal.write(writer, process::PENDING);
        }
        writer.u32(process::STOPPED, 19);
        write_itimers(writer, &itimers);
        timer.write(writer);
        tree.write(writer);
        writer.words(process::JIT, &[0, 1]);
        writer.u32(process::CONFINEMENT, 3);
        Filter::write(writer, None, false, 1, [[6, 0, 0, 0, 0, 0, 0xff, 0x7f]].into_iter());
        Filter::write(writer, Some(0), true, 2, [[1; 8], [2; 8]].into_iter());
        ending.write(writer);
        writer.words(process::CHILDREN_TIMES, &[3, 4]);
        writer.words(process::IO_PRIORITY, &[2, 4]);
        writer.u64(process::TERMINAL, 0x5eed);
    });
    let record = ProcessRecord::read(&bytes).unwrap();
    assert_eq!(record.numbers, Numbers { pid: 7, parent: 1, group: 7, session: 1 });
    assert_eq!(record.name, b"sleep");
    assert_eq!(record.directory, b"/home");
    assert!(record.linux && record.execed);
    assert_eq!(record.program_break, (0x1000, 0x3000));
    assert_eq!(record.file_mask, 0o027);
    assert_eq!(record.limits, Some(limits));
    let actions: Vec<_> = record.actions().unwrap().collect();
    assert_eq!(actions.len(), 64);
    assert_eq!(actions[9], (10, Action { handler: 0x40_2000, flags: 10, mask: 0, restorer: 0 }));
    assert_eq!(record.pending().collect::<Vec<_>>(), signals);
    assert_eq!(record.stopped, Some(19));
    assert_eq!(record.itimers, itimers);
    assert_eq!(record.posix_timers().collect::<Vec<_>>(), [timer]);
    assert_eq!(record.tree, tree);
    assert!(!record.jit && record.jit_refused);
    assert_eq!(record.confinement, Confinement::new(true, false));
    let filters: Vec<_> = record.filters().collect();
    assert_eq!(filters.len(), 2);
    assert_eq!((filters[0].parent, filters[0].log), (None, false));
    assert_eq!(filters[0].program, [6, 0, 0, 0, 0, 0, 0xff, 0x7f]);
    assert_eq!((filters[1].parent, filters[1].log, filters[1].program.len()), (Some(0), true, 16));
    assert_eq!(record.ended, Some(ending));
    assert_eq!(record.children_times, (3, 4));
    assert_eq!(record.io_priority, (2, 4));
    assert_eq!(record.terminal, Some(0x5eed));
}

#[test]
fn a_group_and_session_outside_the_space_read_as_0() {
    // A container's process 1 stays in its keeper's group and session,
    // and its children with it; one leads a group of its own there.
    for numbers in [[1, 0, 0, 0], [5, 1, 0, 0], [6, 1, 6, 0]] {
        let bytes = record(RecordKind::Process, |writer| writer.words(process::NUMBERS, &numbers));
        let found = ProcessRecord::read(&bytes).unwrap().numbers;
        assert_eq!([found.pid, found.parent, found.group, found.session].map(u64::from), numbers);
    }
}

#[test]
fn a_group_outside_the_space_is_the_callers_only_while_it_has_no_number_there() {
    assert_eq!(Leader::of(0, 6, false), Ok(Leader::Outside));
    assert_eq!(Leader::of(6, 6, false), Ok(Leader::Own));
    assert_eq!(Leader::of(1, 6, true), Ok(Leader::Number(1)));
    // The caller's own group in the space would read as its number there,
    // not as the record's 0.
    assert_eq!(Leader::of(0, 6, true), Err(RecordError::Invalid(process::NUMBERS)));
}

#[test]
fn a_process_record_leaves_out_what_a_new_process_has() {
    let bytes = process_record(|_| ());
    let found = ProcessRecord::read(&bytes).unwrap();
    assert_eq!(found.file_mask, 0o022);
    assert!(found.limits.is_none() && found.actions().is_none() && found.ended.is_none());
    assert_eq!(found.pending().count() + found.filters().count(), 0);
    let bytes = record(RecordKind::Process, |writer| writer.bytes(process::NAME, b"x"));
    assert_eq!(ProcessRecord::read(&bytes).err(), Some(RecordError::Missing(process::NUMBERS)));
}

#[test]
fn a_process_record_with_a_value_no_call_sets_is_refused() {
    let invalid = |tag| Some(RecordError::Invalid(tag));
    assert_eq!(
        process_refusal(|writer| writer.bytes(process::NAME, b"x")).and(None),
        None::<RecordError>
    );
    assert_eq!(
        process_refusal(|writer| {
            writer.bytes(process::NAME, b"a");
            writer.bytes(process::NAME, b"b");
        }),
        Some(RecordError::Twice(process::NAME))
    );
    assert_eq!(
        process_refusal(|writer| writer.bytes(process::NAME, &[b'a'; 16])),
        invalid(process::NAME)
    );
    let numbers = |numbers: [u64; 4]| {
        let bytes = record(RecordKind::Process, |writer| writer.words(process::NUMBERS, &numbers));
        ProcessRecord::read(&bytes).err()
    };
    assert_eq!(numbers([0, 1, 1, 1]), invalid(process::NUMBERS));
    assert_eq!(numbers([5, 1, 0, 1]), invalid(process::NUMBERS), "a group outside, its session in");
    assert_eq!(numbers([5, 1, 5, 4_194_304]), invalid(process::NUMBERS));
    assert_eq!(numbers([1, 0, 1, 1]), None);
    assert_eq!(
        process_refusal(|writer| writer.bytes(process::DIRECTORY, b"home")),
        invalid(process::DIRECTORY)
    );
    assert_eq!(
        process_refusal(|writer| writer.words(process::BREAK, &[0x2000, 0x1000])),
        invalid(process::BREAK)
    );
    assert_eq!(
        process_refusal(|writer| writer.words(process::BREAK, &[0x1000, USER_TOP + 1])),
        invalid(process::BREAK)
    );
    assert_eq!(
        process_refusal(|writer| writer.u32(process::FILE_MASK, 0o1000)),
        invalid(process::FILE_MASK)
    );
    let mut limits = [Limit::default(); LIMITS];
    limits[3] = Limit { current: 2, max: 1 };
    assert_eq!(process_refusal(|writer| write_limits(writer, &limits)), invalid(process::LIMITS));
    let handler_for = |at: u32, handler: u64| {
        process_refusal(|writer| {
            write_actions(writer, |signal| Action {
                handler: if signal == at { handler } else { 0 },
                ..Action::default()
            });
        })
    };
    assert_eq!(handler_for(10, USER_TOP), invalid(process::ACTIONS));
    assert_eq!(handler_for(9, 1), invalid(process::ACTIONS));
    assert_eq!(handler_for(19, 0x1000), invalid(process::ACTIONS));
    assert_eq!(handler_for(10, USER_TOP - 1), None);
    let pending = |number: u64, code: u64| {
        process_refusal(|writer| writer.words(process::PENDING, &[number, code, 0, 0, 0]))
    };
    assert_eq!(pending(0, 0), invalid(process::PENDING));
    assert_eq!(pending(65, 0), invalid(process::PENDING));
    assert_eq!(pending(10, 1 << 40), invalid(process::PENDING));
    assert_eq!(pending(10, -6i64 as u64), None);
    assert_eq!(
        process_refusal(|writer| writer.u32(process::STOPPED, 15)),
        invalid(process::STOPPED)
    );
    let timer = |clock: u32, notify: u32, signal: u32| {
        process_refusal(|writer| {
            writer.words(
                process::POSIX_TIMER,
                &[0, clock.into(), notify.into(), signal.into(), 0, 0, 0, 0, 0, 0, 0],
            );
        })
    };
    assert_eq!(timer(ClockKind::Thread.raw(), 0, 10), invalid(process::POSIX_TIMER));
    assert_eq!(timer(0, TimerNotify::Alarm.raw(), 14), invalid(process::POSIX_TIMER));
    assert_eq!(timer(0, 0, 0), invalid(process::POSIX_TIMER));
    assert_eq!(timer(0, TimerNotify::None.raw(), 0), None);
    let filter = |parent: u64, program: &[u8]| {
        process_refusal(|writer| {
            let mut value = Vec::new();
            value.extend_from_slice(&parent.to_le_bytes());
            value.extend_from_slice(&0u64.to_le_bytes());
            value.extend_from_slice(program);
            writer.bytes(process::FILTER, &value);
        })
    };
    assert_eq!(filter(1, &[0; 8]), invalid(process::FILTER));
    assert_eq!(filter(0, &[0; 5]), Some(RecordError::Size(process::FILTER)));
    assert_eq!(filter(0, &[]), Some(RecordError::Size(process::FILTER)));
    assert_eq!(filter(0, &[0; 8]), None);
    let ended = |killed: u64, value: u64| {
        process_refusal(|writer| writer.words(process::ENDED, &[killed, value, 0, 0]))
    };
    assert_eq!(ended(0, 256), invalid(process::ENDED));
    assert_eq!(ended(1, 0), invalid(process::ENDED));
    assert_eq!(ended(2, 0), invalid(process::ENDED));
    assert_eq!(ended(0, 255), None);
    assert_eq!(
        process_refusal(|writer| writer.words(process::TREE, &[0, 0, 0, 9, 0])),
        invalid(process::TREE)
    );
    assert_eq!(
        process_refusal(|writer| writer.words(process::JIT, &[2, 0])),
        invalid(process::JIT)
    );
    // Code kept by a process that is not confined, and an unknown bit.
    for bits in [2, 9] {
        assert_eq!(
            process_refusal(|writer| writer.u32(process::CONFINEMENT, bits)),
            invalid(process::CONFINEMENT)
        );
    }
    assert_eq!(
        process_refusal(|writer| writer.bytes(process::CREDENTIALS, &[0; 8])),
        Some(RecordError::Size(process::CREDENTIALS))
    );
}

#[test]
fn a_thread_record_reads_back_whole() {
    let restart = Restart { call: core::array::from_fn(|at| at as u64 * 3), no_handler: true };
    let linux = Linux { set_child_tid: 1, clear_child_tid: 2, robust_list: 3, robust_len: 24 };
    let seccomp = Seccomp { mode: Seccomp::FILTER, no_new_privs: true, head: Some(4), chain: 5 };
    let scheduling = Scheduling { policy: 0, priority: 0, nice: -5 };
    let trap = Trap { signal: 11, vector: 14, error: 6, address: 0x1234 };
    let signal = Signal { number: 12, info: Info { code: -6, errno: 0, pid: 3, status: 0 } };
    let mut image = std::vec![0u8; 8 + 576];
    image[..8].copy_from_slice(&7u64.to_le_bytes());
    let bytes = thread_record_with(&seccomp, |writer| {
        writer.bytes(thread::NAME, b"worker");
        writer.bytes(thread::EXTENDED, &image);
        write_restart(writer, &restart);
        write_masks(writer, 0x200, Some(0x400));
        signal.write(writer, thread::PENDING);
        writer.words(thread::STACK, &[0x10_0000, 8192, 0]);
        linux.write(writer);
        scheduling.write(writer);
        write_trap(writer, &trap);
        Deadline { asked_ns: 30_000_000_000, monotonic_ns: 501 }.write(writer);
        writer.words(thread::AFFINITY, &[0b1010, 0]);
    });
    let record = ThreadRecord::read(&bytes).unwrap();
    assert_eq!(record.number, 9);
    assert_eq!(record.name, b"worker");
    assert_eq!(record.registers, registers());
    assert_eq!(record.extended.map(|(xcr0, image)| (xcr0, image.len())), Some((7, 576)));
    assert_eq!(record.restart, Some(restart));
    assert_eq!((record.mask, record.saved_mask), (0x200, Some(0x400)));
    assert_eq!(record.pending().collect::<Vec<_>>(), [signal]);
    assert_eq!(record.stack, (0x10_0000, 8192, 0));
    assert_eq!(record.linux, linux);
    assert_eq!(record.seccomp, seccomp);
    assert_eq!(record.scheduling, Some(scheduling));
    assert_eq!(record.trap, Some(trap));
    assert_eq!(record.deadline, Some(Deadline { asked_ns: 30_000_000_000, monotonic_ns: 501 }));
    assert_eq!(record.affinity().unwrap().collect::<Vec<_>>(), [0b1010, 0]);
}

#[test]
fn only_a_call_that_runs_again_without_a_handler_keeps_an_end() {
    let deadline = Deadline { asked_ns: 5, monotonic_ns: 9 };
    let alone = thread_record(|writer| deadline.write(writer));
    let refused = Err(RecordError::Invalid(thread::RESTART_DEADLINE));
    assert_eq!(ThreadRecord::read(&alone).map(|record| record.deadline), refused);
    let always = Restart { call: [0; 11], no_handler: false };
    let after_any = thread_record(|writer| {
        write_restart(writer, &always);
        deadline.write(writer);
    });
    assert_eq!(ThreadRecord::read(&after_any).map(|record| record.deadline), refused);
    let no_handler = Restart { no_handler: true, ..always };
    let kept = thread_record(|writer| {
        write_restart(writer, &no_handler);
        deadline.write(writer);
    });
    assert_eq!(ThreadRecord::read(&kept).map(|record| record.deadline), Ok(Some(deadline)));
    let no_time = thread_record(|writer| {
        write_restart(writer, &no_handler);
        Deadline { asked_ns: 0, ..deadline }.write(writer);
    });
    assert_eq!(ThreadRecord::read(&no_time).map(|record| record.deadline), refused);
}

#[test]
fn a_thread_record_needs_its_number_registers_and_seccomp() {
    let bytes = thread_record(|_| ());
    let found = ThreadRecord::read(&bytes).unwrap();
    assert_eq!(found.stack, (0, 0, StackFlags::DISABLED.0));
    assert!(found.restart.is_none() && found.extended.is_none() && found.affinity().is_none());
    let seccomp = |writer: &mut Writer<'_>| Seccomp::default().write(writer);
    let bytes = record_of_thread(|writer| {
        writer.u64(thread::NUMBER, 3);
        seccomp(writer);
    });
    assert_eq!(ThreadRecord::read(&bytes).err(), Some(RecordError::Missing(thread::REGISTERS)));
    let bytes = record_of_thread(|writer| {
        writer.words(thread::REGISTERS, &registers());
        seccomp(writer);
    });
    assert_eq!(ThreadRecord::read(&bytes).err(), Some(RecordError::Missing(thread::NUMBER)));
    let bytes = record_of_thread(|writer| {
        writer.u64(thread::NUMBER, 0);
        writer.words(thread::REGISTERS, &registers());
        seccomp(writer);
    });
    assert_eq!(ThreadRecord::read(&bytes).err(), Some(RecordError::Invalid(thread::NUMBER)));
    // A thread with no seccomp entry would read as one no filter limits.
    let bytes = record_of_thread(|writer| {
        writer.u64(thread::NUMBER, 3);
        writer.words(thread::REGISTERS, &registers());
    });
    assert_eq!(ThreadRecord::read(&bytes).err(), Some(RecordError::Missing(thread::SECCOMP)));
}

/// A thread record with only `write`'s fields.
fn record_of_thread(write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    record(RecordKind::Thread, write)
}

#[test]
fn a_thread_record_with_an_address_past_user_memory_is_refused() {
    let with = |at: usize, value: u64| {
        let mut registers = registers();
        registers[at] = value;
        let bytes = record_of_thread(|writer| {
            writer.u64(thread::NUMBER, 3);
            writer.words(thread::REGISTERS, &registers);
            Seccomp::default().write(writer);
        });
        ThreadRecord::read(&bytes).err()
    };
    let invalid = Some(RecordError::Invalid(thread::REGISTERS));
    assert_eq!(with(RIP, USER_TOP), invalid);
    assert_eq!(with(RIP, u64::MAX), invalid);
    assert_eq!(with(FS_BASE, USER_TOP), invalid);
    assert_eq!(with(RSP, USER_TOP + 1), invalid);
    assert_eq!(with(RSP, USER_TOP), None);
    assert_eq!(with(RIP, USER_TOP - 1), None);
    // The flags may be any: the kernel keeps those a program may hold.
    assert_eq!(with(RFLAGS, u64::MAX), None);
}

#[test]
fn a_thread_record_with_a_value_no_call_sets_is_refused() {
    let invalid = |tag| Some(RecordError::Invalid(tag));
    let restart_at = |rip: u64, kind: u64| {
        let mut registers = registers();
        registers[RIP] = rip;
        let bytes = record_of_thread(|writer| {
            let mut words = [0u64; 12];
            words[11] = kind;
            writer.words(thread::RESTART, &words);
            writer.u64(thread::NUMBER, 3);
            writer.words(thread::REGISTERS, &registers);
            Seccomp::default().write(writer);
        });
        ThreadRecord::read(&bytes).err()
    };
    assert_eq!(restart_at(1, 0), invalid(thread::RESTART));
    assert_eq!(restart_at(0x1000, 2), invalid(thread::RESTART));
    assert_eq!(restart_at(2, 1), None);
    assert_eq!(thread_refusal(|writer| write_masks(writer, 1 << 8, None)), invalid(thread::MASKS));
    assert_eq!(
        thread_refusal(|writer| writer.words(thread::MASKS, &[0, 0, 4])),
        invalid(thread::MASKS)
    );
    assert_eq!(
        thread_refusal(|writer| write_masks(writer, 0, Some(1 << 18))),
        invalid(thread::MASKS)
    );
    let stack = |words: [u64; 3]| thread_refusal(|writer| writer.words(thread::STACK, &words));
    assert_eq!(stack([0x1000, 2047, 0]), invalid(thread::STACK));
    assert_eq!(stack([USER_TOP - 4096, 8192, 0]), invalid(thread::STACK));
    assert_eq!(stack([u64::MAX - 100, 8192, 0]), invalid(thread::STACK));
    assert_eq!(stack([0x1000, 8192, 1]), invalid(thread::STACK));
    assert_eq!(stack([0x1000, 8192, 4]), invalid(thread::STACK));
    let disabled = u64::from(StackFlags::DISABLED.0);
    assert_eq!(stack([0x1000, 8192, disabled]), invalid(thread::STACK));
    assert_eq!(stack([0, 0, disabled]), None);
    assert_eq!(stack([USER_TOP - 8192, 8192, 0]), None);
    assert_eq!(
        thread_refusal(|writer| writer.words(thread::LINUX, &[0, 0, 0, 16])),
        invalid(thread::LINUX)
    );
    let seccomp = |words: [u64; 4]| {
        let bytes = record_of_thread(|writer| {
            writer.u64(thread::NUMBER, 3);
            writer.words(thread::REGISTERS, &registers());
            writer.words(thread::SECCOMP, &words);
        });
        ThreadRecord::read(&bytes).err()
    };
    assert_eq!(seccomp([2, 1, 0, 7]), invalid(thread::SECCOMP));
    assert_eq!(seccomp([1, 0, 1, 0]), invalid(thread::SECCOMP));
    assert_eq!(seccomp([3, 0, 0, 0]), invalid(thread::SECCOMP));
    assert_eq!(seccomp([0, 2, 0, 0]), invalid(thread::SECCOMP));
    assert_eq!(seccomp([1, 0, 0, 7]), invalid(thread::SECCOMP), "a print with no chain");
    assert_eq!(seccomp([1, 0, 0, 0]), None);
    assert_eq!(seccomp([2, 1, 3, 7]), None);
    let scheduling =
        |words: [u64; 3]| thread_refusal(|writer| writer.words(thread::SCHEDULING, &words));
    assert_eq!(scheduling([1, 0, 0]), invalid(thread::SCHEDULING));
    assert_eq!(scheduling([2, 100, 0]), invalid(thread::SCHEDULING));
    assert_eq!(scheduling([0, 5, 0]), invalid(thread::SCHEDULING));
    assert_eq!(scheduling([0, 0, 20]), invalid(thread::SCHEDULING));
    assert_eq!(scheduling([4, 0, 0]), invalid(thread::SCHEDULING));
    assert_eq!(scheduling([0, 0, -20i64 as u64]), None);
    assert_eq!(scheduling([1, 99, 0]), None);
    assert_eq!(
        thread_refusal(|writer| writer.words(thread::TRAP, &[0, 14, 0, 0])),
        invalid(thread::TRAP)
    );
    assert_eq!(
        thread_refusal(|writer| writer.words(thread::TRAP, &[11, 256, 0, 0])),
        invalid(thread::TRAP)
    );
    assert_eq!(
        thread_refusal(|writer| writer.bytes(thread::EXTENDED, &[0; 64])),
        Some(RecordError::Size(thread::EXTENDED))
    );
    assert_eq!(
        thread_refusal(|writer| writer.bytes(thread::AFFINITY, &[1; 4])),
        Some(RecordError::Size(thread::AFFINITY))
    );
    assert_eq!(thread_refusal(|writer| writer.u64(thread::NAME, 1)).and(None), None::<RecordError>);
}

#[test]
fn a_chain_print_tells_apart_chains_that_differ_in_any_filter() {
    // BPF_RET | BPF_K with `k` as its value, in a `struct sock_filter`'s
    // 8 bytes: code, jt, jf, then k.
    let ret = |k: u64| (0x06 | k << 32).to_le_bytes();
    let (allow, kill, trap) = (ret(0x7fff_0000), ret(0), ret(0x0003_0000));
    let program = |instructions: &[[u8; 8]]| instructions.to_vec();
    let (allow, kill, trap) = (program(&[allow]), program(&[kill]), program(&[trap]));
    let print = |filters: &[(bool, &Vec<[u8; 8]>)]| {
        let mut print = ChainPrint::EMPTY;
        for &(log, program) in filters {
            print.add(log, program.len(), program.iter().copied());
        }
        print.value()
    };
    let chain = print(&[(false, &kill), (false, &allow)]);
    assert_eq!(chain, print(&[(false, &kill), (false, &allow)]));
    assert_ne!(chain, print(&[(false, &allow), (false, &kill)]), "another order");
    assert_ne!(chain, print(&[(true, &kill), (false, &allow)]), "another flag");
    assert_ne!(chain, print(&[(false, &trap), (false, &allow)]), "another program");
    assert_ne!(chain, print(&[(false, &allow)]), "one filter fewer");
    // The same instructions cut into filters another way.
    let joined = program(&[kill[0], allow[0]]);
    assert_ne!(chain, print(&[(false, &joined)]));
    assert_ne!(print(&[]), 0, "no chain is a record's 0");
}

#[test]
fn a_field_written_in_parts_must_be_as_long_as_it_says() {
    let mut buf = [0u8; 128];
    let mut writer = Writer::new(&mut buf, RecordKind::Process);
    writer.parts(process::NAME, 6, [&b"ab"[..], b"cdef"].into_iter());
    let len = writer.finish().unwrap();
    let field = read(&buf[..len], RecordKind::Process).unwrap().next().unwrap().unwrap();
    assert_eq!(field.value, b"abcdef");
    for parts in [&[&b"ab"[..], b"cd"][..], &[b"abcd", b"efg"]] {
        let mut writer = Writer::new(&mut buf, RecordKind::Process);
        writer.parts(process::NAME, 6, parts.iter());
        assert_eq!(writer.finish(), Err(RecordError::Full));
    }
    let mut writer = Writer::new(&mut buf, RecordKind::Process);
    writer.word_iter(process::ACTIONS, 3, [1u64, 2].into_iter());
    assert_eq!(writer.finish(), Err(RecordError::Full));
}

#[test]
fn every_tag_is_known_once_and_below_64() {
    for (all, kind) in [
        (&process::ALL[..], RecordKind::Process),
        (&thread::ALL[..], RecordKind::Thread),
        (&file::ALL[..], RecordKind::File),
        (&ipc::ALL[..], RecordKind::Ipc),
        (&socket::ALL[..], RecordKind::Socket),
    ] {
        for (at, &tag) in all.iter().enumerate() {
            assert!(tag < 64 && tag > 0);
            assert!(known(kind, tag));
            assert!(!all[at + 1..].contains(&tag));
        }
        assert!(!known(kind, 0) && !known(kind, 64));
    }
    assert!(repeats(RecordKind::Process, process::FILTER));
    assert!(!repeats(RecordKind::Process, process::NAME));
    assert!(repeats(RecordKind::Thread, thread::PENDING));
    assert!(repeats(RecordKind::File, file::FLIGHT));
    assert!(!repeats(RecordKind::File, file::PIPE));
    assert!(repeats(RecordKind::Ipc, ipc::UNDO));
    assert!(repeats(RecordKind::Socket, socket::WAITING));
    assert!(!repeats(RecordKind::Socket, socket::CONNECTION));
}
