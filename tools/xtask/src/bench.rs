// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob bench`: the cost of system calls, IPC round trips, context
//! switches, fresh pages, TLB shootdowns, memory bandwidth, files and
//! POSIX processes, pipes, signals, futexes, TCP and UDP over the loopback
//! interface and raw disk transfers on Radix, with Linux as the baseline
//! (docs/design/ipc.md, ADR 0035, ADR 0039, ADR 0106, ADR 0111, ADR 0185).
//!
//! It boots a test image with `selftest=bench` on 2 CPUs, where the
//! benchmark programs of `userspace/usertests` print one `BENCH` line per
//! measurement, and again with Spark running the POSIX benchmarks, a C
//! program on the C library (`userspace/posix/bench.c`). Then it measures
//! the same operations with `tools/linux-bench`, which runs the same C
//! program built for Linux last, twice: as the init process of a Linux
//! virtual machine set up exactly like Radix's (same QEMU machine, CPUs,
//! memory and KVM), the baseline that counts, and on the host, for
//! reference. The virtual machine boots one pinned release of Ubuntu's
//! kernel ([`baseline`], ADR 0290) unless told to boot another.
//! Under KVM it measures Radix and the Linux virtual machine in turn
//! [`RUNS`] times, and each operation counts its fastest run on each side
//! (ADR 0046). The report goes to `out/bench/` as Markdown and JSON, and
//! CI appends the Markdown to its job summary. With `--gate`, `ob bench`
//! fails if Radix is slower than Linux in the virtual machine at any
//! operation ([`GATE_RATIO`], parity): the performance gate of the plan.
//! While an operation is over it, the machine that measures it on Radix's
//! side and Linux's virtual machine are measured again, up to
//! [`MORE_RUNS`] more times (ADRs 0107 and 0926). With `--defer-close`
//! too, a gate that fails only at rows close to parity ([`CLOSE_RATIO`])
//! names them in `out/bench/close.txt` ([`CLOSE_LIST`]) and passes, for CI
//! to run the whole gate again on another runner, whose verdict is the
//! gate's (ADR 0559).
//!
//! With `--instructions` it boots Radix under QEMU's instruction counting
//! instead, where every instruction takes one nanosecond of the guest's
//! time, so each `BENCH` line gives the instructions an operation took:
//! the same on every machine, unlike the timings. With `--gate` it fails
//! if an operation on one CPU takes more than its [`BUDGETS`].
//!
//! The display layer's short paths and the way of an input event to its
//! reader ([`DISPLAY_ROWS`], ADRs 0700 and 0706) are measured in boots
//! of their own, of Radix and of Linux, on a machine with a virtio
//! graphics card beside its VGA one and a virtio mouse, which the other
//! boots are spared: the kernel draws its log on a screen, and a second
//! card would move every row. Radix runs `display-test cost` there and
//! Linux `linux-bench --only display`, and `ob bench` moves the mouse
//! through QEMU when each says it is ready. With `--instructions` the
//! same boot of Radix counts those rows.
//!
//! The container rows, `ct_start`, `ct_exec`, `ct_freeze`,
//! `sched_switch_limited`, `ct_tcp_segment`,
//! `ct_tcp_carried`, `ct_podman_run`, `ct_nginx`, `ct_checkpoint` and
//! `ct_restore`, compare Dukovo with the
//! runner's own Linux, since the virtual machine's initramfs has no container
//! runtime: [`bench_containers`] measures the runner's side, and Dukovo's is
//! measured under KVM, in the first run alone, as nothing gates them, on a
//! machine of its own with Podman installed, which runs the POSIX
//! benchmarks' program with `--containers` ([`test::container_bench`]). A side that cannot be
//! measured gives no number and says why, and the report shows the other
//! alone. They are reported, not gated, until CI's first numbers say what each
//! can be held to, and `--instructions` leaves them out.
//!
//! With `--from FILE` it measures nothing, and reports the numbers of a
//! real machine instead: Dukovo's and Linux's, which the disk check
//! measures on it in turn and Linux's side saves in FILE (ADR 0124).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::{Firmware, Media};
use crate::process::{self, step};
use crate::qemu::{self, DirectBoot, Machine, Serial};
use crate::test::{self, Built, TestImage};
use crate::{Args, Context, Ctx, Result, VERSION, baseline, kernel, performance, pin, userspace};

/// The kernel command line of the benchmark boot.
const CMDLINE: &str = "qemu-exit selftest=bench";

/// The kernel command line of the POSIX benchmark boot: Spark runs the C
/// program of [`POSIX_SOURCE`] from the boot archive, and nothing else,
/// giving it a network capability for the loopback benchmarks, with the
/// benchmarks' disks, SD card and disc ([`disk_args`]), named without
/// their `/devices/` to fit the boot's command line, the Btrfs disk where
/// Spark mounts it, to compress what is written to it, as Linux mounts
/// it, and the image's git for the git benchmark.
const POSIX_CMDLINE: &str = "-- --compress vdb --posix --network /system/tests/posix/bench --network \
                             --disk vda --nvme nvme0n1 --sd mmcblk0 --disc cd0 \
                             --btrfs /volumes/vdb --git /bin/git";

/// What Linux's init, `linux-bench`, is given after its kernel command
/// line ([`LINUX_CMDLINE`]): the SD card and the DVD drive of the SD card
/// and disc benchmarks, which it waits for, as the SD host's module sets
/// its card up, and the AHCI module probes its ports, in the background.
const LINUX_INIT_ARGS: &str = "-- --sd /dev/mmcblk0 --disc /dev/sr0";

/// The kernel command line of the display rows' boot: Spark runs
/// `display-test cost` ([`DISPLAY_SOURCE`]) and nothing else.
const DISPLAY_CMDLINE: &str = "-- --posix /system/tests/posix/display-test cost";

/// What Linux's kernel and its init, `linux-bench`, are given for the
/// display rows' boot, after [`LINUX_CMDLINE`]. `vga=` has the firmware
/// set the mode that Radix's boot loader sets for Radix: mode 0x17a of
/// QEMU's VGA BIOS, 1280 by 800 at 32 bits a pixel, which Linux's
/// `simpledrm` then drives as Radix drives its firmware framebuffer.
const LINUX_DISPLAY_ARGS: &str = "vga=0x37a -- --only display";

/// What each system says of each card's screen before that card's rows:
/// a row is compared only between screens of one size.
const DISPLAY_SIZES: [&str; 2] = ["firmware shows 1280 by 800", "virtio shows 1024 by 768"];

/// How many motions of the mouse the input rows time, which each
/// program asks for by saying [`motions_wanted`], and the pause after
/// each: long enough for its reader to have gone back to waiting.
const MOTIONS: usize = 400;
const MOTION_PAUSE: Duration = Duration::from_millis(5);

/// The graphics card those boots have beside the VGA card whose
/// framebuffer the firmware sets up: a virtio one with one screen. Its
/// mouse is a virtio one too, bound to that screen ([`DISPLAY_SCREEN`]),
/// so that the motions sent to the screen reach it and no other pointer.
const DISPLAY_CARD: &str = "virtio-gpu-pci,id=video1,xres=1024,yres=768";
const DISPLAY_MOUSE: &str = "virtio-mouse-pci,display=video1";
const DISPLAY_SCREEN: &str = "video1";

/// The program that prints the display rows.
#[cfg(test)]
const DISPLAY_SOURCE: &str = include_str!("../../../userspace/programs/display-test/src/cost.rs");

/// `linux-bench --only display`'s source, to check Linux's side of the
/// display rows against what it prints.
#[cfg(test)]
const LINUX_DISPLAY_SOURCE: &str = include_str!("../../linux-bench/src/display.rs");

/// The size of each disk both systems' POSIX benchmarks read and write:
/// the 32 MiB they go through, with room.
const DISK_BYTES: usize = 64 << 20;

/// The files of each kind on the Btrfs disk ([`btrfs_disk`]), and the
/// size of each: what `BTRFS_FILES` and `BTRFS_FILE` are in
/// [`POSIX_SOURCE`].
const BTRFS_FILES: usize = 32;
const BTRFS_FILE_BYTES: usize = 1 << 20;

/// The Btrfs disk's size: its files, with room for what the benchmarks
/// write.
const BTRFS_DISK_BYTES: u64 = 192 << 20;

/// The POSIX benchmarks: one C program, which Radix's build makes for
/// Radix (`userspace::build`, with the other C test programs) and
/// [`posix_for_linux`] for Linux.
const POSIX_SOURCE: &str = "userspace/posix/bench.c";

/// The Linux virtual machine's command line: the serial console, no
/// restart after a panic, so that QEMU exits. Linux keeps its default
/// protections against the flaws of the CPU, as Radix keeps its own (ADR
/// 0790): like for like.
pub(crate) const LINUX_CMDLINE: &str = "console=ttyS0 panic=-1 quiet";

/// What both virtual machines get.
pub(crate) const VM_MEMORY: &str = "1G";
pub(crate) const VM_CPUS: u32 = 2;

/// The most time Radix may take for an operation, as a share of what
/// Linux takes in the same virtual machine, before `--gate` fails: parity
/// (ADR 0107). The noise of a shared CI runner is met with more runs
/// ([`MORE_RUNS`]), never with room above parity.
pub const GATE_RATIO: f64 = 1.00;

/// How many times `ob bench` measures Radix and Linux in turn under KVM,
/// unless `--runs` says otherwise. Each operation counts its fastest run
/// on each side: what the host adds (another job on the machine, two
/// virtual CPUs placed on one core, a virtual CPU waking up late) only
/// ever makes a run slower, and rarely hits the same operation every
/// time, while what the kernel costs is there in every run.
pub(crate) const RUNS: u32 = 3;

/// How many more times, at most, `ob bench --gate` measures Radix and
/// Linux in turn while an operation is over the gate after the first
/// runs. Each run can only lower each side's fastest time: a run the host
/// slowed is set aside on whichever side it fell, while what the kernel
/// costs is in every run, so a real difference stays (ADR 0107). A row
/// still over after four more runs almost never came under in more on the
/// same runner, so one still close to the gate then is measured again on
/// another ([`CLOSE_RATIO`], ADR 0926).
pub const MORE_RUNS: u32 = 4;

/// The most time Radix may take for an operation, as a share of Linux's,
/// for a row over the gate to count as close to it, under
/// `--defer-close`. A host that slows one side's every run on a machine,
/// as a cross-CPU wake-up on some Intel runners does, keeps a row a few
/// percent over in all of [`RUNS`] and [`MORE_RUNS`], so more runs on the
/// same machine do not help, and another machine is the measurement left
/// (ADR 0559). Beyond this the loss is too large to be such a host's, and
/// the gate fails at once. The bar is still [`GATE_RATIO`]: a close row
/// passes only when the other runner measures it at parity or under.
pub const CLOSE_RATIO: f64 = 1.10;

/// The file in `out/bench/` where `--defer-close` names the close rows,
/// one a line, when they are the only ones over the gate; CI runs the
/// gate again on another runner when it is there.
pub const CLOSE_LIST: &str = "close.txt";

/// How long the benchmark boot may take: minutes under KVM, about three
/// without it.
pub(crate) const TIMEOUT: Duration = Duration::from_mins(15);

/// QEMU's instruction counting: each instruction advances the guest's
/// clock by 2^0 ns, and the clock does not run ahead to catch up with the
/// host's.
const ICOUNT: &str = "shift=0,align=off";

/// The most instructions, user and kernel, that an operation on one CPU
/// may take under `--instructions` before `--gate` fails: what it took
/// when the budget was set, plus a tenth, rounded up to two significant
/// figures (the count it was set from is in the comment). Operations on
/// two CPUs depend on how QEMU interleaves the CPUs, and its clock runs on
/// while one waits, so they have no budget; nor do the disk transfers
/// and the Btrfs rows, which wait for the disk or start writing to it. The
/// container rows have none either: each takes minutes under counting, and
/// their machine ([`test::container_bench`]) does not run with
/// `--instructions`. A change that makes an operation longer raises its
/// budget in the same pull request, and says why. A mouse's motion has a
/// budget for the middle one of the 400, which counts alike from run to
/// run; the one that 99 in 100 were faster than has none, as it is the
/// motions that met a timer or another interrupt on their way.
pub const BUDGETS: &[(&str, u64)] = &[
    ("syscall_null", 220),                     // 192, with the thunks (ADR 0793)
    ("syscall_yield", 740),                    // 669, with the thunks (ADR 0793)
    ("cap_info", 500),                         // 446, with the thunks (ADR 0793)
    ("random_words", 2_500),                   // 2,221
    ("context_switch", 1_300),                 // 1,107, with the CPU's protections (ADR 0791)
    ("fresh_page", 11_000),                    // 9,870, with record locks on frame and memory
    ("tlb_local", 3_700),                      // 3,361, with the thunks (ADR 0793)
    ("file_open_close", 4_400),                // 3,966, with the CPU's protections (ADR 0791)
    ("file_stat", 2_100),                      // 1,829, with the thunks (ADR 0793)
    ("file_read_4k", 5_400),                   // 4,896
    ("file_write_4k", 6_000),                  // 5,368, the cache's write made for tmpfs (ADR 1010)
    ("endpoint_call_same_cpu", 6_200),         // 5,549
    ("notification_pingpong_same_cpu", 6_200), // 5,566
    ("channel_roundtrip_same_cpu", 5_100),     // 4,587
    ("ring_roundtrip_same_cpu", 9_400),        // 8,489
    ("posix_fork_wait", 180_000),              // 156,936, page walks calling directly (ADR 1010)
    ("posix_fork_exec_wait", 500_000),         // 449,015, page walks calling directly (ADR 1010)
    ("posix_pipe_mib", 2_500_000),             // 2,193,280, both copies by `rep movsb`
    ("posix_signal", 6_400),                   // 5,738, with the thunks (ADR 0793)
    ("posix_poll", 1_300),                     // 1,092
    ("posix_events_idle", 4_900),              // 4,382, one ready pipe among 1,000 watched
    ("posix_poll_idle", 160_000),              // 139,749, 1,001 pipes, with the thunks (ADR 0793)
    ("posix_futex_same_cpu", 5_800),           // 5,213, with the thunks (ADR 0793)
    ("posix_futex_shared_same_cpu", 6_200),    // 5,626, with the thunks (ADR 0793)
    ("posix_tcp_connect", 71_000),             // 64,734, beside 11 idle sockets (ADR 0550)
    ("posix_tcp_roundtrip_same_cpu", 13_000),  // 10,930, with the thunks (ADR 0793)
    ("posix_udp_roundtrip_same_cpu", 15_000),  // 13,189, straight across (ADR 0553)
    ("posix_tcp_mib", 2_500_000),              // 2,227,604, both copies by `rep movsb`
    ("display_check", 7_700),                  // 6,953
    ("display_change_queued", 11_000),         // 9,405
    ("display_change_firmware", 2_000_000),    // 1,809,533, 1280 by 800, in order (ADR 0718)
    ("display_small_firmware", 29_000),        // 26,051, rows of 256 bytes by registers (ADR 0775)
    ("display_pointer_firmware", 46_000),      // 41,165, a solid pointer of 32 by 32, likewise
    ("display_change_virtio", 14_000),         // 12,586
    ("display_small_virtio", 13_000),          // 11,827
    ("display_pointer_virtio", 2_900),         // 2,606
    ("input_to_reader", 8_600),                // 7,793, with domains' CPU time (ADR 0940)
];

/// The most of one kernel event an operation may take, on average,
/// under `--instructions` before `--gate` fails: what no budget of
/// instructions holds. A mouse's motion whose reader is woken on another
/// CPU counts a few hundred instructions more, inside its budget, and
/// under a hypervisor takes several times as long. Its interrupt, the
/// driver's thread and the reader share a CPU (ADR 0710), so a motion
/// sends no interrupt to another: 2 or 3 of the 400 met one on their
/// way.
const EVENT_LIMITS: &[(&str, &str, f64)] = &[("input_to_reader", "ipis", 0.1)];

/// One measurement: a `BENCH name=... ns=... iterations=...` line.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub name: String,
    pub ns: f64,
    pub iterations: u64,
}

/// What the kernel did during one benchmark group: a `BENCHCOUNT
/// group=... rounds=... switches=... ...` line.
#[derive(Clone, Debug, PartialEq)]
pub struct Counts {
    pub group: String,
    pub rounds: u64,
    pub events: Vec<(String, u64)>,
}

/// The events of [`Counts`], in the report's order, with their headings.
const EVENTS: &[(&str, &str)] = &[
    ("switches", "Switches"),
    ("timer_writes", "Timer writes"),
    ("ipis", "IPIs"),
    ("halts", "Halts"),
    ("polls", "Polls"),
    ("shootdown_wait_ns", "Waiting for TLB flushes"),
    ("shootdowns_left", "Flushes left to the host"),
    ("idle_here_ns", "Idle on its CPU"),
    ("busy_elsewhere_ns", "Busy elsewhere"),
];

/// A row of the report: a Radix benchmark and the Linux one closest to it.
struct Row {
    radix: &'static str,
    what: &'static str,
    linux: Option<(&'static str, &'static str)>,
    /// Whether the gate holds the row to [`GATE_RATIO`].
    gate: Gate,
    /// Whether Linux's number is the runner's own, outside the virtual
    /// machine: for a row that runs a program the virtual machine's
    /// initramfs does not have, such as a container runtime.
    host: bool,
}

/// Whether the gate holds a row to [`GATE_RATIO`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gate {
    /// It does.
    Held,
    /// Not yet: the row is reported only until Radix first reaches
    /// parity on it, and then held for good (ADRs 0294 and 0353).
    Yet,
    /// Never: nearly all of the row's time, on both systems, is QEMU
    /// emulating the device a byte at a time, so its ratio is the
    /// runner's noise around 1.00 and says nothing of either system.
    Emulated,
}

impl Row {
    /// Whether the gate holds the row to [`GATE_RATIO`].
    const fn gated(&self) -> bool {
        matches!(self.gate, Gate::Held)
    }
}

const fn row(
    radix: &'static str,
    what: &'static str,
    linux: &'static str,
    how: &'static str,
) -> Row {
    Row { radix, what, linux: Some((linux, how)), gate: Gate::Held, host: false }
}

/// A row of the POSIX benchmarks, which have the same name on both.
const fn posix(name: &'static str, what: &'static str) -> Row {
    Row {
        radix: name,
        what,
        linux: Some((name, "the same C program, on glibc")),
        gate: Gate::Held,
        host: false,
    }
}

/// A row of the POSIX benchmarks' disk transfers: on Linux, of the same
/// disk opened with `O_DIRECT`.
const fn disk(name: &'static str, what: &'static str) -> Row {
    Row {
        radix: name,
        what,
        linux: Some((name, "the same C program, on glibc, `O_DIRECT`")),
        gate: Gate::Held,
        host: false,
    }
}

/// A row of the POSIX benchmarks' files on the Btrfs disk: on Linux, on
/// its own Btrfs, mounted with no options.
const fn btrfs(name: &'static str, what: &'static str) -> Row {
    Row {
        radix: name,
        what,
        linux: Some((name, "the same C program, on glibc, on Linux's Btrfs")),
        gate: Gate::Held,
        host: false,
    }
}

/// A row of the static Linux program `linux-bench --only linux`, which is
/// run unchanged on Linux and, under the Linux personality (ADR 0610), on
/// Radix, under `linux run` ([`test::linux_bench`]): the one program prints
/// both columns' numbers. Reported only until Radix reaches parity on the
/// row, and held from then on: a row is gated when a run has shown it at
/// 1.00 of Linux or better, and the others say so here.
const fn linux_program(name: &'static str, what: &'static str) -> Row {
    Row {
        radix: name,
        what,
        linux: Some((name, "the same static program, on Linux")),
        gate: Gate::Yet,
        host: false,
    }
}

/// A row of the containers: Hull, or Podman with Hull, on Dukovo against
/// runc, or crun, or Podman with crun, or namespaces joined by a veth pair,
/// on the runner's own Linux, which the virtual machine's initramfs has no
/// runtime for: `linux` says what that is, and the rows' numbers for it are
/// [`bench_containers`]'s. Dukovo's side is the program of
/// `userspace/posix/bench.c` with `--containers`, on a machine of its own
/// ([`test::container_bench`]). Reported only until CI's first numbers say
/// the ratio each can be held to, which the step's owner decides from them.
const fn container(name: &'static str, what: &'static str, linux: &'static str) -> Row {
    Row { radix: name, what, linux: Some((name, linux)), gate: Gate::Yet, host: true }
}

/// The report's rows, in order.
const ROWS: &[Row] = &[
    row("syscall_null", "System call, entry and exit only", "getppid", "getppid(2)"),
    row("syscall_yield", "Yield with nothing else to run", "sched_yield", "sched_yield(2)"),
    row("cap_info", "Capability method (`info`)", "fcntl_getfd", "fcntl(2) F_GETFD"),
    row("random_words", "64 random bytes", "getrandom_64", "getrandom(2), 64 bytes"),
    row(
        "context_switch",
        "Context switch between two programs yielding, one CPU",
        "context_switch",
        "two processes calling sched_yield(2), per switch",
    ),
    row(
        "fresh_page",
        "Fresh zeroed page: made, mapped, written, given back",
        "fresh_page",
        "mmap(2), first-touch fault, munmap(2)",
    ),
    row(
        "tlb_local",
        "Page mapped and unmapped in a space no other CPU runs",
        "tlb_local",
        "mprotect(2) off and on, no other thread",
    ),
    row(
        "tlb_shootdown",
        "Page unmapped while its space runs on the other CPU",
        "tlb_shootdown",
        "mprotect(2) off and on, a thread on the other CPU",
    ),
    row(
        "memory_copy",
        "Memory copy, per MiB (32 MiB buffers, `rep movsb`)",
        "memory_copy",
        "the same copy",
    ),
    row(
        "file_open_close",
        "File opened by name beneath a directory, then closed (tmpfs)",
        "file_open_close",
        "openat(2) and close(2), tmpfs",
    ),
    row("file_stat", "File status by name (tmpfs)", "file_stat", "fstatat(2), tmpfs"),
    row(
        "file_read_4k",
        "4 KiB read from a file's page in memory (tmpfs)",
        "file_read_4k",
        "pread(2), 4 KiB, tmpfs",
    ),
    row(
        "file_write_4k",
        "4 KiB written over a file's page in memory (tmpfs)",
        "file_write_4k",
        "pwrite(2), 4 KiB, tmpfs",
    ),
    row(
        "endpoint_call_same_cpu",
        "Endpoint call and reply, one CPU",
        "pipe_roundtrip_same_cpu",
        "pipe round trip",
    ),
    row(
        "endpoint_call_cross_cpu",
        "Endpoint call and reply, two CPUs",
        "pipe_roundtrip_cross_cpu",
        "pipe round trip",
    ),
    row(
        "notification_pingpong_same_cpu",
        "Notification ping-pong, one CPU",
        "eventfd_roundtrip_same_cpu",
        "eventfd round trip",
    ),
    row(
        "notification_pingpong_cross_cpu",
        "Notification ping-pong, two CPUs",
        "eventfd_roundtrip_cross_cpu",
        "eventfd round trip",
    ),
    row(
        "channel_roundtrip_same_cpu",
        "Shared-memory channel round trip, one CPU",
        "futex_pingpong_same_cpu",
        "futex ping-pong",
    ),
    row(
        "channel_roundtrip_cross_cpu",
        "Shared-memory channel round trip, two CPUs",
        "futex_pingpong_cross_cpu",
        "futex ping-pong",
    ),
    row(
        "ring_roundtrip_same_cpu",
        "Ring round trip (`msg_ring`), one CPU",
        "unix_socket_roundtrip_same_cpu",
        "Unix socket round trip",
    ),
    row(
        "ring_roundtrip_cross_cpu",
        "Ring round trip (`msg_ring`), two CPUs",
        "unix_socket_roundtrip_cross_cpu",
        "Unix socket round trip",
    ),
    row(
        "syscall_null_parallel",
        "System call, on both CPUs at once",
        "getppid_parallel",
        "getppid(2) on two threads",
    ),
    row(
        "cap_info_parallel",
        "Capability method, on both CPUs at once",
        "fcntl_getfd_parallel",
        "fcntl(2) F_GETFD on two threads",
    ),
    row(
        "random_words_parallel",
        "64 random bytes, on both CPUs at once",
        "getrandom_64_parallel",
        "getrandom(2) on two threads",
    ),
    row(
        "endpoint_call_parallel",
        "Endpoint call and reply, a pair on each CPU at once",
        "pipe_roundtrip_parallel",
        "pipe round trip, a pair of threads on each CPU",
    ),
    posix("posix_fork_wait", "POSIX: process made and waited for (`fork`, `_exit`, `waitpid`)"),
    posix("posix_fork_exec_wait", "POSIX: program run and waited for (`fork`, `execv`, `waitpid`)"),
    posix(
        "posix_pipe_mib",
        "POSIX: pipe throughput, per MiB (64 KiB writes, two processes, one CPU)",
    ),
    posix("posix_signal", "POSIX: signal sent to itself and handled (`kill`, handler, return)"),
    posix("posix_poll", "POSIX: `poll` on a pipe with data to read"),
    posix(
        "posix_events_idle",
        "POSIX: an event queue's wait for one ready pipe among 1000 idle ones (kqueue on Radix, epoll on Linux)",
    ),
    Row {
        radix: "posix_poll_idle",
        what: "POSIX: `poll` on 1001 pipes, one ready",
        linux: Some(("posix_poll_idle", "the same C program, on glibc")),
        // Reported only until Radix reaches parity (ADRs 0353, 0354): each
        // descriptor's slot, record and object are read apart.
        gate: Gate::Yet,
        host: false,
    },
    posix(
        "posix_futex_same_cpu",
        "POSIX: futex wake and wait each way (semaphores), two threads, one CPU",
    ),
    posix(
        "posix_futex_cross_cpu",
        "POSIX: futex wake and wait each way (semaphores), two threads, two CPUs",
    ),
    posix(
        "posix_futex_asleep_cross_cpu",
        "POSIX: futex wake-up of a thread asleep on another CPU, each way (semaphores), less the 5 µs each thread holds the turn",
    ),
    posix(
        "posix_futex_shared_same_cpu",
        "POSIX: futex wake and wait each way (semaphores in shared memory), two processes, one CPU",
    ),
    posix(
        "posix_futex_shared_cross_cpu",
        "POSIX: futex wake and wait each way (semaphores in shared memory), two processes, two CPUs",
    ),
    posix(
        "posix_tcp_connect",
        "Net: TCP connection made, taken and closed over loopback (`connect`, `accept`, `close`)",
    ),
    posix(
        "posix_tcp_roundtrip_same_cpu",
        "Net: a byte there and back over a TCP connection on loopback, two processes, one CPU",
    ),
    posix(
        "posix_tcp_roundtrip_cross_cpu",
        "Net: a byte there and back over a TCP connection on loopback, two processes, two CPUs",
    ),
    posix(
        "posix_udp_roundtrip_same_cpu",
        "Net: a UDP datagram there and back on loopback, two processes, one CPU",
    ),
    posix(
        "posix_udp_roundtrip_cross_cpu",
        "Net: a UDP datagram there and back on loopback, two processes, two CPUs",
    ),
    posix(
        "posix_tcp_mib",
        "Net: TCP throughput on loopback, per MiB (64 KiB writes, two processes, one CPU)",
    ),
    disk("posix_disk_read_4k", "Disk: 4 KiB read raw from a virtio disk (`pread`)"),
    disk("posix_disk_write_4k", "Disk: 4 KiB written raw to a virtio disk (`pwrite`)"),
    disk("posix_disk_read_64k", "Disk: 64 KiB read raw from a virtio disk"),
    disk("posix_disk_write_64k", "Disk: 64 KiB written raw to a virtio disk"),
    disk("posix_disk_read_mib", "Disk: 1 MiB read raw from a virtio disk"),
    disk("posix_disk_write_mib", "Disk: 1 MiB written raw to a virtio disk"),
    disk("posix_crypt_read_4k", "Disk: 4 KiB read from an encrypted virtio disk (`pread`)"),
    disk("posix_crypt_write_4k", "Disk: 4 KiB written to an encrypted virtio disk (`pwrite`)"),
    disk("posix_crypt_read_mib", "Disk: 1 MiB read from an encrypted virtio disk"),
    disk("posix_crypt_write_mib", "Disk: 1 MiB written to an encrypted virtio disk"),
    disk("posix_nvme_read_4k", "Disk: 4 KiB read raw from an NVMe disk (`pread`)"),
    disk("posix_nvme_write_4k", "Disk: 4 KiB written raw to an NVMe disk (`pwrite`)"),
    disk("posix_nvme_read_64k", "Disk: 64 KiB read raw from an NVMe disk"),
    disk("posix_nvme_write_64k", "Disk: 64 KiB written raw to an NVMe disk"),
    disk("posix_nvme_read_mib", "Disk: 1 MiB read raw from an NVMe disk"),
    disk("posix_nvme_write_mib", "Disk: 1 MiB written raw to an NVMe disk"),
    disk("posix_sd_read_4k", "SD: 4 KiB read raw from an SD card in a PCI reader (`pread`)"),
    disk("posix_sd_write_4k", "SD: 4 KiB written raw to an SD card in a PCI reader (`pwrite`)"),
    // QEMU's sdhci-pci moves each byte of a transfer through the card's
    // emulation one call at a time: 64 KiB takes it some 14 ms and 1 MiB
    // over 200 ms, the same for both systems, and how fast it goes moves
    // with how the host runs QEMU's threads by more than either system's
    // own work, which the 4 KiB rows show (ADR 0552).
    Row {
        gate: Gate::Emulated,
        ..disk("posix_sd_read_64k", "SD: 64 KiB read raw from an SD card in a PCI reader")
    },
    Row {
        gate: Gate::Emulated,
        ..disk("posix_sd_write_64k", "SD: 64 KiB written raw to an SD card in a PCI reader")
    },
    Row {
        gate: Gate::Emulated,
        ..disk("posix_sd_read_mib", "SD: 1 MiB read raw from an SD card in a PCI reader")
    },
    Row {
        gate: Gate::Emulated,
        ..disk("posix_sd_write_mib", "SD: 1 MiB written raw to an SD card in a PCI reader")
    },
    disk("posix_disc_read_64k", "Disc: 64 KiB read raw from a DVD in an AHCI drive"),
    disk("posix_disc_read_mib", "Disc: 1 MiB read raw from a DVD in an AHCI drive"),
    btrfs(
        "posix_btrfs_read_mib",
        "Btrfs: a 1 MiB file read from a virtio disk, its checksums checked, per file",
    ),
    btrfs(
        "posix_btrfs_read_zstd_mib",
        "Btrfs: a 1 MiB file of text read from a virtio disk and uncompressed (zstd), per file",
    ),
    btrfs("posix_btrfs_create", "Btrfs: a file made, 4 KiB written, closed and removed, unsynced"),
    btrfs("posix_btrfs_fsync", "Btrfs: 4 KiB written over a file and made durable with fsync"),
    // Reported only until Radix reaches parity (docs/deferred.md).
    Row {
        gate: Gate::Yet,
        ..btrfs(
            "posix_map_file_read",
            "Btrfs: a 16 MiB file in memory mapped, a byte of each page read, unmapped (`mmap`), per MiB",
        )
    },
    Row {
        gate: Gate::Yet,
        ..btrfs(
            "posix_map_file_write",
            "Btrfs: a store to each page of a mapped 16 MiB file, made durable with `msync`, per MiB",
        )
    },
    btrfs(
        "posix_btrfs_write_zstd_mib",
        "Btrfs: a 1 MiB file of text written, compressed (zstd) and synced with 31 others, per file",
    ),
    Row {
        radix: "posix_git_status",
        what: "git: `git status` in a repository of 1,000 committed files, none changed",
        linux: Some(("posix_git_status", "the same git release, built static on glibc")),
        // Reported only until Radix reaches parity (ADR 0294).
        gate: Gate::Yet,
        host: false,
    },
    linux_program("lx_syscall_null", "Linux program: system call, entry and exit only (`getppid`)"),
    linux_program(
        "lx_clone_thread",
        "Linux program: thread made and joined (`clone`, `exit`, a futex wake)",
    ),
    linux_program(
        "lx_fork_exec_wait",
        "Linux program: program run and waited for (`fork`, `execve`, `wait4`)",
    ),
    linux_program(
        "lx_epoll_wait",
        "Linux program: epoll's wait for one ready pipe among 1000 idle ones (`epoll_wait`)",
    ),
    linux_program("lx_futex_wake", "Linux program: futex wake with no waiter (`FUTEX_WAKE`)"),
    linux_program(
        "lx_clock_gettime",
        "Linux program: monotonic clock read through the vDSO (`clock_gettime`)",
    ),
    linux_program(
        "lx_forwarded_null",
        "Linux program: a call Dukovo's linuxd answers (`personality(0xffffffff)`)",
    ),
    linux_program(
        "lx_seccomp_null",
        "Linux program: system call under Podman's seccomp profile, which it always allows (`getppid`)",
    ),
    linux_program(
        "lx_seccomp_filtered",
        "Linux program: a call whose argument Podman's seccomp profile checks (`personality`)",
    ),
    container(
        crate::bench_containers::START_ROW,
        "Container: `hull run` of busybox `true`, from create to exit",
        "runc, or crun, on the runner's Linux, the same bundle",
    ),
    container(
        crate::bench_containers::EXEC_ROW,
        "Container: `hull exec` of `true` in a running container",
        "runc, or crun, on the runner's Linux, the same bundle",
    ),
    container(
        crate::bench_containers::TCP_SEGMENT_ROW,
        "Container: a 64-byte request and its response between two containers on one segment of Hull's network, on one TCP connection (`pingpong` in each)",
        "`pingpong` in two network namespaces joined by a veth pair, the same exchange",
    ),
    container(
        crate::bench_containers::TCP_CARRIED_ROW,
        "Container: a 64-byte request and its response from a container to a server of the benchmark program on the machine, at the segment's gateway, on one TCP connection",
        "`pingpong` in a network namespace, through pasta if the runner has it, else a veth pair, to a server on the runner's network, the same exchange",
    ),
    container(
        crate::bench_containers::PODMAN_RUN_ROW,
        "Container: `podman run --rm busybox true`, from the command to its exit",
        "Podman with crun on the runner's Linux, the same image from the same OCI archive",
    ),
    container(
        crate::bench_containers::NGINX_ROW,
        "Container: one request for nginx's page, on one of 8 keep-alive connections, through a published port",
        "nginx in a container under Podman with crun on the runner's Linux, the same image, settings and client",
    ),
    container(
        crate::bench_containers::FREEZE_ROW,
        "Container: `hull pause` and then `hull resume` of a container of 64 busy processes",
        "`runc pause` and `runc resume` on the same image, where the runner has cgroup v2",
    ),
    container(
        crate::bench_containers::SWITCH_LIMITED_ROW,
        "A byte through two pipes between two CPUs, in a container whose CPU quota is four CPUs (`pingpong pipes`); the target is within 5 percent of `pipe_roundtrip_cross_cpu`",
        "the same program on the runner's Linux with no quota",
    ),
    container(
        crate::bench_containers::CHECKPOINT_ROW,
        "Container: `podman container checkpoint --leave-running` of a container that has written 64 MiB, from the command to its end",
        "Podman with runc and CRIU on the runner's Linux as root (waits as a deferred row where CRIU is not installed), the same container",
    ),
    container(
        crate::bench_containers::RESTORE_ROW,
        "Container: `podman container restore` of that container after a checkpoint that stopped it, from the command to its end",
        "Podman with runc and CRIU on the runner's Linux as root, the same container",
    ),
];

/// A row of the display boots that Linux has a like of: reported only
/// until Radix first reaches parity on it, as every new row is.
const fn display(
    radix: &'static str,
    what: &'static str,
    linux: &'static str,
    how: &'static str,
) -> Row {
    Row { radix, what, linux: Some((linux, how)), gate: Gate::Yet, host: false }
}

/// A row of the display boots that Linux has no like of.
const fn display_alone(radix: &'static str, what: &'static str) -> Row {
    Row { radix, what, linux: None, gate: Gate::Yet, host: false }
}

/// The rows of the display boots, after [`ROWS`] in each report: the
/// display layer's (`display-test cost`, ADR 0700) on the firmware's
/// framebuffer, which is a copy the kernel makes, and on a virtio card,
/// which is commands queued for the host; then an input event's way
/// from its time stamp to its reader (ADR 0706).
///
/// Radix's rows are the time that passed, and so are Linux's (`linux-bench`
/// prints them as `<row>_passed`), but for the two that its virtio
/// driver holds until the next of the 60 frames a second it counts: a
/// whole picture and a small change on that card are the calling
/// thread's processor time, since that wait is no cost of the change.
/// Processor time is never more than the time that passed, so those two
/// lean Linux's way. Two rows have no
/// like on Linux. A change left to wait in the place of the one before
/// is refused there while the one before has not shown (EBUSY). And
/// `simpledrm` has no pointer plane: a desktop draws the pointer into
/// its own picture.
const DISPLAY_ROWS: &[Row] = &[
    display(
        "display_check",
        "Display: a change of a main plane's picture, checked only",
        "drm_check_passed",
        "DRM atomic commit of another framebuffer, with TEST_ONLY",
    ),
    display_alone(
        "display_change_queued",
        "Display: that change checked and left to wait for the beat, in the place of the one before",
    ),
    display(
        "display_change_firmware",
        "Display: a new 1280x800 picture shown at once, firmware framebuffer",
        "drm_flip_firmware_passed",
        "that commit made, `simpledrm`",
    ),
    display(
        "display_small_firmware",
        "Display: 64x64 pixels shown at once, firmware framebuffer",
        "drm_dirty_firmware_passed",
        "DIRTYFB of 64x64 pixels, `simpledrm`",
    ),
    display_alone(
        "display_pointer_firmware",
        "Display: a solid 32x32 pointer moved, firmware framebuffer",
    ),
    display(
        "display_change_virtio",
        "Display: a new 1024x768 picture shown at once, virtio",
        "drm_flip_virtio",
        "that commit made, `virtio_gpu`: the thread's processor time",
    ),
    display(
        "display_small_virtio",
        "Display: 64x64 pixels shown at once, virtio",
        "drm_dirty_virtio",
        "DIRTYFB of 64x64 pixels, `virtio_gpu`: the thread's processor time",
    ),
    display(
        "display_pointer_virtio",
        "Display: the pointer moved, virtio",
        "drm_cursor_virtio_passed",
        "MODE_CURSOR move, `virtio_gpu`",
    ),
    display(
        "input_to_reader",
        "Input: a mouse's motion, from its time stamp to its reader having read it: the middle of 400",
        "evdev_to_reader",
        "the same, on the mouse's event device",
    ),
    display(
        "input_to_reader_p99",
        "Input: that, for the motion that 99 in 100 were faster than",
        "evdev_to_reader_p99",
        "the same, on the mouse's event device",
    ),
];

/// Every row of the reports: [`ROWS`], then [`DISPLAY_ROWS`].
fn rows() -> impl Iterator<Item = &'static Row> {
    ROWS.iter().chain(DISPLAY_ROWS)
}

/// `ob bench`.
pub fn command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    if let Some(commit) = args.value("--affected")? {
        args.finish()
            .map_err(|err| err.hint("--affected measures nothing, so it takes no other option"))?;
        return affected_by(ctx, &commit);
    }
    // It has its own --gate, --runs and --summary.
    if args.flag("--dukui") {
        return crate::dukui_speed::command(ctx, args);
    }
    let linux = !args.flag("--no-linux");
    let instructions = args.flag("--instructions");
    let gate = args.flag("--gate");
    let defer_close = args.flag("--defer-close");
    let runs = args.value("--runs")?;
    let summary = args.value("--summary")?;
    let public = args.value("--public")?;
    let given_kernel = args.value("--linux-kernel")?;
    let from = args.value("--from")?;
    let shell = args.flag("--shell");
    let scaling = args.flag("--scaling");
    let display_only = args.flag("--display");
    let desktop_only = args.flag("--desktop");
    let profile = args.profile(&ctx.config)?;
    args.finish()?;
    let runs = match runs {
        Some(value) => value.parse::<u32>().ok().filter(|&runs| runs > 0).ok_or_else(|| {
            crate::Error::new(format!("--runs takes a number of runs, not `{value}`"))
        })?,
        None if instructions => 1,
        None if public.is_some() => performance::PUBLIC_RUNS,
        None => RUNS,
    };
    if public.is_some()
        && (gate
            || defer_close
            || instructions
            || shell
            || scaling
            || from.is_some()
            || display_only
            || desktop_only
            || !linux
            || given_kernel.is_some()
            || std::env::var_os("OB_LINUX_KERNEL").is_some())
    {
        crate::bail!(
            "--public measures for dukovo.org against the pinned Linux, keeping every run and \
             measuring none again to win, so it takes only --runs and --summary, and no \
             OB_LINUX_KERNEL (ADR 1001)"
        );
    }
    if display_only && (gate || instructions || shell || scaling || from.is_some()) {
        crate::bail!(
            "--display measures the display and input rows alone, a look and no gate, so it \
             takes none of --gate, --instructions, --shell, --scaling and --from"
        );
    }
    if desktop_only && (display_only || gate || instructions || shell || scaling || from.is_some())
    {
        crate::bail!(
            "--desktop measures the desktop's rows alone, a look and no gate, so it takes none \
             of --display, --gate, --instructions, --shell, --scaling and --from"
        );
    }
    if defer_close && (!gate || instructions || shell || scaling || from.is_some()) {
        crate::bail!(
            "--defer-close hands a close timing gate on to another runner, so it takes --gate \
             and none of --instructions, --shell, --scaling and --from"
        );
    }
    if shell {
        return crate::shellbench::command(ctx, summary.as_deref());
    }
    if scaling {
        if instructions || from.is_some() {
            crate::bail!(
                "--scaling takes only --gate, --no-linux, --runs, --linux-kernel and --summary"
            );
        }
        if gate && !linux {
            crate::bail!("--gate compares with Linux, so it cannot go with --no-linux");
        }
        return crate::scaling::command(
            ctx,
            profile,
            runs,
            linux,
            gate,
            given_kernel,
            summary.as_deref(),
        );
    }
    if let Some(path) = from {
        if gate || instructions || !linux || given_kernel.is_some() {
            crate::bail!(
                "--from reports the numbers of a real machine, which are a check, not a gate, \
                 so it takes only --summary"
            );
        }
        return from_machine(ctx, &path, summary.as_deref());
    }
    if gate && !linux && !instructions {
        crate::bail!("--gate compares with Linux, so it cannot go with --no-linux");
    }
    if instructions && runs > 1 {
        crate::bail!("--instructions counts the same every run, so it takes no --runs");
    }

    qemu::require_qemu()?;
    let built =
        Built { kernel: kernel::build(ctx, profile)?, programs: userspace::build(ctx, profile)? };
    let dir = ctx.out.join("bench");
    process::create_dir(&dir)?;
    let close_list = dir.join(CLOSE_LIST);
    let _ = std::fs::remove_file(&close_list);
    let image = test::build_test_image(ctx, &built, &dir, TestImage::Plain, false)?;
    if display_only {
        let linux = linux.then_some(given_kernel);
        return time_display_alone(ctx, &dir, &image, linux, runs, summary.as_deref());
    }
    if desktop_only {
        let linux = linux.then_some(given_kernel);
        return crate::desktop_bench::command(ctx, &dir, &image, linux, runs, summary.as_deref());
    }
    let btrfs = btrfs_disk(ctx, &dir)?;
    if instructions {
        return count_instructions(ctx, &dir, &image, &btrfs, gate, summary.as_deref());
    }
    let kvm = qemu::kvm_available();
    if !kvm {
        eprintln!(
            "    No KVM: QEMU emulates every instruction, so the Radix numbers measure the \
             emulator, not the kernel. One run only."
        );
    }
    if public.is_some() && !kvm {
        crate::bail!(
            "--public publishes timings, and without KVM QEMU's emulator is what they would time"
        );
    }
    let runs = if kvm { runs } else { 1 };
    let posix_linux = if linux { Some(posix_for_linux(ctx, &dir)?) } else { None };
    let git_linux = if linux { Some(git_for_linux(ctx)?) } else { None };
    let vm_kernel = match &posix_linux {
        Some(_) if !kvm => {
            eprintln!(
                "    No KVM: the Linux virtual machine would measure the emulator too, so it \
                 does not run."
            );
            None
        }
        Some(posix) => {
            Some(linux_vm_boot(ctx, &dir, Some(posix), git_linux.as_deref(), given_kernel)?)
        }
        None => None,
    };
    test::ready_bench_machines(ctx)?;
    let timing = Timing {
        ctx,
        built: &built,
        dir: &dir,
        image: &image,
        btrfs: &btrfs,
        kvm,
        vm: vm_kernel.as_ref(),
    };
    let mut numbers = Numbers {
        vm_release: match &vm_kernel {
            Some((kernel, _)) => Some(release_of(kernel)?),
            None => None,
        },
        runs: 0,
        more: 0,
        radix: Vec::new(),
        machines: Vec::new(),
        counts: Vec::new(),
        host: HostCounts::default(),
        display_only: false,
        linux_vm: Vec::new(),
        linux_host: Vec::new(),
    };
    if let Some(path) = &public {
        return publish(&timing, &mut numbers, runs, path, summary.as_deref());
    }
    for run in 1..=runs {
        let of = if runs > 1 { format!(", run {run} of {runs}") } else { String::new() };
        let boots: &[Boot] = if run == 1 { &Boot::FIRST_RUN } else { &Boot::EVERY_RUN };
        timing.run(&mut numbers, boots, &of)?;
    }
    if gate && kvm && !numbers.linux_vm.is_empty() {
        while numbers.more < MORE_RUNS {
            let over = over_gate(&numbers);
            if over.is_empty() {
                break;
            }
            let boots = boots_again(&numbers, &over);
            numbers.more += 1;
            step(&format!(
                "Over the gate after {} runs: {}. Measuring {} and Linux in its virtual machine \
                 again",
                numbers.runs,
                listed(&over),
                boots.iter().map(|boot| boot.what()).collect::<Vec<_>>().join(", ")
            ));
            let of = format!(", run {} of at most {}", numbers.runs + 1, runs + MORE_RUNS);
            timing.run(&mut numbers, &boots, &of)?;
        }
    }
    if let Some(posix) = &posix_linux {
        numbers.linux_host = linux_numbers(ctx, posix, git_linux.as_deref())?;
        numbers.linux_host.extend(crate::bench_containers::host_numbers(ctx, &dir)?);
    }

    write_reports(ctx, &dir, &numbers, kvm, summary.as_deref())?;
    if gate {
        if defer_close && hand_on_close(ctx, &numbers, &close_list)? {
            return Ok(());
        }
        check_gate(&numbers)?;
        step(
            "Performance gate passed: Radix is as fast as Linux in the same virtual machine, \
             or faster, at every operation",
        );
    }
    Ok(())
}

/// The Linux kernel the virtual machine boots, `given` or else the
/// pinned one, and the initramfs of [`linux_init`] for it, with the POSIX
/// benchmarks `posix` and `git` where they are given.
pub(crate) fn linux_vm_boot(
    ctx: &Ctx,
    dir: &Path,
    posix: Option<&Path>,
    git: Option<&Path>,
    given: Option<String>,
) -> Result<(PathBuf, PathBuf)> {
    let (kernel, modules) = match linux_kernel(given)? {
        Some(kernel) => (kernel, None),
        None => {
            let pinned = baseline::fetch(ctx)?;
            (pinned.kernel, Some(pinned.modules))
        }
    };
    let initrd = linux_init(ctx, dir, posix, git, &kernel, modules.as_deref())?;
    Ok((kernel, initrd))
}

/// `ob bench --display`: the display and input rows alone, each system
/// in the boot the whole benchmark gives them, for work on those rows.
/// `linux` is the kernel given for Linux's side, if it is measured.
/// Nothing is gated, and the whole benchmark's report is left as it is.
fn time_display_alone(
    ctx: &Ctx,
    dir: &Path,
    image: &[u8],
    linux: Option<Option<String>>,
    runs: u32,
    summary: Option<&str>,
) -> Result<()> {
    let kvm = qemu::kvm_available();
    if !kvm {
        eprintln!("    No KVM: QEMU emulates, so Linux is not measured. One run only.");
    }
    let vm_kernel = match linux {
        Some(given) if kvm => Some(linux_vm_boot(ctx, dir, None, None, given)?),
        _ => None,
    };
    let mut numbers = Numbers {
        vm_release: match &vm_kernel {
            Some((kernel, _)) => Some(release_of(kernel)?),
            None => None,
        },
        runs: 0,
        more: 0,
        radix: Vec::new(),
        counts: Vec::new(),
        machines: Vec::new(),
        host: HostCounts::default(),
        display_only: true,
        linux_vm: Vec::new(),
        linux_host: Vec::new(),
    };
    let runs = if kvm { runs } else { 1 };
    for run in 1..=runs {
        step(&format!("Booting Radix with the display and input rows, run {run} of {runs}"));
        let (display, counts, host) = radix_display_numbers(ctx, dir, image, Accel::of(kvm))?;
        keep_best(&mut numbers.radix, display);
        if run == 1 {
            (numbers.counts, numbers.host.radix) = (counts, host);
        }
        if let Some((kernel, initrd)) = &vm_kernel {
            step(&format!("Booting Linux with its display and input rows, run {run} of {runs}"));
            let (display, host) = linux_display_numbers(ctx, dir, kernel, initrd)?;
            keep_best(&mut numbers.linux_vm, display);
            if run == 1 {
                numbers.host.linux = host;
            }
        }
        numbers.runs += 1;
    }
    let report = report(ctx, &numbers, kvm);
    let markdown = dir.join("display.md");
    std::fs::write(&markdown, &report).context(|| format!("writing {}", markdown.display()))?;
    if let Some(path) = summary {
        append(path, &report)?;
    }
    eprintln!("\n{report}");
    step(&format!("Display and input report in {}", ctx.display(&markdown)));
    Ok(())
}

/// Writes the report of `numbers` to `out/bench/report.md` and
/// `results.json`, appends it to `summary` when given, and shows it.
fn write_reports(
    ctx: &Ctx,
    dir: &Path,
    numbers: &Numbers,
    kvm: bool,
    summary: Option<&str>,
) -> Result<()> {
    let report = report(ctx, numbers, kvm);
    let markdown = dir.join("report.md");
    let json = dir.join("results.json");
    std::fs::write(&markdown, &report).context(|| format!("writing {}", markdown.display()))?;
    std::fs::write(&json, results_json(ctx, numbers, kvm))
        .context(|| format!("writing {}", json.display()))?;
    if let Some(path) = summary {
        append(path, &report)?;
    }
    eprintln!("\n{report}");
    step(&format!("Benchmark report in {} and {}", ctx.display(&markdown), ctx.display(&json)));
    Ok(())
}

/// `--public PATH`: measures until `runs` runs are kept, each booting
/// the machines of [`Boot::PUBLIC_RUN`]: not the containers' (whose rows
/// compare with the runner's own Linux, not the virtual machine's), nor
/// the display rows', which the result file does not hold. A run whose two sides
/// ran at different clocks is not kept, and another is measured in its
/// place, up to twice `runs` in all; no run is measured again for any
/// other reason. Then it writes the result file to `path` and the usual
/// report, both from the kept runs alone (ADR 1001).
fn publish(
    timing: &Timing,
    numbers: &mut Numbers,
    runs: u32,
    path: &str,
    summary: Option<&str>,
) -> Result<()> {
    let most = runs.saturating_mul(2);
    let mut kept = Vec::new();
    let mut discarded: Vec<performance::Discarded> = Vec::new();
    let mut measured = 0;
    while kept.len() < runs as usize {
        if measured == most {
            let last = discarded.last().map_or("", |run| run.reason.as_str());
            crate::bail!(
                "only {} of {most} runs had both sides at one clock, and {runs} are needed: the \
                 host would not hold its clock still (last: {last})",
                kept.len()
            );
        }
        measured += 1;
        let of = format!(", run {measured}, {} of {runs} kept so far", kept.len());
        let run = timing.run(numbers, &Boot::PUBLIC_RUN, &of)?;
        match performance::clock_mismatch(&run) {
            Some(reason) => {
                eprintln!("    Run {measured} is not kept: {reason}.");
                discarded.push(performance::Discarded { run: measured, reason });
            }
            None => kept.push(run),
        }
    }
    // The report shows the kept runs alone, each side's fastest of them.
    numbers.radix.clear();
    numbers.linux_vm.clear();
    for run in &kept {
        keep_best(&mut numbers.radix, run.radix.clone());
        keep_best(&mut numbers.linux_vm, run.linux.clone());
    }
    numbers.runs = runs;
    let result = performance::vm_result(timing.ctx, &kept, &discarded)?;
    std::fs::write(path, result).context(|| format!("writing {path}"))?;
    write_reports(timing.ctx, timing.dir, numbers, timing.kvm, summary)?;
    step(&format!(
        "Result file for dukovo.org in {path}: {runs} runs kept, {} not kept for their clocks",
        discarded.len()
    ));
    Ok(())
}

/// `--affected`: whether the changes since `commit` reach what CI's
/// benchmark jobs measure, as `bench=true` or `bench=false` for
/// $GITHUB_OUTPUT, with what each changed file adds on the standard error
/// (ADR 0926).
fn affected_by(ctx: &Ctx, commit: &str) -> Result<()> {
    let changed = test::affected::changed_files(ctx, commit)?;
    let bench = test::affected::bench(&changed);
    eprintln!(
        "{} files changed since {commit}; whether each reaches what the benchmarks measure \
         (ADR 0926):",
        changed.len()
    );
    for reason in &bench.reasons {
        eprintln!("  {reason}");
    }
    println!("bench={}", bench.runs);
    Ok(())
}

/// A machine that a run of `ob bench` boots on Radix's side, each of which
/// prints rows of its own. Their order is the order a run boots them in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Boot {
    /// `selftest=bench`: the benchmark programs of `userspace/usertests`.
    Selftest,
    /// Spark running the POSIX benchmarks, `userspace/posix/bench.c`.
    Posix,
    /// `display-test cost` on a machine with a virtio graphics card and
    /// mouse, for the display and input rows ([`DISPLAY_ROWS`]).
    Display,
    /// `linux-bench --only linux` under `linux run` ([`test::linux_bench`]).
    LinuxProgram,
    /// Dukovo with Podman installed, for the container rows
    /// ([`test::container_bench`]).
    Containers,
}

impl Boot {
    /// The machines of the first run.
    const FIRST_RUN: [Boot; 5] =
        [Boot::Selftest, Boot::Posix, Boot::Display, Boot::LinuxProgram, Boot::Containers];

    /// The machines of each run after the first: Podman's machine takes
    /// minutes to make each time, and no row it measures is gated, so the
    /// first run alone boots it.
    const EVERY_RUN: [Boot; 4] = [Boot::Selftest, Boot::Posix, Boot::Display, Boot::LinuxProgram];

    /// The machines of a run for dukovo.org (`--public`): those that
    /// measure the rows its result file holds ([`vm_pairs`]).
    const PUBLIC_RUN: [Boot; 3] = [Boot::Selftest, Boot::Posix, Boot::LinuxProgram];

    /// The machine, as a step names it.
    const fn what(self) -> &'static str {
        match self {
            Boot::Selftest => "selftest=bench",
            Boot::Posix => "the POSIX benchmarks",
            Boot::Display => "the display and input rows",
            Boot::LinuxProgram => "linux-bench under linux run",
            Boot::Containers => "the container rows",
        }
    }
}

/// What the runs of `ob bench` boot, and from what.
struct Timing<'a> {
    ctx: &'a Ctx,
    built: &'a Built,
    dir: &'a Path,
    image: &'a [u8],
    btrfs: &'a Path,
    kvm: bool,
    /// Linux's kernel and initramfs, when its virtual machine runs.
    vm: Option<&'a (PathBuf, PathBuf)>,
}

impl Timing<'_> {
    /// One run: the machines `boots` on Radix's side, then Linux in its
    /// virtual machine, each operation keeping its fastest so far on each
    /// side. A row's Linux number counts only from a run that booted the
    /// row's machine on Radix's side too, so both sides of a row have had
    /// as many runs (ADR 0926).
    fn run(&self, numbers: &mut Numbers, boots: &[Boot], of: &str) -> Result<performance::Run> {
        let mut counts = Vec::new();
        let mut host = HostCounts::default();
        let mut whole = performance::Run { radix: Vec::new(), linux: Vec::new() };
        for &boot in boots {
            let measured = self.radix(boot, &mut counts, &mut host.radix, of)?;
            whole.radix.extend(measured.iter().cloned());
            numbers.keep_radix(boot, measured);
        }
        if let Some((kernel, initrd)) = self.vm {
            step(&format!(
                "Measuring the same operations on Linux ({}) in a virtual machine like \
                 Radix's{of}",
                self.ctx.display(kernel)
            ));
            let (mut linux, linux_counts) =
                linux_vm_numbers(self.ctx, self.dir, kernel, initrd, self.btrfs)?;
            linux.retain(|measured| numbers.measured_in(&measured.name, boots));
            whole.linux.extend(linux.iter().cloned());
            keep_best(&mut numbers.linux_vm, linux);
            counts.extend(linux_counts);
            if boots.contains(&Boot::Display) {
                step(&format!("Booting that Linux with its display and input rows{of}"));
                let (display, display_host) =
                    linux_display_numbers(self.ctx, self.dir, kernel, initrd)?;
                whole.linux.extend(display.iter().cloned());
                keep_best(&mut numbers.linux_vm, display);
                host.linux = display_host;
            }
        }
        if numbers.runs == 0 {
            numbers.counts = counts;
            numbers.host = host;
        }
        numbers.runs += 1;
        Ok(whole)
    }

    /// Boots `boot` and returns what it measured, adding the kernel's
    /// events it counted to `counts`, and setting what the host counted for
    /// the mouse's motions as `host`.
    fn radix(
        &self,
        boot: Boot,
        counts: &mut Vec<Counts>,
        host: &mut HostCounted,
        of: &str,
    ) -> Result<Vec<Measurement>> {
        let accel = Accel::of(self.kvm);
        match boot {
            Boot::Selftest => {
                step(&format!(
                    "Booting Radix with selftest=bench on 2 CPUs ({}{of})",
                    if self.kvm { "KVM" } else { "no KVM, which takes minutes" }
                ));
                let (mut radix, selftest_counts) =
                    radix_numbers(self.ctx, self.dir, self.image, accel)?;
                per_switch(&mut radix, &selftest_counts);
                counts.extend(selftest_counts);
                Ok(radix)
            }
            Boot::Posix => {
                step(&format!("Booting Radix with the POSIX benchmarks on 2 CPUs{of}"));
                let (posix, posix_counts) =
                    radix_posix_numbers(self.ctx, self.dir, self.image, self.btrfs, accel)?;
                counts.extend(posix_counts);
                Ok(posix)
            }
            Boot::Display => {
                step(&format!("Booting Radix with the display and input rows{of}"));
                let (display, display_counts, display_host) =
                    radix_display_numbers(self.ctx, self.dir, self.image, accel)?;
                counts.extend(display_counts);
                *host = display_host;
                Ok(display)
            }
            Boot::LinuxProgram => {
                step(&format!("Running linux-bench --only linux under linux run on Dukovo{of}"));
                test::linux_bench::radix_numbers(self.ctx, self.built)
            }
            Boot::Containers => Ok(self.containers(of)),
        }
    }

    /// The container rows on Dukovo. They are not gated yet, so a machine
    /// that fails leaves them with Linux's number alone, as a row Dukovo
    /// cannot measure is.
    fn containers(&self, of: &str) -> Vec<Measurement> {
        if !self.kvm {
            eprintln!(
                "    No KVM: the container rows on Dukovo, which take Podman minutes to run, are \
                 left out."
            );
            return Vec::new();
        }
        step(&format!("Booting Dukovo with Podman installed for the container rows{of}"));
        test::container_bench::radix_numbers(self.ctx, self.built).unwrap_or_else(|err| {
            eprintln!("    No container rows on Dukovo this time: {err}");
            Vec::new()
        })
    }
}

/// The machines to boot again for the rows `over`: the one that measures
/// each on Radix's side, in the order a run boots them, or every run's
/// when a row has no number on Radix's side to tell which (ADR 0926).
fn boots_again(numbers: &Numbers, over: &[Over]) -> Vec<Boot> {
    let mut boots = Vec::new();
    for row in over {
        let Some(boot) = numbers.machine_of(row.radix) else {
            return Boot::EVERY_RUN.to_vec();
        };
        if !boots.contains(&boot) {
            boots.push(boot);
        }
    }
    boots.sort_unstable();
    boots
}

/// Adds the measurements of one run to `best`, keeping the fastest of
/// each operation.
pub(crate) fn keep_best(best: &mut Vec<Measurement>, run: Vec<Measurement>) {
    for measured in run {
        match best.iter_mut().find(|kept| kept.name == measured.name) {
            Some(kept) if measured.ns < kept.ns => *kept = measured,
            Some(_) => {}
            None => best.push(measured),
        }
    }
}

/// `ob bench --instructions`: boots Radix counting instructions, reports
/// what each operation took against its budget, and with `gate` fails if
/// one went over.
fn count_instructions(
    ctx: &Ctx,
    dir: &Path,
    image: &[u8],
    btrfs: &Path,
    gate: bool,
    summary: Option<&str>,
) -> Result<()> {
    step("Booting Radix with selftest=bench on 2 CPUs, counting instructions (minutes)");
    let (mut radix, counts) = radix_numbers(ctx, dir, image, Accel::Count)?;
    per_switch(&mut radix, &counts);
    step("Booting Radix with the POSIX benchmarks on 2 CPUs, counting instructions (minutes)");
    radix.extend(radix_posix_numbers(ctx, dir, image, btrfs, Accel::Count)?.0);
    step("Booting Radix with the display and input rows, counting instructions");
    let (display, display_counts, _) = radix_display_numbers(ctx, dir, image, Accel::Count)?;
    radix.extend(display);
    let report = budget_report(&radix) + &events_report(&display_counts);
    let markdown = dir.join("instructions.md");
    std::fs::write(&markdown, &report).context(|| format!("writing {}", markdown.display()))?;
    if let Some(path) = summary {
        append(path, &report)?;
    }
    eprintln!("\n{report}");
    step(&format!("Instruction report in {}", ctx.display(&markdown)));
    if gate {
        check_budgets(&radix)?;
        check_events(&display_counts)?;
        step("Instruction budgets met: no operation on one CPU takes more than its budget");
    }
    Ok(())
}

/// The instructions each operation took, against its budget, in Markdown.
fn budget_report(radix: &[Measurement]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## Radix instructions per operation\n");
    let _ = writeln!(
        out,
        "Counted by QEMU (`-icount {ICOUNT}`): user and kernel instructions, the same on any \
         machine, with programs' memory in the same places every run (`norandmaps`). \
         Operations on one CPU have a budget; `--gate` fails beyond it.\n"
    );
    let _ = writeln!(out, "| Operation | Instructions | Budget | Of the budget |");
    let _ = writeln!(out, "| --- | ---: | ---: | ---: |");
    for (name, what) in rows().map(|row| (row.radix, row.what)) {
        let Some(measured) = find(radix, name) else { continue };
        let count = measured.ns.round() as u64;
        match budget(name) {
            Some(budget) => {
                let share = count as f64 / budget as f64;
                let shown = if share > 1.0 {
                    format!("**{:.0}%**", share * 100.0)
                } else {
                    format!("{:.0}%", share * 100.0)
                };
                let _ = writeln!(out, "| {what} | {count} | {budget} | {shown} |");
            }
            None => {
                let _ = writeln!(out, "| {what} | {count} | | |");
            }
        }
    }
    out
}

/// The budget of the operation `name`, if it has one.
fn budget(name: &str) -> Option<u64> {
    BUDGETS.iter().find(|(row, _)| *row == name).map(|&(_, budget)| budget)
}

/// Fails unless every operation with a budget was counted and kept to it.
fn check_budgets(radix: &[Measurement]) -> Result<()> {
    let mut failed = Vec::new();
    for &(name, budget) in BUDGETS {
        match find(radix, name).map(|m| m.ns.round() as u64) {
            Some(count) if count <= budget => {}
            Some(count) => failed.push(format!("{name} ({count} instructions, budget {budget})")),
            None => failed.push(format!("{name} (not measured)")),
        }
    }
    if !failed.is_empty() {
        crate::bail!("instruction budgets exceeded: {}", failed.join("; "));
    }
    Ok(())
}

/// How often the operation `group` took the kernel event `event`, on
/// average, as `counts` has it; `None` if it was not counted.
fn events_each(counts: &[Counts], group: &str, event: &str) -> Option<f64> {
    let counts = counts.iter().find(|counts| counts.group == group)?;
    let (_, count) = counts.events.iter().find(|(name, _)| name == event)?;
    Some(*count as f64 / counts.rounds as f64)
}

/// What each operation with a limit on a kernel event took of it
/// ([`EVENT_LIMITS`]), after the budgets' table, in Markdown.
fn events_report(counts: &[Counts]) -> String {
    let mut out = String::from("\nKernel events with a limit, an operation:\n\n");
    for &(group, event, limit) in EVENT_LIMITS {
        let name = group.replace('_', " ");
        let _ = match events_each(counts, group, event) {
            Some(each) => writeln!(out, "- {name}: {each:.2} {event} (limit {limit})"),
            None => writeln!(out, "- {name}: {event} not counted (limit {limit})"),
        };
    }
    out
}

/// Fails unless every operation with a limit on a kernel event was
/// counted and kept to it.
fn check_events(counts: &[Counts]) -> Result<()> {
    let mut failed = Vec::new();
    for &(group, event, limit) in EVENT_LIMITS {
        match events_each(counts, group, event) {
            Some(each) if each <= limit => {}
            Some(each) => {
                failed.push(format!("{group} ({each:.2} {event} an operation, limit {limit})"));
            }
            None => failed.push(format!("{group} ({event} not counted)")),
        }
    }
    if !failed.is_empty() {
        crate::bail!("kernel events over their limits: {}", failed.join("; "));
    }
    Ok(())
}

/// Appends `text` to the file at `path`.
pub(crate) fn append(path: &str, text: &str) -> Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .context(|| format!("opening {path}"))?;
    file.write_all(text.as_bytes()).context(|| format!("writing {path}"))
}

/// Turns the time per yield of Radix's `context_switch` into the time per
/// switch, with the kernel's count of the switches while it ran. A yield
/// switches only when the other program may run first (EEVDF, on Radix as
/// on Linux), and `linux-bench` counts Linux's switches the same way, with
/// getrusage(2). The count includes starting and stopping the two
/// programs, a few switches among hundreds of thousands.
fn per_switch(radix: &mut [Measurement], counts: &[Counts]) {
    let switches = counts
        .iter()
        .find(|group| group.group == "context_switch")
        .and_then(|group| group.events.iter().find(|(event, _)| event == "switches"))
        .map_or(0, |(_, count)| *count);
    let Some(yields) = radix.iter_mut().find(|m| m.name == "context_switch") else { return };
    if switches > 0 {
        yields.ns = yields.ns * yields.iterations as f64 / switches as f64;
        yields.iterations = switches;
    }
}

/// Everything `ob bench` measured: each operation's fastest run.
struct Numbers {
    /// The release of the Linux kernel in the virtual machine.
    vm_release: Option<String>,
    /// How many times Radix and the Linux virtual machine were measured.
    runs: u32,
    /// How many of those runs were more, for operations over the gate.
    more: u32,
    radix: Vec<Measurement>,
    /// The machine that measures each of Radix's operations, by name.
    machines: Vec<(String, Boot)>,
    /// What the kernel did, in the first run, and Linux's TLB interrupts.
    counts: Vec<Counts>,
    /// What the host did for the mouse's motions, in the first run.
    host: HostCounts,
    /// Whether the display and input rows were measured alone
    /// (`--display`), and are all the report shows.
    display_only: bool,
    /// Linux in a virtual machine like Radix's: the baseline that counts.
    linux_vm: Vec<Measurement>,
    /// Linux on the host, outside any virtual machine, for reference.
    linux_host: Vec<Measurement>,
}

/// What the host's KVM counted while the mouse's motions were sent
/// ([`drive_display_rows`]), for each system's virtual machine, by
/// counter: under KVM each exit from a virtual machine costs far more
/// than the instructions around it, and no count the guest keeps shows
/// them all. Empty for a machine that was not measured, or not under
/// KVM.
#[derive(Default)]
struct HostCounts {
    radix: HostCounted,
    linux: HostCounted,
}

/// What a host counted for one virtual machine: each counter's name and
/// its number.
type HostCounted = Vec<(String, u64)>;

impl Numbers {
    /// Keeps the fastest of each operation `boot` measured on Radix's side,
    /// and notes which machine measures it.
    fn keep_radix(&mut self, boot: Boot, measured: Vec<Measurement>) {
        for measurement in &measured {
            if self.machine_of(&measurement.name).is_none() {
                self.machines.push((measurement.name.clone(), boot));
            }
        }
        keep_best(&mut self.radix, measured);
    }

    /// The machine that measures Radix's operation `radix`, once a run has.
    fn machine_of(&self, radix: &str) -> Option<Boot> {
        self.machines.iter().find(|(name, _)| name == radix).map(|&(_, boot)| boot)
    }

    /// Whether a run that booted `boots` measured Radix's side of the row
    /// whose Linux operation in the virtual machine is `linux`, or no run
    /// has measured Radix's side yet to say which machine does.
    fn measured_in(&self, linux: &str, boots: &[Boot]) -> bool {
        ROWS.iter()
            .find(|row| !row.host && row.linux.is_some_and(|(name, _)| name == linux))
            .and_then(|row| self.machine_of(row.radix))
            .is_none_or(|boot| boots.contains(&boot))
    }
}

/// Each row that Linux in the virtual machine measures too, as the names of
/// its operation on Radix's side and on Linux's: what a public result file
/// holds (ADR 1001), and what `docs/performance/rows.toml` must account
/// for, row by row.
pub(crate) fn vm_pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    ROWS.iter().filter(|row| !row.host).filter_map(|row| Some((row.radix, row.linux?.0)))
}

/// Radix's time for a row as a share of Linux's in the virtual machine, or
/// on the runner for a row of [`Row::host`], once both are measured.
fn ratio(numbers: &Numbers, row: &Row) -> Option<f64> {
    let (linux, _) = row.linux?;
    let ours = find(&numbers.radix, row.radix)?.ns;
    let theirs = find(if row.host { &numbers.linux_host } else { &numbers.linux_vm }, linux)?.ns;
    (theirs > 0.0).then(|| ours / theirs)
}

/// A row over the gate.
struct Over {
    /// The row's operation on Radix's side.
    radix: &'static str,
    what: &'static str,
    /// Radix's time as a share of Linux's, or `None` when a side has no
    /// number for it.
    ratio: Option<f64>,
}

impl Over {
    /// Whether the row is close enough to parity ([`CLOSE_RATIO`]) for the
    /// gate to be run again on another runner; a row not measured never is.
    fn close(&self) -> bool {
        self.ratio.is_some_and(|ratio| ratio <= CLOSE_RATIO)
    }
}

impl std::fmt::Display for Over {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.ratio {
            Some(ratio) => write!(f, "{} ({} times Linux)", self.what, shown(ratio)),
            None => write!(f, "{} (not measured)", self.what),
        }
    }
}

/// The rows over the gate, each with its ratio (or that it is missing).
fn over_gate(numbers: &Numbers) -> Vec<Over> {
    rows()
        .filter(|row| row.linux.is_some() && row.gated())
        .filter_map(|row| match ratio(numbers, row) {
            Some(ratio) if ratio <= GATE_RATIO => None,
            ratio => Some(Over { radix: row.radix, what: row.what, ratio }),
        })
        .collect()
}

/// Whether some rows are over the gate, and every one of them is close.
fn only_close(over: &[Over]) -> bool {
    !over.is_empty() && over.iter().all(Over::close)
}

/// The rows over the gate, in one line.
fn listed(over: &[Over]) -> String {
    over.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")
}

/// Under `--defer-close`: when Linux was measured and the only rows over
/// the gate are close to it, names them in `close_list`, one a line, for
/// CI's run of the gate on another runner, and returns true.
fn hand_on_close(ctx: &Ctx, numbers: &Numbers, close_list: &Path) -> Result<bool> {
    let over = over_gate(numbers);
    if numbers.linux_vm.is_empty() || !only_close(&over) {
        return Ok(false);
    }
    let lines = over.iter().fold(String::new(), |mut lines, row| {
        let _ = writeln!(lines, "{row}");
        lines
    });
    std::fs::write(close_list, lines).context(|| format!("writing {}", close_list.display()))?;
    step(&format!(
        "Close to the gate after {} runs, and over it only there: {}. The gate's verdict is \
         left to a run on another runner (rows named in {})",
        numbers.runs,
        listed(&over),
        ctx.display(close_list)
    ));
    Ok(true)
}

/// A ratio to two decimals, or to three where two would hide that it is
/// over the gate (1.004 is not 1.00).
pub(crate) fn shown(ratio: f64) -> String {
    let two = format!("{ratio:.2}");
    if ratio > GATE_RATIO && two.parse::<f64>().is_ok_and(|r| r <= GATE_RATIO) {
        format!("{ratio:.3}")
    } else {
        two
    }
}

/// Fails unless every gated row has both numbers and Radix's is at most
/// [`GATE_RATIO`] times Linux's.
fn check_gate(numbers: &Numbers) -> Result<()> {
    if numbers.linux_vm.is_empty() {
        crate::bail!(
            "the performance gate needs Linux measured in the same virtual machine, under KVM, \
             and that did not run"
        );
    }
    let over = over_gate(numbers);
    if !over.is_empty() {
        crate::bail!(
            "the performance gate failed: Radix is slower than Linux in the same virtual machine \
             after {} runs at {}",
            numbers.runs,
            listed(&over)
        );
    }
    Ok(())
}

/// The Linux kernel to boot: `--linux-kernel`, or else `OB_LINUX_KERNEL`;
/// `None` for neither.
pub(crate) fn linux_kernel(given: Option<String>) -> Result<Option<PathBuf>> {
    let Some(path) = given.or_else(|| std::env::var("OB_LINUX_KERNEL").ok()) else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    if std::fs::File::open(&path).is_err() {
        crate::bail!("cannot read the Linux kernel {}", path.display());
    }
    Ok(Some(path))
}

/// The Linux kernel `ob fixture` boots: [`linux_kernel`]'s, or else the
/// host's own if this user may read it.
pub(crate) fn fixture_kernel(given: Option<String>) -> Result<Option<PathBuf>> {
    if let Some(kernel) = linux_kernel(given)? {
        return Ok(Some(kernel));
    }
    let own = PathBuf::from(format!("/boot/vmlinuz-{}", host_kernel()));
    Ok(std::fs::File::open(&own).is_ok().then_some(own))
}

/// `ob bench --from FILE`: the report of a real machine's numbers, from
/// the file of Linux's side of the disk check (ADR 0124), where each of
/// Dukovo's lines follows `dukovo: ` and each of Linux's `linux: `.
fn from_machine(ctx: &Ctx, path: &str, summary: Option<&str>) -> Result<()> {
    let text = std::fs::read_to_string(path).context(|| format!("reading {path}"))?;
    let (numbers, facts) = machine_numbers(&text);
    if numbers.radix.is_empty() || numbers.linux_vm.is_empty() {
        crate::bail!(
            "{path} holds no numbers of {}: give the dukovo-bench.txt of the disk check's \
             crosscheck/run.sh",
            if numbers.radix.is_empty() { "Dukovo's" } else { "Linux's" }
        );
    }
    let report = machine_report(&numbers, &facts);
    let dir = ctx.out.join("bench");
    process::create_dir(&dir)?;
    let markdown = dir.join("machine.md");
    std::fs::write(&markdown, &report).context(|| format!("writing {}", markdown.display()))?;
    if let Some(path) = summary {
        append(path, &report)?;
    }
    eprintln!("\n{report}");
    step(&format!("The machine's report in {}", ctx.display(&markdown)));
    Ok(())
}

/// The numbers in a file of Linux's side of the disk check, with Linux's
/// as the baseline, and what it says of the machine and both systems.
fn machine_numbers(text: &str) -> (Numbers, Vec<String>) {
    let side = |prefix: &str| -> String {
        text.lines().filter_map(|line| line.strip_prefix(prefix)).collect::<Vec<_>>().join("\n")
    };
    let (dukovo, linux) = (side("dukovo: "), side("linux: "));
    let mut radix = parse(&dukovo);
    let mut counts = parse_counts(&dukovo);
    per_switch(&mut radix, &counts);
    counts.extend(parse_counts(&linux));
    let numbers = Numbers {
        vm_release: None,
        runs: 1,
        more: 0,
        radix,
        machines: Vec::new(),
        counts,
        host: HostCounts::default(),
        display_only: false,
        linux_vm: parse(&linux),
        linux_host: Vec::new(),
    };
    let facts = text
        .lines()
        .filter_map(|line| {
            let line = line.strip_prefix("dukovo: system ").unwrap_or(line);
            let fact = ["machine: ", "kernel: ", "mitigations: "]
                .iter()
                .find_map(|key| line.strip_prefix(key).map(|value| (key, value)));
            match fact {
                Some((&"machine: ", value)) => Some(format!("the machine is {value}")),
                Some((&"kernel: ", value)) => Some(format!("Linux is {value}")),
                Some((_, value)) => Some(format!("Linux's mitigations are {value}")),
                None if line.starts_with("Radix ") => Some(format!("Dukovo is {line}")),
                None => None,
            }
        })
        .collect();
    (numbers, facts)
}

/// The report of a real machine's numbers, in Markdown.
fn machine_report(numbers: &Numbers, facts: &[String]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## Benchmarks on a real machine\n");
    let _ = writeln!(
        out,
        "Dukovo and then Linux on the same machine, measured by the disk check (ADR 0124): {}. \
         Each number is the average cost of one operation; lower is better, and a ratio in bold \
         is over {GATE_RATIO:.2}. The disk's transfers are in the disk check's own report.\n",
        facts.join("; ")
    );
    let clock = |list: &[Measurement]| {
        find(list, "cpu_cycle").filter(|m| m.ns > 0.0).map(|m| format!("{:.2} GHz", 1.0 / m.ns))
    };
    if let (Some(ours), Some(theirs)) = (clock(&numbers.radix), clock(&numbers.linux_vm)) {
        let _ = writeln!(
            out,
            "The processor ran at {ours} on Dukovo and {theirs} on Linux (a chain of additions \
             of one clock cycle each).\n"
        );
    }
    let _ = writeln!(out, "| Operation | Dukovo | Linux | Ratio | Linux equivalent |");
    let _ = writeln!(out, "| --- | ---: | ---: | ---: | --- |");
    let mut over = Vec::new();
    for row in ROWS {
        let ours = find(&numbers.radix, row.radix);
        let (theirs, how) = match row.linux {
            Some((name, how)) => (find(&numbers.linux_vm, name), how),
            None => (None, "none"),
        };
        if ours.is_none() && theirs.is_none() {
            continue;
        }
        let ratio = match ratio(numbers, row) {
            Some(ratio) if ratio > GATE_RATIO && row.gated() => {
                over.push(format!("{} ({})", row.what, shown(ratio)));
                format!("**{}**", shown(ratio))
            }
            Some(ratio) => shown(ratio),
            None => String::new(),
        };
        let shown_ns = |m: Option<&Measurement>| m.map_or("missing".into(), |m| show(m.ns));
        let _ = writeln!(
            out,
            "| {} | {} | {} | {ratio} | {how} |",
            row.what,
            shown_ns(ours),
            if row.linux.is_some() { shown_ns(theirs) } else { String::new() }
        );
    }
    if over.is_empty() {
        let _ = writeln!(out, "\nEvery operation is as fast on Dukovo as on Linux, or faster.");
    } else {
        let _ = writeln!(out, "\nSlower on Dukovo than on Linux: {}.", over.join("; "));
    }
    if !numbers.counts.is_empty() {
        counts_table(&mut out, &numbers.counts, false);
    }
    out
}

/// Builds the POSIX benchmarks for Linux, static, with this machine's C
/// library and the Clang that builds them for Radix (or else its C
/// compiler), at the same optimisation, and returns the program, which
/// is `posix-bench` in `dir`.
pub fn posix_for_linux(ctx: &Ctx, dir: &Path) -> Result<PathBuf> {
    step("Building the POSIX benchmarks for Linux as a static program");
    let compiler = crate::ports::find_clang()
        .map(|(clang, _)| clang)
        .or_else(|| process::find_program("cc"))
        .ok_or_else(|| {
            crate::Error::new("no C compiler is installed, for the POSIX benchmarks on Linux")
                .hint("run `./ob doctor`")
        })?;
    let program = dir.join("posix-bench");
    let mut cmd = std::process::Command::new(compiler);
    cmd.args(["-std=c11", "-D_GNU_SOURCE", "-O2", "-Wall", "-static", "-pthread", "-o"])
        .arg(&program)
        .arg(ctx.root.join(POSIX_SOURCE));
    process::run(ctx, &mut cmd)?;
    Ok(program)
}

/// Builds git for Linux, static, from the git port's release archive,
/// for the git benchmark (ADR 0294): the same release as Radix's, built
/// without what Radix's is built without, with this machine's C library
/// and the Clang that builds the ports (or else its C compiler), at the
/// same optimisation. It is built once for each archive, in
/// `target/bench/linux-git`.
fn git_for_linux(ctx: &Ctx) -> Result<PathBuf> {
    let source = crate::ports::archive_source(ctx, "git")?;
    let work = ctx.target.join("bench/linux-git");
    let program = work.join("git");
    let stamp = work.join("built-from");
    let from = source.display().to_string();
    if program.exists() && std::fs::read_to_string(&stamp).ok().as_deref() == Some(from.as_str()) {
        return Ok(program);
    }
    step("Building git for Linux as a static program, for the git benchmark");
    if work.exists() {
        std::fs::remove_dir_all(&work).context(|| format!("removing {}", work.display()))?;
    }
    let src = work.join("src");
    crate::ports::copy_tree(ctx, &source, &src)?;
    let compiler = crate::ports::find_clang()
        .map(|(clang, _)| clang)
        .or_else(|| process::find_program("cc"))
        .ok_or_else(|| {
            crate::Error::new("no C compiler is installed, for git on Linux")
                .hint("run `./ob doctor`")
        })?;
    let jobs = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let mut cmd = std::process::Command::new("make");
    cmd.current_dir(&src).arg(format!("-j{jobs}")).arg(format!("CC={}", compiler.display())).args(
        [
            "CFLAGS=-O2",
            "LDFLAGS=-static",
            "NO_CURL=YesPlease",
            "NO_EXPAT=YesPlease",
            "NO_OPENSSL=YesPlease",
            "NO_PERL=YesPlease",
            "NO_PYTHON=YesPlease",
            "NO_TCLTK=YesPlease",
            "NO_GETTEXT=YesPlease",
            "NO_ICONV=YesPlease",
            "NO_RUST=YesPlease",
            "git",
        ],
    );
    process::run(ctx, &mut cmd)?;
    process::copy(&src.join("git"), &program)?;
    std::fs::write(&stamp, &from).context(|| format!("writing {}", stamp.display()))?;
    Ok(program)
}

/// Builds `linux-bench` as a static program and writes the initramfs
/// that makes it the Linux virtual machine's init process, with the
/// POSIX benchmarks at `posix` beside it (an empty file without them),
/// git at `git` for the git benchmark (likewise), and the modules `kernel`
/// needs for the benchmarks' disks and disc, from `modules_dir` if given
/// ([`linux_modules`]).
pub(crate) fn linux_init(
    ctx: &Ctx,
    dir: &Path,
    posix: Option<&Path>,
    git: Option<&Path>,
    kernel: &Path,
    modules_dir: Option<&Path>,
) -> Result<PathBuf> {
    step("Building linux-bench as a static program, to run as Linux's init");
    let program = linux_bench_static(ctx)?;
    let init = std::fs::read(&program).context(|| format!("reading {}", program.display()))?;
    let posix = match posix {
        Some(posix) => std::fs::read(posix).context(|| format!("reading {}", posix.display()))?,
        None => Vec::new(),
    };
    let git = match git {
        Some(git) => std::fs::read(git).context(|| format!("reading {}", git.display()))?,
        None => Vec::new(),
    };
    let mut modules = Vec::new();
    for (i, path) in linux_modules(kernel, modules_dir, &LINUX_MODULES)?.iter().enumerate() {
        let file = path.file_name().map_or_default(|name| name.to_string_lossy());
        let bytes = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
        modules.push((format!("{i:02}-{file}"), bytes));
    }
    let initrd = dir.join("linux-bench.cpio");
    std::fs::write(&initrd, initramfs(&init, &posix, &git, &modules))
        .context(|| format!("writing {}", initrd.display()))?;
    Ok(initrd)
}

/// The modules Linux needs for the benchmarks' disks and disc, where the
/// kernel has them as modules rather than built in: Btrfs's, to mount the
/// Btrfs disk, NVMe's, for the NVMe disk, the SD host's and the MMC block
/// driver's, to read the SD card, AHCI's and the SCSI CD driver's, to read
/// the DVD drive, dm-crypt's with AES-XTS in the processor's own
/// instructions, for the encrypted disk, and the virtio graphics card's and
/// input devices', for the display rows' boot.
const LINUX_MODULES: [&str; 11] = [
    "btrfs",
    "nvme",
    "sdhci-pci",
    "mmc_block",
    "ahci",
    "sr_mod",
    "xts",
    "aesni-intel",
    "dm-crypt",
    "virtio-gpu",
    "virtio_input",
];

/// The modules the Linux kernel `kernel` loads for `names` (for the
/// benchmarks, [`LINUX_MODULES`]), in the order they load: each it does
/// not have built in, after those it needs, from the directory of its
/// modules (`modules`, else `OB_LINUX_MODULES`, else
/// `/lib/modules/<release>`), as its `modules.dep` lists them.
pub(crate) fn linux_modules(
    kernel: &Path,
    modules: Option<&Path>,
    names: &[&str],
) -> Result<Vec<PathBuf>> {
    let image = std::fs::read(kernel).context(|| format!("reading {}", kernel.display()))?;
    let Some(release) = kernel_release(&image) else {
        crate::bail!("{} holds no Linux kernel version", kernel.display());
    };
    let dir = match modules {
        Some(dir) => dir.to_path_buf(),
        None => std::env::var_os("OB_LINUX_MODULES")
            .map_or_else(|| Path::new("/lib/modules").join(&release), PathBuf::from),
    };
    let builtin = std::fs::read_to_string(dir.join("modules.builtin")).unwrap_or_default();
    let wanted: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| !builtin.lines().any(|line| line.ends_with(&format!("/{name}.ko"))))
        .collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let deps = dir.join("modules.dep");
    let listed = std::fs::read_to_string(&deps).context(|| {
        format!(
            "reading {}, for the modules Linux {release} needs ({}; OB_LINUX_MODULES names \
             another directory of its modules)",
            deps.display(),
            wanted.join(", ")
        )
    })?;
    let mut order: Vec<String> = Vec::new();
    for name in wanted {
        let Some(needed) = load_order(&listed, name) else {
            crate::bail!(
                "{} lists no {name} module, and Linux {release} has none built in",
                deps.display()
            );
        };
        for module in needed {
            if !order.contains(&module) {
                order.push(module);
            }
        }
    }
    Ok(order.iter().map(|module| dir.join(module)).collect())
}

/// The release of the Linux kernel image at `kernel`, as `uname -r`
/// gives it.
pub(crate) fn release_of(kernel: &Path) -> Result<String> {
    let image = std::fs::read(kernel).context(|| format!("reading {}", kernel.display()))?;
    kernel_release(&image).ok_or_else(|| {
        crate::Error::new(format!("{} holds no Linux kernel version", kernel.display()))
    })
}

/// The release of the Linux kernel image `image`, as `uname -r` gives
/// it: the first word of the version its boot protocol header points to
/// (the `kernel_version` field, Documentation/arch/x86/boot.rst).
fn kernel_release(image: &[u8]) -> Option<String> {
    if image.get(0x202..0x206)? != b"HdrS" {
        return None;
    }
    let at = usize::from(u16::from_le_bytes([*image.get(0x20e)?, *image.get(0x20f)?]));
    let text = image.get(0x200 + at..).filter(|_| at != 0)?;
    let end = text.iter().position(|&b| b == 0 || b == b' ')?;
    String::from_utf8(text[..end].to_vec()).ok().filter(|release| !release.is_empty())
}

/// The modules, by their paths in the `modules.dep` listing `deps`, that
/// loading the module `name` takes: each after those it needs, the module
/// last.
fn load_order(deps: &str, name: &str) -> Option<Vec<String>> {
    let needs: Vec<(&str, Vec<&str>)> = deps
        .lines()
        .filter_map(|line| {
            let (module, rest) = line.split_once(':')?;
            Some((module, rest.split_whitespace().collect()))
        })
        .collect();
    let named = |module: &str| {
        let file = module.rsplit('/').next().unwrap_or(module);
        file.split('.').next() == Some(name)
    };
    let (module, _) = needs.iter().find(|(module, _)| named(module))?;
    let mut order = Vec::new();
    add_with_needs(&needs, module, &mut order, 0);
    Some(order)
}

/// Adds `module` to `order` after the modules it needs, unless it is
/// there; `depth` modules wait on it, which a loop in the listing cannot
/// take past the listing's length.
fn add_with_needs(
    needs: &[(&str, Vec<&str>)],
    module: &str,
    order: &mut Vec<String>,
    depth: usize,
) {
    if depth > needs.len() || order.iter().any(|done| done == module) {
        return;
    }
    let first = needs.iter().find(|(listed, _)| *listed == module);
    for need in first.map_or_default(|(_, needs)| needs.as_slice()) {
        add_with_needs(needs, need, order, depth + 1);
    }
    if !order.iter().any(|done| done == module) {
        order.push(module.to_string());
    }
}

/// Builds `linux-bench` as a static program, which runs on any Linux of
/// the same processor, and returns it.
pub fn linux_bench_static(ctx: &Ctx) -> Result<PathBuf> {
    let target = ctx.target.join("linux-guest");
    let mut cmd = process::cargo(ctx);
    cmd.args(["build", "--quiet", "--release", "-p", "linux-bench"])
        .args(["--target", "x86_64-unknown-linux-gnu"])
        .env("CARGO_TARGET_DIR", &target)
        .env("RUSTFLAGS", "-C target-feature=+crt-static");
    process::run(ctx, &mut cmd)?;
    Ok(target.join("x86_64-unknown-linux-gnu/release/linux-bench"))
}

/// Boots `kernel` in a virtual machine set up like Radix's, with the
/// `initrd` of [`linux_init`], and reads the `BENCH` and `BENCHCOUNT`
/// lines of `linux-bench`.
fn linux_vm_numbers(
    ctx: &Ctx,
    dir: &Path,
    kernel: &Path,
    initrd: &Path,
    btrfs: &Path,
) -> Result<(Vec<Measurement>, Vec<Counts>)> {
    let machine = Machine {
        firmware: Firmware::Bios,
        media: Media::Usb,
        ovmf: None,
        image: PathBuf::new(),
        memory: VM_MEMORY.into(),
        cpus: VM_CPUS,
        kvm: true,
        cpu_model: None,
        serial: Serial::Pipe,
        display: false,
        reboot: false,
        gdb: false,
        qmp: Some(dir.join("linux.qmp")),
        extra: disk_args(dir, btrfs)?,
        write_log: None,
        keeps_image: false,
        direct: Some(DirectBoot {
            kernel: kernel.to_path_buf(),
            initrd: initrd.to_path_buf(),
            cmdline: format!("{LINUX_CMDLINE} {LINUX_INIT_ARGS}"),
        }),
    };
    let mut vm = pin::start(ctx, &machine, dir, "linux", TIMEOUT)?;
    let outcome = vm.expect("linux-bench: done");
    let log = vm.log();
    drop(vm);
    if let Err(reason) = outcome {
        show_trouble(&log);
        crate::bail!(
            "the Linux benchmark boot failed: {reason}; serial log: {}",
            ctx.display(&dir.join("boot-linux.log"))
        );
    }
    Ok((parse(&log), parse_counts(&log)))
}

/// An initramfs (a cpio archive in the "newc" format Linux reads) that
/// holds `init`, the console device it writes to, the POSIX benchmarks it
/// runs, `posix`, at `/posix-bench`, git for them at `/git`, and
/// `modules`, by name, in `/modules`.
pub fn initramfs(init: &[u8], posix: &[u8], git: &[u8], modules: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    newc_entry(&mut out, 1, "dev", 0o040_755, (0, 0), &[]);
    newc_entry(&mut out, 2, "dev/console", 0o020_600, (5, 1), &[]);
    newc_entry(&mut out, 3, "init", 0o100_755, (0, 0), init);
    newc_entry(&mut out, 4, "posix-bench", 0o100_755, (0, 0), posix);
    newc_entry(&mut out, 5, "git", 0o100_755, (0, 0), git);
    if !modules.is_empty() {
        newc_entry(&mut out, 6, "modules", 0o040_755, (0, 0), &[]);
    }
    for (ino, (name, bytes)) in (7..).zip(modules) {
        newc_entry(&mut out, ino, &format!("modules/{name}"), 0o100_644, (0, 0), bytes);
    }
    newc_entry(&mut out, 0, "TRAILER!!!", 0, (0, 0), &[]);
    out
}

/// One cpio "newc" entry: a header of hexadecimal fields, the name and the
/// data, each padded to 4 bytes.
pub(crate) fn newc_entry(
    out: &mut Vec<u8>,
    ino: u32,
    name: &str,
    mode: u32,
    rdev: (u32, u32),
    data: &[u8],
) {
    let pad = |out: &mut Vec<u8>| out.resize(out.len().next_multiple_of(4), 0);
    let nlink = if mode & 0o040_000 != 0 { 2 } else { 1 };
    // Magic, inode, mode, owner, group, links, time, size, device, the
    // device a special file stands for, the name's size, and a checksum.
    let header = format!(
        "070701{ino:08x}{mode:08x}{:08x}{:08x}{nlink:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}\
         {:08x}{:08x}",
        0,
        0,
        0,
        data.len(),
        0,
        0,
        rdev.0,
        rdev.1,
        name.len() + 1,
        0,
    );
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    pad(out);
    out.extend_from_slice(data);
    pad(out);
}

/// A "newc" cpio archive of the files beneath `root`, which Linux unpacks
/// at `/`: each folder with mode 0755 and each file with its own
/// permission bits, all owned by 0:0, in the order of their names with a
/// folder before what it holds, numbered from `first_ino`. A symbolic
/// link is archived as what it points to, since the archive keeps none
/// (the trees made for it hold none). The archive ends with the trailer,
/// so it can follow another that does.
///
/// # Errors
///
/// Fails when a file cannot be read, has a name that is not UTF-8, or is
/// neither a file nor a folder.
pub(crate) fn newc_tree(root: &Path, first_ino: u32) -> Result<Vec<u8>> {
    newc_archive(root, first_ino, Links::Followed)
}

/// [`newc_tree`], with each symbolic link archived as the link it is, for a
/// tree of Ubuntu's packages, whose libraries are named by links.
///
/// # Errors
///
/// As [`newc_tree`], and where a link's target is not UTF-8.
pub(crate) fn newc_tree_with_links(root: &Path, first_ino: u32) -> Result<Vec<u8>> {
    newc_archive(root, first_ino, Links::Kept)
}

/// What [`newc_folder`] archives a symbolic link as.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Links {
    Followed,
    Kept,
}

fn newc_archive(root: &Path, first_ino: u32, links: Links) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut ino = first_ino;
    newc_folder(root, Path::new(""), links, &mut ino, &mut out)?;
    newc_entry(&mut out, 0, "TRAILER!!!", 0, (0, 0), &[]);
    Ok(out)
}

/// The entries of the folder `root`/`inside` and of everything beneath
/// it, named from `root`, for [`newc_tree`].
fn newc_folder(
    root: &Path,
    inside: &Path,
    links: Links,
    ino: &mut u32,
    out: &mut Vec<u8>,
) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = root.join(inside);
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&folder).context(|| format!("reading {}", folder.display()))? {
        names.push(entry.context(|| format!("reading {}", folder.display()))?.file_name());
    }
    names.sort();
    for name in names {
        let path = folder.join(&name);
        let relative = inside.join(&name);
        let Some(archived) = relative.to_str() else {
            crate::bail!("{} has a name that is not UTF-8", path.display());
        };
        let meta = match links {
            Links::Followed => std::fs::metadata(&path),
            Links::Kept => std::fs::symlink_metadata(&path),
        }
        .context(|| format!("reading {}", path.display()))?;
        if meta.is_symlink() {
            let target = std::fs::read_link(&path)
                .context(|| format!("reading the link {}", path.display()))?;
            let Some(target) = target.to_str() else {
                crate::bail!("{} leads to a name that is not UTF-8", path.display());
            };
            newc_entry(out, *ino, archived, 0o120_777, (0, 0), target.as_bytes());
            *ino += 1;
        } else if meta.is_dir() {
            newc_entry(out, *ino, archived, 0o040_755, (0, 0), &[]);
            *ino += 1;
            newc_folder(root, &relative, links, ino, out)?;
        } else if meta.is_file() {
            let bytes = std::fs::read(&path).context(|| format!("reading {}", path.display()))?;
            let mode = 0o100_000 | (meta.permissions().mode() & 0o777);
            newc_entry(out, *ino, archived, mode, (0, 0), &bytes);
            *ino += 1;
        } else {
            crate::bail!("{} is neither a file nor a folder", path.display());
        }
    }
    Ok(())
}

/// Prints a failed boot's log, from the first sign of trouble or its last
/// lines: CI keeps the log as an artifact, but the job's own output is
/// where people look first.
pub(crate) fn show_trouble(log: &str) {
    let text = test::clean_log(log);
    let lines: Vec<&str> = text.lines().collect();
    let trouble = lines.iter().position(|line| {
        let lower = line.to_ascii_lowercase();
        lower.contains("panic") || lower.contains("exception") || lower.contains("failed")
    });
    let from = trouble.map_or(lines.len().saturating_sub(40), |i| i.saturating_sub(10));
    for line in lines.iter().skip(from).take(60) {
        eprintln!("    | {line}");
    }
}

/// How QEMU runs Radix for the benchmarks.
#[derive(Clone, Copy, PartialEq)]
enum Accel {
    /// Under KVM: the timings that count.
    Kvm,
    /// Emulated: timings of the emulator.
    Tcg,
    /// Emulated, counting instructions (`--instructions`).
    Count,
}

impl Accel {
    fn of(kvm: bool) -> Accel {
        if kvm { Accel::Kvm } else { Accel::Tcg }
    }

    /// The kernel command line `cmdline` for it. Counting instructions
    /// adds `norandmaps`: with programs' memory in the same places every
    /// run, a fork builds the same page tables each time, where random
    /// places cross a table's boundary in some runs and not others and
    /// moved the count some 2,600 instructions (ADR 0400).
    fn cmdline(self, cmdline: &str) -> String {
        match self {
            Accel::Count => format!("norandmaps {cmdline}"),
            Accel::Kvm | Accel::Tcg => cmdline.into(),
        }
    }

    /// What QEMU is given for it, beyond the machine.
    fn extra(self) -> Vec<String> {
        match self {
            Accel::Count => vec!["-icount".into(), ICOUNT.into()],
            Accel::Kvm | Accel::Tcg => Vec::new(),
        }
    }
}

/// Boots the benchmark image and reads its `BENCH` and `BENCHCOUNT`
/// lines.
fn radix_numbers(
    ctx: &Ctx,
    dir: &Path,
    base: &[u8],
    accel: Accel,
) -> Result<(Vec<Measurement>, Vec<Counts>)> {
    let image = dir.join("bench.img");
    let bytes = test::with_cmdline(base, &accel.cmdline(CMDLINE)).map_err(crate::Error::new)?;
    std::fs::write(&image, bytes).context(|| format!("writing {}", image.display()))?;
    let machine = Machine {
        firmware: Firmware::Bios,
        media: Media::Usb,
        ovmf: None,
        image: image.clone(),
        memory: VM_MEMORY.into(),
        cpus: VM_CPUS,
        kvm: accel == Accel::Kvm,
        cpu_model: None,
        serial: Serial::Pipe,
        display: false,
        reboot: false,
        gdb: false,
        qmp: Some(dir.join("bench.qmp")),
        extra: accel.extra(),
        write_log: None,
        keeps_image: false,
        direct: None,
    };
    let mut vm = pin::start(ctx, &machine, dir, "bench", TIMEOUT)?;
    let outcome = vm
        .expect("selftest bench: passed")
        .and_then(|()| vm.expect("Boot complete."))
        .and_then(|()| vm.expect_exit(test::QEMU_EXIT_SUCCESS));
    let log = vm.log();
    drop(vm);
    let _ = std::fs::remove_file(&image);
    if let Err(reason) = outcome {
        show_trouble(&log);
        let said: Vec<&str> = log.lines().filter(|line| line.contains("selftest bench")).collect();
        crate::bail!(
            "the benchmark boot failed: {reason}{}{}; serial log: {}",
            if said.is_empty() { "" } else { ": " },
            said.join(" | "),
            ctx.display(&dir.join("boot-bench.log"))
        );
    }
    Ok((parse(&log), parse_counts(&log)))
}

/// Boots the test image `base` with Spark running the POSIX benchmarks
/// and reads their `BENCH` and `BENCHCOUNT` lines, which Spark copies from
/// the program's terminal to the kernel log.
fn radix_posix_numbers(
    ctx: &Ctx,
    dir: &Path,
    base: &[u8],
    btrfs: &Path,
    accel: Accel,
) -> Result<(Vec<Measurement>, Vec<Counts>)> {
    let image = dir.join("posix-bench.img");
    let bytes =
        test::with_cmdline(base, &accel.cmdline(POSIX_CMDLINE)).map_err(crate::Error::new)?;
    std::fs::write(&image, bytes).context(|| format!("writing {}", image.display()))?;
    let mut extra = accel.extra();
    extra.extend(disk_args(dir, btrfs)?);
    let machine = Machine {
        firmware: Firmware::Bios,
        media: Media::Usb,
        ovmf: None,
        image: image.clone(),
        memory: VM_MEMORY.into(),
        cpus: VM_CPUS,
        kvm: accel == Accel::Kvm,
        cpu_model: None,
        serial: Serial::Pipe,
        display: false,
        reboot: false,
        gdb: false,
        qmp: Some(dir.join("posix-bench.qmp")),
        extra,
        write_log: None,
        keeps_image: false,
        direct: None,
    };
    let mut vm = pin::start(ctx, &machine, dir, "posix-bench", TIMEOUT)?;
    let outcome = vm.expect("posix-bench: done");
    let log = vm.log();
    drop(vm);
    let _ = std::fs::remove_file(&image);
    if let Err(reason) = outcome {
        show_trouble(&log);
        crate::bail!(
            "the POSIX benchmark boot failed: {reason}; serial log: {}",
            ctx.display(&dir.join("boot-posix-bench.log"))
        );
    }
    Ok((parse(&log), parse_counts(&log)))
}

/// What a program of the display rows' boots says when its reader waits
/// for the mouse's motions.
fn motions_wanted() -> String {
    format!("input: ready for {MOTIONS} motions")
}

/// The devices of the display rows' boots, beside the VGA card.
fn display_devices() -> [String; 4] {
    ["-device".into(), DISPLAY_CARD.into(), "-device".into(), DISPLAY_MOUSE.into()]
}

/// Sees the display rows' program in `vm` through: waits until it wants
/// the mouse's motions, sends them one at a time, and waits for `done`.
/// `ended` is what the program says if it ends before it wants them.
/// Gives what the host's KVM counted from before the first motion to
/// after the last ([`test::Vm::host_counts`]), the pauses between them
/// with it.
fn drive_display_rows(
    vm: &mut test::Vm,
    done: &str,
    ended: &str,
) -> std::result::Result<HostCounted, String> {
    if vm.expect_first(&[&motions_wanted(), ended])? != 0 {
        return Err("the program ended before its input rows".into());
    }
    let motion = [r#"{"type":"rel","data":{"axis":"x","value":1}}"#.to_string()];
    let before = vm.host_counts();
    for _ in 0..MOTIONS {
        vm.input_events(DISPLAY_SCREEN, &motion)?;
        std::thread::sleep(MOTION_PAUSE);
    }
    let counted = counted_since(&before, &vm.host_counts());
    match vm.expect_first(&[done, ended])? {
        0 => Ok(counted),
        _ => Err("the program failed".into()),
    }
}

/// How far each of the host's counters in `after` has gone on from
/// `before`.
fn counted_since(before: &[(String, u64)], after: &[(String, u64)]) -> HostCounted {
    let was = |name: &str| before.iter().find(|(known, _)| known == name).map_or(0, |(_, v)| *v);
    after.iter().map(|(name, value)| (name.clone(), value.saturating_sub(was(name)))).collect()
}

/// Fails unless `log`, of a display rows' boot, says that each card's
/// screen has the size the rows are compared at ([`DISPLAY_SIZES`]).
fn display_sizes(log: &str) -> std::result::Result<(), String> {
    match DISPLAY_SIZES.iter().find(|size| !log.contains(**size)) {
        Some(size) => Err(format!("nothing says that {size}")),
        None => Ok(()),
    }
}

/// The lines of `log` that the display rows' program `program` said, in
/// one, for an error.
pub(crate) fn said_by(log: &str, program: &str) -> String {
    let said: Vec<&str> = log.lines().filter(|line| line.contains(program)).collect();
    if said.is_empty() { String::new() } else { format!(": {}", said.join(" | ")) }
}

/// Boots the test image `base` with Spark running the display and input
/// rows ([`DISPLAY_ROWS`]) and reads their `BENCH` lines, and their
/// `BENCHCOUNT` lines. The machine has the VGA card the others have,
/// whose framebuffer is the firmware's card, a virtio graphics card and
/// a virtio mouse. Last is what the host counted for the mouse's motions.
fn radix_display_numbers(
    ctx: &Ctx,
    dir: &Path,
    base: &[u8],
    accel: Accel,
) -> Result<(Vec<Measurement>, Vec<Counts>, HostCounted)> {
    let image = dir.join("display-bench.img");
    let bytes =
        test::with_cmdline(base, &accel.cmdline(DISPLAY_CMDLINE)).map_err(crate::Error::new)?;
    std::fs::write(&image, bytes).context(|| format!("writing {}", image.display()))?;
    let mut extra = accel.extra();
    extra.extend(display_devices());
    let machine = Machine {
        firmware: Firmware::Bios,
        media: Media::Usb,
        ovmf: None,
        image: image.clone(),
        memory: VM_MEMORY.into(),
        cpus: VM_CPUS,
        kvm: accel == Accel::Kvm,
        cpu_model: None,
        serial: Serial::Pipe,
        display: false,
        reboot: false,
        gdb: false,
        qmp: Some(dir.join("display-bench.qmp")),
        extra,
        write_log: None,
        keeps_image: false,
        direct: None,
    };
    let mut vm = pin::start(ctx, &machine, dir, "display-bench", TIMEOUT)?;
    let outcome = drive_display_rows(&mut vm, "display-test: passed", "display-test: FAILED");
    let log = vm.log();
    drop(vm);
    let _ = std::fs::remove_file(&image);
    match outcome.and_then(|host| display_sizes(&log).map(|()| host)) {
        Ok(host) => Ok((parse(&log), parse_counts(&log), host)),
        Err(reason) => {
            show_trouble(&log);
            crate::bail!(
                "the display rows' boot failed: {reason}{}; serial log: {}",
                said_by(&log, "display-test: "),
                ctx.display(&dir.join("boot-display-bench.log"))
            )
        }
    }
}

/// Boots `kernel` with the `initrd` of [`linux_init`] on the machine of
/// [`radix_display_numbers`], for `linux-bench` to run its display and
/// input rows, and reads their `BENCH` lines. Last is what the host
/// counted for the mouse's motions.
fn linux_display_numbers(
    ctx: &Ctx,
    dir: &Path,
    kernel: &Path,
    initrd: &Path,
) -> Result<(Vec<Measurement>, HostCounted)> {
    let machine = Machine {
        firmware: Firmware::Bios,
        media: Media::Usb,
        ovmf: None,
        image: PathBuf::new(),
        memory: VM_MEMORY.into(),
        cpus: VM_CPUS,
        kvm: true,
        cpu_model: None,
        serial: Serial::Pipe,
        display: false,
        reboot: false,
        gdb: false,
        qmp: Some(dir.join("linux-display.qmp")),
        extra: display_devices().into(),
        write_log: None,
        keeps_image: false,
        direct: Some(DirectBoot {
            kernel: kernel.to_path_buf(),
            initrd: initrd.to_path_buf(),
            cmdline: format!("{LINUX_CMDLINE} {LINUX_DISPLAY_ARGS}"),
        }),
    };
    let mut vm = pin::start(ctx, &machine, dir, "linux-display", TIMEOUT)?;
    // linux-bench says what it could not measure and goes on to its end.
    let outcome = drive_display_rows(&mut vm, "linux-bench: done", "linux-bench: done");
    let log = vm.log();
    drop(vm);
    match outcome.and_then(|host| display_sizes(&log).map(|()| host)) {
        Ok(host) => Ok((parse(&log), host)),
        Err(reason) => {
            show_trouble(&log);
            crate::bail!(
                "the Linux display rows' boot failed: {reason}{}; serial log: {}",
                said_by(&log, "linux-bench: "),
                ctx.display(&dir.join("boot-linux-display.log"))
            )
        }
    }
}

/// Makes the benchmarks' disks afresh in `dir`, filled with bytes rather
/// than holes, which the host would read faster, and returns QEMU's
/// arguments for them: a virtio block device, `vda` on both systems
/// (`/devices/vda` on Radix, `/dev/vda` on Linux), an NVMe controller
/// with one namespace, `nvme0n1`, a second virtio block device, `vdb`,
/// a copy of the Btrfs disk `btrfs` ([`btrfs_disk`]), an SD card in an
/// SD card reader on PCI (QEMU's `sdhci-pci`), `mmcblk0`, and a DVD drive
/// on q35's AHCI controller, holding a disc of the same bytes as the
/// first two, read only: `cd0` on Radix, `/dev/sr0` on Linux. Each boot
/// gets the same disks, card and disc.
fn disk_args(dir: &Path, btrfs: &Path) -> Result<Vec<String>> {
    let mut args = vec!["-device".into(), "sdhci-pci,id=bench-reader".into()];
    for (name, device, media) in [
        ("bench-disk", "virtio-blk-pci,drive=bench-disk", ""),
        ("bench-nvme", "nvme,serial=bench,drive=bench-nvme", ""),
        ("bench-btrfs", "virtio-blk-pci,drive=bench-btrfs", ""),
        ("bench-sd", "sd-card,drive=bench-sd,bus=pcie.0/bench-reader/sd-bus", ""),
        ("bench-disc", "ide-cd,drive=bench-disc,bus=ide.0", ",media=cdrom,readonly=on"),
    ] {
        let disk = dir.join(format!("{name}.img"));
        if name == "bench-btrfs" {
            std::fs::copy(btrfs, &disk).context(|| format!("writing {}", disk.display()))?;
        } else {
            std::fs::write(&disk, vec![0x5a; DISK_BYTES])
                .context(|| format!("writing {}", disk.display()))?;
        }
        args.extend([
            "-drive".into(),
            format!("file={},if=none,id={name},format=raw{media}", qemu::option_value(&disk)),
            "-device".into(),
            device.into(),
        ]);
    }
    Ok(args)
}

/// Makes the Btrfs disk of the POSIX benchmarks in `dir` with Linux's
/// `mkfs.btrfs`, as a copy onto a filesystem mounted to compress with
/// zstd leaves it: [`BTRFS_FILES`] files of bytes that do not compress,
/// stored as they are, in `plain/`, and as many of text, compressed, in
/// `zstd/`, each [`BTRFS_FILE_BYTES`] long and named by its number. Each
/// boot gets a copy ([`disk_args`]).
fn btrfs_disk(ctx: &Ctx, dir: &Path) -> Result<PathBuf> {
    let tree = dir.join("bench-btrfs.tree");
    if tree.exists() {
        std::fs::remove_dir_all(&tree).context(|| format!("removing {}", tree.display()))?;
    }
    for (kind, bytes) in [("plain", noise as fn(usize, usize) -> Vec<u8>), ("zstd", text)] {
        let at = tree.join(kind);
        process::create_dir(&at)?;
        for n in 0..BTRFS_FILES {
            let file = at.join(n.to_string());
            std::fs::write(&file, bytes(n, BTRFS_FILE_BYTES))
                .context(|| format!("writing {}", file.display()))?;
        }
    }
    let disk = dir.join("bench-btrfs.base");
    let file = std::fs::File::create(&disk).context(|| format!("making {}", disk.display()))?;
    file.set_len(BTRFS_DISK_BYTES).context(|| format!("sizing {}", disk.display()))?;
    let mut cmd = std::process::Command::new(crate::btrfs::mkfs(ctx)?);
    cmd.args(["-q", "-f", "-L", "BENCH", "--compress", "zstd", "--rootdir"]).arg(&tree).arg(&disk);
    let made = process::run(ctx, &mut cmd);
    let _ = std::fs::remove_dir_all(&tree);
    made?;
    Ok(disk)
}

/// `len` bytes that do not compress: the `n`th run of a xorshift
/// generator's.
fn noise(n: usize, len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15 ^ (n as u64 + 1).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

/// `len` bytes of text, the `n`th: lines of common English words in an
/// order a xorshift generator picks, which zstd compresses about as much
/// as prose.
fn text(n: usize, len: usize) -> Vec<u8> {
    const WORDS: &[&str] = &[
        "the", "of", "and", "to", "a", "in", "is", "it", "that", "for", "on", "was", "with", "as",
        "be", "at", "by", "this", "from", "or", "an", "but", "not", "are", "which", "file", "disk",
        "data", "block", "tree", "page", "read", "write", "copy", "space", "free", "system",
        "kernel", "memory", "process", "every", "when", "where", "time", "first", "last", "new",
        "old", "each", "other", "more", "than", "into", "after", "before", "its", "their", "they",
        "there", "what", "about", "would", "could", "should",
    ];
    let mut state = 0x2545_f491_4f6c_dd1d ^ (n as u64 + 1).wrapping_mul(0x94d0_49bb_1331_11eb);
    let mut out = Vec::with_capacity(len + 16);
    let mut column = 0;
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let word = WORDS[(state >> 40) as usize % WORDS.len()];
        out.extend_from_slice(word.as_bytes());
        column += word.len() + 1;
        if column > 72 {
            out.push(b'\n');
            column = 0;
        } else {
            out.push(b' ');
        }
    }
    out.truncate(len);
    out
}

/// Builds and runs the Linux baseline on the host, with the POSIX
/// benchmarks at `posix` and git at `git`.
fn linux_numbers(ctx: &Ctx, posix: &Path, git: Option<&Path>) -> Result<Vec<Measurement>> {
    step("Measuring the same operations on this machine's own Linux, for reference");
    let mut cmd = process::cargo(ctx);
    cmd.args(["run", "--quiet", "--release", "-p", "linux-bench", "--", "--posix-bench"])
        .arg(posix);
    if let Some(git) = git {
        cmd.arg("--git").arg(git);
    }
    let output = process::output(ctx, &mut cmd)?;
    Ok(parse(&String::from_utf8_lossy(&output.stdout)))
}

/// The measurements in `text`, from lines like
/// `bench[7]: BENCH name=syscall_null ns=120.50 iterations=200000`.
pub fn parse(text: &str) -> Vec<Measurement> {
    text.lines()
        .filter_map(|line| {
            let fields = line.split_once("BENCH ")?.1;
            let (mut name, mut ns, mut iterations) = (None, None, None);
            for field in fields.split_whitespace() {
                match field.split_once('=') {
                    Some(("name", value)) => name = Some(value.to_string()),
                    // A time is a finite number, never below 0: `nan`
                    // and `inf` parse as f64 but no JSON reader takes them.
                    Some(("ns", value)) => {
                        ns = value.parse::<f64>().ok().filter(|ns| ns.is_finite() && *ns >= 0.0);
                    }
                    Some(("iterations", value)) => iterations = value.parse::<u64>().ok(),
                    _ => {}
                }
            }
            Some(Measurement { name: name?, ns: ns?, iterations: iterations? })
        })
        .collect()
}

/// The kernel's event counts in `text`.
pub fn parse_counts(text: &str) -> Vec<Counts> {
    text.lines()
        .filter_map(|line| {
            let fields = line.split_once("BENCHCOUNT ")?.1;
            let (mut group, mut rounds, mut events) = (None, None, Vec::new());
            for field in fields.split_whitespace() {
                match field.split_once('=')? {
                    ("group", value) => group = Some(value.to_string()),
                    ("rounds", value) => rounds = value.parse::<u64>().ok(),
                    (name, value) => events.push((name.to_string(), value.parse::<u64>().ok()?)),
                }
            }
            Some(Counts { group: group?, rounds: rounds?.max(1), events })
        })
        .collect()
}

pub(crate) fn find<'a>(measurements: &'a [Measurement], name: &str) -> Option<&'a Measurement> {
    measurements.iter().find(|m| m.name == name)
}

/// A duration in nanoseconds, the way the report shows it.
pub(crate) fn show(ns: f64) -> String {
    if ns >= 10_000.0 { format!("{:.1} µs", ns / 1000.0) } else { format!("{ns:.0} ns") }
}

/// The commit measured: CI's, else the checkout's.
pub(crate) fn commit(ctx: &Ctx) -> String {
    if let Ok(sha) = std::env::var("GITHUB_SHA") {
        return sha.chars().take(12).collect();
    }
    let mut cmd = std::process::Command::new("git");
    cmd.arg("-C").arg(&ctx.root).args(["rev-parse", "--short=12", "HEAD"]);
    match cmd.output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => "an unknown commit".into(),
    }
}

/// The host CPU's name, from /proc/cpuinfo.
pub(crate) fn host_cpu() -> String {
    host_cpu_model().unwrap_or_else(|| "an unknown CPU".into())
}

/// The host CPU's model as /proc/cpuinfo names it, when it does.
pub(crate) fn host_cpu_model() -> Option<String> {
    let info = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    info.lines()
        .find_map(|line| line.strip_prefix("model name")?.split_once(':'))
        .map(|(_, name)| name.trim().to_string())
}

pub(crate) fn host_kernel() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map_or_else(|_| "unknown".into(), |release| release.trim().to_string())
}

/// The Markdown report.
fn report(ctx: &Ctx, numbers: &Numbers, kvm: bool) -> String {
    let mut out = String::new();
    let title = if numbers.display_only { "display and input rows" } else { "benchmarks" };
    let _ = writeln!(out, "## Radix {title}\n");
    let baseline = if numbers.linux_vm.is_empty() {
        "Linux was not measured in a virtual machine this time, so there is no ratio".to_string()
    } else {
        format!(
            "Linux (VM) is Linux {} in a virtual machine set up the same way, the baseline \
             Radix must match: the gate fails at any ratio over {GATE_RATIO:.2} (lower is \
             better)",
            numbers.vm_release.as_deref().unwrap_or("of an unknown release")
        )
    };
    let _ = writeln!(
        out,
        "Radix {VERSION} at {}, in QEMU {} with {VM_CPUS} CPUs, on {}. {baseline}. Linux (host) \
         is Linux {} on the same machine, outside any virtual machine, for reference. Each \
         number is the average cost of one operation, or the middle one of 400 for the display \
         and input rows{}; lower is better.\n",
        commit(ctx),
        if kvm { "under KVM" } else { "without KVM (emulated, so not comparable)" },
        host_cpu(),
        host_kernel(),
        match (numbers.runs, numbers.more) {
            (0 | 1, _) => String::new(),
            (runs, 0) => {
                format!(", in the fastest of {runs} runs (Radix and Linux (VM) measured in turn)")
            }
            (runs, more) => format!(
                ", in the fastest of {} runs (Radix and Linux (VM) measured in turn), or of up to \
                 {runs} for the operations measured again because one of them was over the gate",
                runs - more
            ),
        },
    );
    rows_table(&mut out, numbers);
    if !numbers.display_only {
        let _ = writeln!(
            out,
            "\nRound trips pass one message there and back between two programs (two threads \
             on Linux), pinned to one CPU or to two. Under a hypervisor, a wake-up on another \
             CPU is an interrupt the host delivers, so two-CPU numbers in a virtual machine \
             carry the host's cost on top; Linux (VM) pays it too. A ratio in bold is over \
             the gate's {GATE_RATIO:.2}. docs/design/ipc.md describes each measurement."
        );
    }
    if !numbers.counts.is_empty() {
        counts_table(&mut out, &numbers.counts, numbers.runs > 1);
    }
    host_table(&mut out, &numbers.host, numbers.runs > 1);
    out
}

/// The report's table: a line for each row with what both systems took,
/// or for each of [`DISPLAY_ROWS`] alone when only they were measured.
fn rows_table(out: &mut String, numbers: &Numbers) {
    let _ = writeln!(
        out,
        "| Operation | Radix | Linux (VM) | Ratio | Linux (host) | Linux equivalent |"
    );
    let _ = writeln!(out, "| --- | ---: | ---: | ---: | ---: | --- |");
    let measured =
        |list: &[Measurement], name| find(list, name).map_or(String::new(), |m| show(m.ns));
    let table: Vec<&Row> =
        if numbers.display_only { DISPLAY_ROWS.iter().collect() } else { rows().collect() };
    for row in table {
        let ours = find(&numbers.radix, row.radix).map_or("missing".into(), |m| show(m.ns));
        let (vm, host, how) = match row.linux {
            Some((name, how)) => {
                (measured(&numbers.linux_vm, name), measured(&numbers.linux_host, name), how)
            }
            None => (String::new(), String::new(), "none"),
        };
        let ratio = match ratio(numbers, row) {
            Some(ratio) if ratio > GATE_RATIO && row.gated() => format!("**{}**", shown(ratio)),
            Some(ratio) if row.gate == Gate::Yet => format!("{} (not gated yet)", shown(ratio)),
            Some(ratio) if row.gate == Gate::Emulated => {
                format!("{} (not gated: QEMU's emulation)", shown(ratio))
            }
            Some(ratio) => shown(ratio),
            None => String::new(),
        };
        let _ = writeln!(out, "| {} | {ours} | {vm} | {ratio} | {host} | {how} |", row.what);
    }
}

/// What the host did for each of the mouse's motions on each system, by
/// KVM's counters: nothing where the host counted nothing. A counter
/// that rounds to no hundredth a motion on both systems is left out.
fn host_table(out: &mut String, host: &HostCounts, first_of_several: bool) {
    let each = |count: u64| count as f64 / MOTIONS as f64;
    let told = |count: u64| each(count) >= 0.005;
    let shown = |name: &str, count: u64| {
        if name.ends_with("_ns") { show(each(count)) } else { format!("{:.2}", each(count)) }
    };
    let theirs = |name: &str| host.linux.iter().find(|(known, _)| known == name).map(|(_, v)| *v);
    let rows: Vec<&(String, u64)> = host
        .radix
        .iter()
        .filter(|(name, ours)| told(*ours) || theirs(name).is_some_and(told))
        .collect();
    if rows.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n### What the host did for each motion of the mouse\n");
    let _ = writeln!(out, "| KVM's counter | Radix | Linux (VM) |\n| --- | ---: | ---: |");
    for (name, ours) in rows {
        let linux = theirs(name).map_or(String::new(), |count| shown(name, count));
        let _ = writeln!(out, "| {} | {} | {linux} |", name.replace('_', " "), shown(name, *ours));
    }
    let _ = writeln!(
        out,
        "\nCounted by the host's KVM over the CPUs of each virtual machine{}, from before the \
         first of the {MOTIONS} motions to after the last, the 5 ms between them with it, and \
         divided by the motions. Exits is every time a CPU of the virtual machine stopped \
         for the host, which costs far more than the instructions around it; the other \
         counters say why it stopped or what the host then did. Exits for I/O ports here \
         are the serial port's: each system's program writes its results there when it has \
         read the last motion. The kernel's own counts above show the exits it knows it \
         asks for; this table shows them all.",
        if first_of_several { " in the first run" } else { "" }
    );
}

/// What the kernel did per operation: under a hypervisor each timer write,
/// interrupt sent and halt is an exit to the host, so these explain most
/// of the numbers above.
fn counts_table(out: &mut String, counts: &[Counts], first_of_several: bool) {
    let _ = writeln!(out, "\n### Kernel events per operation\n");
    let _ = write!(out, "| Benchmark |");
    for (_, heading) in EVENTS {
        let _ = write!(out, " {heading} |");
    }
    let _ = write!(out, "\n| --- |");
    for _ in EVENTS {
        let _ = write!(out, " ---: |");
    }
    out.push('\n');
    for group in counts {
        let _ = write!(out, "| {} |", group.group.replace('_', " "));
        for (name, _) in EVENTS {
            let value = group.events.iter().find(|(event, _)| event == name).map(|(_, v)| *v);
            match value {
                Some(value) if name.ends_with("_ns") => {
                    let _ = write!(out, " {} |", show(value as f64 / group.rounds as f64));
                }
                Some(value) => {
                    let _ = write!(out, " {:.2} |", value as f64 / group.rounds as f64);
                }
                None => out.push_str(" |"),
            }
        }
        out.push('\n');
    }
    let _ = writeln!(
        out,
        "\nCounted over all CPUs while each benchmark ran{}, including starting and stopping \
         its programs, and divided by its rounds. A round trip on one CPU needs two switches; \
         anything else is overhead. For the POSIX benchmarks, idle on its CPU is how long the \
         CPU they run on sat idle, waiting, and busy elsewhere how long the other CPUs \
         worked meanwhile. Waiting for TLB flushes is how long a CPU that changed a mapping \
         waited for the other CPUs to flush it, and flushes left to the host how many of \
         them it neither interrupted nor waited for, because the host had stopped them and \
         flushes for them when it runs them again. The tlb shootdown linux row is Linux's \
         own count in its virtual machine: the TLB interrupts its other CPU took. A display \
         row is counted over 100 more operations made after the timed ones, each without \
         the rest after it, and input to reader from the reader's first wait to its last \
         motion read, the 5 ms between the motions with it: three switches a motion are \
         its interrupt's CPU going from idle to the driver's thread, to the reader, and \
         back.",
        if first_of_several { " in the first run" } else { "" }
    );
}

fn json_list(out: &mut String, measurements: &[Measurement]) {
    out.push('[');
    for (i, m) in measurements.iter().enumerate() {
        let comma = if i == 0 { "" } else { "," };
        // Names are [a-z0-9_] by construction, so need no escaping.
        let _ = write!(
            out,
            "{comma}\n    {{\"name\": \"{}\", \"ns\": {:.2}, \"iterations\": {}}}",
            m.name, m.ns, m.iterations
        );
    }
    out.push_str("\n  ]");
}

/// `text` as a JSON string, quoted.
pub(crate) fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The results as JSON, for tools that track them over time.
fn results_json(ctx: &Ctx, numbers: &Numbers, kvm: bool) -> String {
    let mut out = String::from("{\n");
    let _ = writeln!(out, "  \"version\": {},", json_string(VERSION));
    let _ = writeln!(out, "  \"commit\": {},", json_string(&commit(ctx)));
    let _ = writeln!(out, "  \"kvm\": {kvm},");
    let _ = writeln!(out, "  \"host_cpu\": {},", json_string(&host_cpu()));
    let _ = writeln!(out, "  \"host_kernel\": {},", json_string(&host_kernel()));
    let _ = writeln!(out, "  \"gate_ratio\": {GATE_RATIO:.2},");
    let _ = writeln!(out, "  \"runs\": {},", numbers.runs);
    let _ = writeln!(out, "  \"more_runs\": {},", numbers.more);
    out.push_str("  \"radix\": ");
    json_list(&mut out, &numbers.radix);
    out.push_str(",\n  \"linux_vm\": ");
    json_list(&mut out, &numbers.linux_vm);
    out.push_str(",\n  \"linux\": ");
    json_list(&mut out, &numbers.linux_host);
    out.push_str("\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The entries of a "newc" archive as (name, mode, inode, data), up to
    /// the trailer, which must come last and fill the archive to a
    /// multiple of 4 bytes.
    fn read_newc(archive: &[u8]) -> Vec<(String, u32, u32, Vec<u8>)> {
        let field = |at: usize, n: usize| {
            let text = std::str::from_utf8(&archive[at + 6 + n * 8..at + 14 + n * 8]).unwrap();
            u32::from_str_radix(text, 16).unwrap()
        };
        let mut entries = Vec::new();
        let mut at = 0;
        loop {
            assert_eq!(&archive[at..at + 6], b"070701");
            let (ino, mode, size, name_size) =
                (field(at, 0), field(at, 1), field(at, 6), field(at, 11));
            let name_at = at + 110;
            let name = std::str::from_utf8(&archive[name_at..name_at + name_size as usize - 1]);
            let data_at = (name_at + name_size as usize).next_multiple_of(4);
            let data = archive[data_at..data_at + size as usize].to_vec();
            at = (data_at + size as usize).next_multiple_of(4);
            if name == Ok("TRAILER!!!") {
                assert_eq!(at, archive.len(), "the trailer is the last entry");
                return entries;
            }
            entries.push((name.unwrap().to_string(), mode, ino, data));
        }
    }

    #[test]
    fn a_tree_becomes_an_archive_of_its_folders_and_files() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("ob-newc-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("etc")).unwrap();
        std::fs::write(root.join("bin/tool"), b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(root.join("bin/tool"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        std::fs::write(root.join("etc/passwd"), b"root:x:0:0\n").unwrap();
        std::fs::set_permissions(root.join("etc/passwd"), std::fs::Permissions::from_mode(0o640))
            .unwrap();
        std::fs::write(root.join("empty"), b"").unwrap();
        std::fs::set_permissions(root.join("empty"), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        // A link is archived as the file it points to.
        std::os::unix::fs::symlink("tool", root.join("bin/alias")).unwrap();
        let archive = newc_tree(&root, 100).unwrap();
        let kept = read_newc(&newc_tree_with_links(&root, 100).unwrap());
        assert_eq!((kept[1].0.as_str(), kept[1].1), ("bin/alias", 0o120_777));
        assert_eq!(kept[1].3, b"tool");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(archive.len() % 4, 0);
        let entries = read_newc(&archive);
        let shown: Vec<_> =
            entries.iter().map(|(name, mode, ino, _)| (name.as_str(), *mode, *ino)).collect();
        assert_eq!(
            shown,
            [
                ("bin", 0o040_755, 100),
                ("bin/alias", 0o100_755, 101),
                ("bin/tool", 0o100_755, 102),
                ("empty", 0o100_644, 103),
                ("etc", 0o040_755, 104),
                ("etc/passwd", 0o100_640, 105),
            ]
        );
        assert_eq!(entries[1].3, b"#!/bin/sh\n");
        assert_eq!(entries[2].3, b"#!/bin/sh\n");
        assert_eq!(entries[3].3, b"");
        assert_eq!(entries[5].3, b"root:x:0:0\n");
    }

    #[test]
    fn reads_a_machines_numbers() {
        let file = "machine: Intel(R) Core(TM) i7-8550U CPU @ 1.80GHz\n\
                    kernel: Linux 6.8.0-38-generic\n\
                    mitigations: default\n\
                    dukovo: system Radix 0.10.0 (Dukovo Server 0.10.0)\n\
                    dukovo: BENCH name=syscall_null ns=40.00 iterations=200000\n\
                    dukovo: BENCH name=cpu_cycle ns=0.56 iterations=100000000\n\
                    dukovo: BENCH name=posix_signal ns=900.00 iterations=100000\n\
                    linux: BENCH name=getppid ns=50.00 iterations=200000\n\
                    linux: BENCH name=cpu_cycle ns=0.56 iterations=100000000\n\
                    linux: BENCH name=posix_signal ns=600.00 iterations=100000\n\
                    BENCH name=getppid ns=1.00 iterations=1\n";
        let (numbers, facts) = machine_numbers(file);
        assert_eq!(numbers.radix.len(), 3);
        assert_eq!(find(&numbers.linux_vm, "getppid").map(|m| m.ns), Some(50.0));
        assert_eq!(
            facts,
            [
                "the machine is Intel(R) Core(TM) i7-8550U CPU @ 1.80GHz",
                "Linux is Linux 6.8.0-38-generic",
                "Linux's mitigations are default",
                "Dukovo is Radix 0.10.0 (Dukovo Server 0.10.0)",
            ]
        );
        let report = machine_report(&numbers, &facts);
        assert!(report.contains("| System call, entry and exit only | 40 ns | 50 ns | 0.80 |"));
        assert!(report.contains("at 1.79 GHz on Dukovo and 1.79 GHz on Linux"));
        assert!(report.contains("Slower on Dukovo than on Linux: POSIX: signal sent"));
        assert!(!report.contains("Disk: 4 KiB read"), "rows measured on neither side are left out");
    }

    #[test]
    fn reads_bench_lines() {
        let log = "[    0.6] bench[7]: BENCH name=syscall_null ns=965.01 iterations=200000\n\
                   noise\n\
                   BENCH name=getppid ns=98.00 iterations=40000\n\
                   BENCH name=broken ns=x iterations=1\n\
                   BENCH name=nan ns=nan iterations=1\n\
                   BENCH name=inf ns=inf iterations=1\n\
                   BENCH name=negative ns=-1 iterations=1\n";
        assert_eq!(
            parse(log),
            [
                Measurement { name: "syscall_null".into(), ns: 965.01, iterations: 200_000 },
                Measurement { name: "getppid".into(), ns: 98.0, iterations: 40_000 },
            ]
        );
    }

    #[test]
    fn reads_count_lines() {
        let log = "[ 1.2] BENCHCOUNT group=endpoint_same_cpu rounds=100 switches=200 ipis=0\n\
                   BENCHCOUNT group=broken rounds=1 switches=x\n";
        assert_eq!(
            parse_counts(log),
            [Counts {
                group: "endpoint_same_cpu".into(),
                rounds: 100,
                events: vec![("switches".into(), 200), ("ipis".into(), 0)],
            }]
        );
    }

    #[test]
    fn events_name_what_the_kernel_and_linux_bench_print() {
        let programs = [
            include_str!("../../../kernel/radix/src/usertest.rs"),
            include_str!("../../../userspace/posix/bench.c"),
        ];
        for (name, _) in EVENTS {
            assert!(programs.iter().any(|source| source.contains(&format!("{name}="))), "{name}");
        }
        let linux = include_str!("../../linux-bench/src/main.rs");
        assert!(linux.contains("BENCHCOUNT group=tlb_shootdown_linux rounds={rounds} ipis="));
    }

    #[test]
    fn counts_show_per_round_and_leave_missing_events_empty() {
        let counts = parse_counts(
            "BENCHCOUNT group=tlb_shootdown rounds=100 switches=0 ipis=100 \
             shootdown_wait_ns=500000 shootdowns_left=3\n\
             BENCHCOUNT group=tlb_shootdown_linux rounds=100 ipis=100\n",
        );
        let mut out = String::new();
        counts_table(&mut out, &counts, false);
        assert!(
            out.contains("| tlb shootdown | 0.00 | | 1.00 | | | 5000 ns | 0.03 | | |"),
            "{out}"
        );
        assert!(out.contains("| tlb shootdown linux | | | 1.00 | | | | | | |"), "{out}");
    }

    #[test]
    fn rows_are_unique() {
        for (i, row) in ROWS.iter().enumerate() {
            assert!(ROWS[i + 1..].iter().all(|other| other.radix != row.radix), "{}", row.radix);
        }
    }

    #[test]
    fn rows_name_what_the_programs_print() {
        let programs = [
            include_str!("../../../userspace/usertests/src/bench.rs"),
            include_str!("../../../userspace/usertests/src/pairs.rs"),
            include_str!("../../../userspace/posix/bench.c"),
        ];
        // The lx_ rows are measured by linux-bench itself, run on Radix too.
        let linux_bench = [include_str!("../../linux-bench/src/main.rs")];
        for row in ROWS {
            let source: &[&str] =
                if row.radix.starts_with("lx_") { &linux_bench } else { &programs };
            assert!(prints(source, row.radix), "{}", row.radix);
        }
    }

    #[test]
    fn the_container_rows_are_measured_by_ob_against_the_runners_runtime() {
        let rows: Vec<&Row> = ROWS.iter().filter(|row| row.host).collect();
        let names: Vec<&str> = rows.iter().map(|row| row.radix).collect();
        assert_eq!(
            names,
            [
                "ct_start",
                "ct_exec",
                "ct_tcp_segment",
                "ct_tcp_carried",
                "ct_podman_run",
                "ct_nginx",
                "ct_freeze",
                "sched_switch_limited",
                "ct_checkpoint",
                "ct_restore"
            ]
        );
        // Not gated until CI's numbers say which ratio each is held to.
        assert!(rows.iter().all(|row| row.gate == Gate::Yet));
        let source = include_str!("bench_containers.rs");
        for name in names {
            assert!(source.contains(&format!("\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn a_container_row_is_held_to_the_runners_runtime_not_the_virtual_machines_linux() {
        let row = ROWS.iter().find(|row| row.radix == "ct_start").unwrap();
        let numbers = Numbers {
            vm_release: None,
            runs: 1,
            more: 0,
            radix: vec![measurement("ct_start", 30e6)],
            machines: Vec::new(),
            counts: Vec::new(),
            host: HostCounts::default(),
            display_only: false,
            linux_vm: vec![measurement("ct_start", 1.0)],
            linux_host: vec![measurement("ct_start", 20e6)],
        };
        assert_eq!(ratio(&numbers, row), Some(1.5));
    }

    #[test]
    fn linux_rows_name_what_linux_bench_prints() {
        let program = [
            include_str!("../../linux-bench/src/main.rs"),
            include_str!("../../../userspace/posix/bench.c"),
        ];
        for row in ROWS.iter().filter(|row| !row.host) {
            let (name, _) = row.linux.expect("every row has a Linux equivalent");
            assert!(prints(&program, name), "{name}");
        }
    }

    /// Whether one of the programs prints a measurement called `name`:
    /// whole, or as a name its place on the CPUs is added to.
    fn prints(programs: &[&str], name: &str) -> bool {
        let base = name.trim_end_matches("_same_cpu").trim_end_matches("_cross_cpu");
        let forms = [
            format!("\"{name}\""),
            format!("\"{base}\""),
            format!("name={base} "),
            format!("{base}_{{place}}"),
        ];
        programs.iter().any(|source| forms.iter().any(|form| source.contains(form.as_str())))
    }

    fn measurement(name: &str, ns: f64) -> Measurement {
        Measurement { name: name.into(), ns, iterations: 1 }
    }

    fn numbers(radix_ns: f64, linux_ns: f64) -> Numbers {
        let mut numbers = Numbers {
            vm_release: None,
            runs: 1,
            more: 0,
            radix: Vec::new(),
            machines: Vec::new(),
            counts: Vec::new(),
            host: HostCounts::default(),
            display_only: false,
            linux_vm: Vec::new(),
            linux_host: Vec::new(),
        };
        for row in ROWS {
            numbers.radix.push(measurement(row.radix, radix_ns));
            numbers.linux_vm.push(measurement(row.linux.expect("a Linux row").0, linux_ns));
        }
        numbers
    }

    /// [`numbers`] at parity, each row's Radix side measured by the machine
    /// its name says: `posix_` by the POSIX benchmarks', `lx_` by the Linux
    /// program's, `ct_` by Podman's and the rest by selftest=bench.
    fn numbers_by_machine() -> Numbers {
        let mut numbers = numbers(100.0, 100.0);
        numbers.machines = ROWS
            .iter()
            .map(|row| {
                let boot = match row.radix.split('_').next() {
                    Some("posix") => Boot::Posix,
                    Some("lx") => Boot::LinuxProgram,
                    Some("ct") => Boot::Containers,
                    Some("sched") if row.radix == "sched_switch_limited" => Boot::Containers,
                    _ => Boot::Selftest,
                };
                (row.radix.to_string(), boot)
            })
            .collect();
        numbers
    }

    fn over(numbers: &Numbers, radix: &str) -> Over {
        let row = ROWS.iter().find(|row| row.radix == radix).expect("a row");
        Over { radix: row.radix, what: row.what, ratio: ratio(numbers, row) }
    }

    #[test]
    fn a_row_over_the_gate_boots_again_only_the_machine_that_measures_it() {
        let numbers = numbers_by_machine();
        let disk = over(&numbers, "posix_disk_write_mib");
        let btrfs = over(&numbers, "posix_btrfs_fsync");
        let copy = over(&numbers, "memory_copy");
        assert_eq!(boots_again(&numbers, &[disk]), [Boot::Posix]);
        // Each machine once, in the order a run boots them.
        assert_eq!(
            boots_again(&numbers, &[btrfs, copy, over(&numbers, "posix_disk_write_mib")]),
            [Boot::Selftest, Boot::Posix]
        );
    }

    #[test]
    fn a_row_no_machine_measured_boots_every_runs_machines_again() {
        let mut numbers = numbers_by_machine();
        numbers.machines.retain(|(name, _)| name != "posix_btrfs_fsync");
        let btrfs = over(&numbers, "posix_btrfs_fsync");
        assert_eq!(boots_again(&numbers, &[btrfs]), Boot::EVERY_RUN);
    }

    #[test]
    fn linux_counts_a_run_only_for_rows_whose_radix_machine_it_booted() {
        let numbers = numbers_by_machine();
        let posix_only = [Boot::Posix];
        // getppid is Linux's side of selftest=bench's syscall_null.
        assert!(!numbers.measured_in("getppid", &posix_only));
        assert!(numbers.measured_in("posix_btrfs_fsync", &posix_only));
        assert!(!numbers.measured_in("lx_syscall_null", &posix_only));
        assert!(numbers.measured_in("getppid", &Boot::EVERY_RUN));
        // An operation no row compares, or a row no run has measured on
        // Radix's side, is kept as before.
        assert!(numbers.measured_in("linux-only operation", &posix_only));
        let mut unmeasured = numbers_by_machine();
        unmeasured.machines.clear();
        assert!(unmeasured.measured_in("getppid", &posix_only));
    }

    #[test]
    fn each_linux_operation_in_the_virtual_machine_is_the_baseline_of_one_row() {
        // A run that boots one of Radix's machines keeps Linux's numbers for
        // that machine's rows alone, by the Linux operation's name, so no
        // two rows may share one.
        let names: Vec<&str> = ROWS
            .iter()
            .filter(|row| !row.host)
            .filter_map(|row| row.linux.map(|(name, _)| name))
            .collect();
        for name in &names {
            assert_eq!(names.iter().filter(|other| *other == name).count(), 1, "{name}");
        }
    }

    #[test]
    fn keeping_radix_numbers_notes_the_machine_of_each_row_once() {
        let mut numbers = numbers(100.0, 100.0);
        numbers.radix.clear();
        numbers.keep_radix(Boot::Posix, vec![measurement("posix_poll", 90.0)]);
        numbers.keep_radix(Boot::Selftest, vec![measurement("posix_poll", 80.0)]);
        assert_eq!(numbers.machine_of("posix_poll"), Some(Boot::Posix));
        assert_eq!(numbers.machine_of("syscall_null"), None);
        assert_eq!(find(&numbers.radix, "posix_poll").map(|m| m.ns), Some(80.0));
    }

    #[test]
    fn the_hosts_counts_are_what_was_counted_since_and_told_a_motion() {
        let count = |name: &str, value: u64| (name.to_string(), value);
        let before = [count("exits", 1_000), count("halt_exits", 50)];
        let after = [count("exits", 3_000), count("halt_exits", 850), count("io_exits", 1)];
        let radix = counted_since(&before, &after);
        assert_eq!(radix, [count("exits", 2_000), count("halt_exits", 800), count("io_exits", 1)]);
        // Nothing is counted where QEMU emulates, and then nothing is told.
        let mut none = String::new();
        host_table(&mut none, &HostCounts::default(), false);
        assert_eq!(none, "");

        let linux =
            vec![count("exits", 1_200), count("halt_exits", 400), count("halt_wait_ns", 4_000)];
        let mut radix = radix;
        radix.push(count("halt_wait_ns", 2_000_000));
        let mut out = String::new();
        host_table(&mut out, &HostCounts { radix, linux }, false);
        assert!(out.contains("| exits | 5.00 | 3.00 |"), "{out}");
        assert!(out.contains("| halt exits | 2.00 | 1.00 |"), "{out}");
        assert!(out.contains("| halt wait ns | 5000 ns | 10 ns |"), "{out}");
        // One exit to QEMU in 400 motions rounds to none.
        assert!(!out.contains("io exits"), "{out}");
    }

    #[test]
    fn a_table_of_the_display_rows_alone_shows_no_other_row() {
        let mut measured = numbers(100.0, 100.0);
        let mut all = String::new();
        rows_table(&mut all, &measured);
        assert!(all.contains(ROWS[0].what), "{all}");
        measured.display_only = true;
        let mut alone = String::new();
        rows_table(&mut alone, &measured);
        for row in DISPLAY_ROWS {
            assert!(alone.contains(row.what), "{}", row.what);
        }
        assert!(!alone.contains(ROWS[0].what), "{alone}");
    }

    #[test]
    fn gate_passes_at_parity_and_fails_beyond_it() {
        assert!(check_gate(&numbers(100.0, 100.0)).is_ok());
        assert!(check_gate(&numbers(99.0, 100.0)).is_ok());
        assert!(check_gate(&numbers(100.1, 100.0)).is_err());
        assert!(check_gate(&numbers(104.0, 100.0)).is_err());
        assert_eq!(
            over_gate(&numbers(100.1, 100.0)).len(),
            ROWS.iter().filter(|r| r.linux.is_some() && r.gated()).count()
        );
        let mut missing = numbers(90.0, 100.0);
        let gated = ROWS.iter().rposition(Row::gated).expect("a gated row");
        missing.radix.remove(gated);
        assert!(check_gate(&missing).is_err());
        let mut no_vm = numbers(90.0, 100.0);
        no_vm.linux_vm.clear();
        assert!(check_gate(&no_vm).is_err());
    }

    #[test]
    fn only_rows_a_little_over_parity_are_close() {
        let one_close = |radix_ns: f64| {
            let mut numbers = numbers(90.0, 100.0);
            numbers.radix[0].ns = radix_ns;
            over_gate(&numbers)
        };
        assert!(!only_close(&one_close(100.0)), "nothing over the gate is nothing to defer");
        assert!(only_close(&one_close(105.0)));
        assert!(only_close(&one_close(110.0)));
        assert!(!only_close(&one_close(110.5)));
        let mut missing = numbers(105.0, 100.0);
        let gated = ROWS.iter().rposition(Row::gated).expect("a gated row");
        missing.linux_vm.remove(gated);
        assert!(!only_close(&over_gate(&missing)), "a row not measured is never close");
        assert_eq!(listed(&one_close(105.0)), format!("{} (1.05 times Linux)", ROWS[0].what));
    }

    #[test]
    fn a_row_reported_only_never_fails_the_gate() {
        let mut numbers = numbers(90.0, 100.0);
        for row in ROWS.iter().filter(|r| !r.gated()) {
            let ours = numbers.radix.iter_mut().find(|m| m.name == row.radix).expect("measured");
            ours.ns = 200.0;
        }
        assert!(check_gate(&numbers).is_ok());
        assert!(ROWS.iter().any(|r| r.radix == "posix_git_status" && r.gate == Gate::Yet));
        assert!(ROWS.iter().any(|r| r.radix == "posix_poll_idle" && r.gate == Gate::Yet));
        assert!(ROWS.iter().any(|r| r.radix == "posix_map_file_read" && r.gate == Gate::Yet));
        assert!(ROWS.iter().any(|r| r.radix == "posix_sd_read_mib" && r.gate == Gate::Emulated));
        assert!(ROWS.iter().any(|r| r.radix == "posix_sd_write_64k" && r.gate == Gate::Emulated));
        assert!(ROWS.iter().any(|r| r.radix == "posix_sd_write_4k" && r.gate == Gate::Held));
    }

    #[test]
    fn a_ratio_over_the_gate_never_shows_as_parity() {
        assert_eq!(shown(0.934), "0.93");
        assert_eq!(shown(1.0), "1.00");
        assert_eq!(shown(1.004), "1.004");
        assert_eq!(shown(1.006), "1.01");
    }

    #[test]
    fn each_operation_keeps_its_fastest_run() {
        let mut best = Vec::new();
        keep_best(&mut best, vec![measurement("a", 100.0), measurement("b", 50.0)]);
        keep_best(&mut best, vec![measurement("a", 90.0), measurement("b", 70.0)]);
        keep_best(&mut best, vec![measurement("c", 10.0), measurement("a", 95.0)]);
        assert_eq!(best, [measurement("a", 90.0), measurement("b", 50.0), measurement("c", 10.0)]);
    }

    #[test]
    fn the_container_rows_have_no_budget_and_are_not_counted() {
        assert!(BUDGETS.iter().all(|(name, _)| !name.starts_with("ct_")));
        let source = include_str!("bench.rs");
        let counting = source.split("fn count_instructions").nth(1).unwrap();
        let counting = counting.split("\n}\n").next().unwrap();
        assert!(!counting.contains("container_bench"));
    }

    #[test]
    fn budgets_name_rows_on_one_cpu() {
        for &(name, budget) in BUDGETS {
            assert!(rows().any(|row| row.radix == name), "{name}");
            assert!(!name.ends_with("_cross_cpu") && !name.ends_with("_parallel"), "{name}");
            assert!(budget > 0, "{name}");
        }
    }

    /// Whether `source` prints a row called `name`: whole, or as a name
    /// that a card's is added to, where the source calls the card `word`.
    fn printed_by(source: &str, name: &str, word: &str) -> bool {
        // The time that passed is a row printed after the one it is
        // named for.
        if let Some(row) = name.strip_suffix("_passed") {
            return source.contains("name={name}_passed ") && printed_by(source, row, word);
        }
        match ["_firmware", "_virtio"].iter().find_map(|card| name.strip_suffix(card)) {
            Some(base) => source.contains(&format!("\"{base}_{{{word}}}\"")),
            None => {
                source.contains(&format!("\"{name}\"")) || source.contains(&format!("name={name} "))
            }
        }
    }

    #[test]
    fn display_rows_name_what_the_two_programs_print() {
        for (i, row) in DISPLAY_ROWS.iter().enumerate() {
            let name = row.radix;
            assert!(printed_by(DISPLAY_SOURCE, name, "card"), "{name}");
            if let Some((linux, _)) = row.linux {
                assert!(printed_by(LINUX_DISPLAY_SOURCE, linux, "name"), "{linux}");
            }
            assert!(row.what.starts_with("Display: ") || row.what.starts_with("Input: "), "{name}");
            // Every row but the slowest motions' is held to a budget.
            assert_eq!(budget(name).is_some(), name != "input_to_reader_p99", "{name}");
            assert!(DISPLAY_ROWS[i + 1..].iter().all(|other| other.radix != name), "{name}");
            assert!(ROWS.iter().all(|row| row.radix != name), "{name}");
        }
    }

    #[test]
    fn linux_rows_are_the_time_that_passed_but_where_a_frame_is_waited_for() {
        for row in DISPLAY_ROWS {
            let Some((linux, how)) = row.linux else { continue };
            let held = matches!(linux, "drm_flip_virtio" | "drm_dirty_virtio");
            assert_eq!(how.ends_with("the thread's processor time"), held, "{linux}");
            let passed = linux.ends_with("_passed") || linux.starts_with("evdev_");
            assert_eq!(passed, !held, "{linux}");
        }
    }

    /// The counts of one group: `ipis` of them were interrupts sent.
    fn counted(group: &str, rounds: u64, ipis: u64) -> Counts {
        let events = vec![("switches".to_string(), 3 * rounds), ("ipis".to_string(), ipis)];
        Counts { group: group.into(), rounds, events }
    }

    #[test]
    fn a_motion_that_wakes_another_cpu_fails_the_gate() {
        for &(group, event, limit) in EVENT_LIMITS {
            assert!(rows().any(|row| row.radix == group), "{group}");
            assert!(EVENTS.iter().any(|(name, _)| *name == event), "{event}");
            assert!(limit > 0.0, "{group}");
        }
        // Three motions of 400 met an interrupt on their way.
        let kept = [counted("display_check", 100, 0), counted("input_to_reader", 400, 3)];
        assert_eq!(events_each(&kept, "input_to_reader", "ipis"), Some(0.0075));
        check_events(&kept).expect("under the limit");
        assert!(events_report(&kept).contains("- input to reader: 0.01 ipis (limit 0.1)"));
        // Each motion woke the reader on another CPU.
        let woke = [counted("input_to_reader", 400, 397)];
        let said = check_events(&woke).expect_err("over the limit").to_string();
        assert!(said.contains("input_to_reader (0.99 ipis an operation, limit 0.1)"), "{said}");
        // A boot that printed no counts does not pass by saying nothing.
        let said = check_events(&[]).expect_err("not counted").to_string();
        assert!(said.contains("input_to_reader (ipis not counted)"), "{said}");
        assert!(events_report(&[]).contains("ipis not counted"));
    }

    #[test]
    fn both_programs_time_the_motions_that_are_sent() {
        let count = format!("const MOTIONS: usize = {MOTIONS};");
        for source in [DISPLAY_SOURCE, LINUX_DISPLAY_SOURCE] {
            assert!(source.contains(&count));
            assert!(source.contains("input: ready for {MOTIONS} motions"));
        }
        assert_eq!(motions_wanted(), format!("input: ready for {MOTIONS} motions"));
    }

    #[test]
    fn a_display_boot_must_say_each_screens_size() {
        let said =
            "display-test: firmware shows 1280 by 800\ndisplay-test: virtio shows 1024 by 768";
        assert_eq!(display_sizes(said), Ok(()));
        let other = said.replace("1024 by 768", "1280 by 800");
        assert_eq!(
            display_sizes(&other),
            Err("nothing says that virtio shows 1024 by 768".to_string())
        );
        assert_eq!(
            said_by("a\nlinux-bench: b\nlinux-bench: c", "linux-bench: "),
            ": linux-bench: b | linux-bench: c"
        );
        assert_eq!(said_by("a", "linux-bench: "), "");
    }

    #[test]
    fn the_budget_report_has_the_display_rows_after_the_others() {
        let radix = [measurement("syscall_null", 100.0), measurement("display_check", 3.0)];
        let report = budget_report(&radix);
        let first = report.find("| System call, entry and exit only | 100 |").expect("a row");
        let display = "| Display: a change of a main plane's picture, checked only | 3 |";
        assert!(report.find(display).expect("a display row") > first, "{report}");
    }

    #[test]
    fn budgets_pass_up_to_the_budget() {
        let counts = |extra: u64| -> Vec<Measurement> {
            BUDGETS
                .iter()
                .map(|&(name, budget)| measurement(name, (budget + extra) as f64))
                .collect()
        };
        assert!(check_budgets(&counts(0)).is_ok());
        assert!(check_budgets(&counts(1)).is_err());
        let mut missing = counts(0);
        missing.pop();
        assert!(check_budgets(&missing).is_err());
    }

    #[test]
    fn kernel_release_comes_from_the_boot_header() {
        let mut image = vec![0u8; 0x1000];
        image[0x202..0x206].copy_from_slice(b"HdrS");
        image[0x20e..0x210].copy_from_slice(&0x0400u16.to_le_bytes());
        let version = b"6.17.0-1022-azure (buildd@lcy02) #22-Ubuntu SMP\0";
        image[0x600..0x600 + version.len()].copy_from_slice(version);
        assert_eq!(kernel_release(&image).as_deref(), Some("6.17.0-1022-azure"));
        image[0x202] = b'X';
        assert_eq!(kernel_release(&image), None, "not a bzImage");
    }

    #[test]
    fn modules_load_after_those_they_need() {
        let deps = "kernel/crypto/xor.ko.zst:\n\
                    kernel/fs/btrfs/btrfs.ko.zst: kernel/lib/raid6/raid6_pq.ko.zst \
                    kernel/crypto/xor.ko.zst\n\
                    kernel/lib/raid6/raid6_pq.ko.zst: kernel/crypto/xor.ko.zst\n\
                    kernel/fs/ext4/ext4.ko.zst: kernel/fs/mbcache.ko.zst\n";
        assert_eq!(
            load_order(deps, "btrfs").unwrap(),
            [
                "kernel/crypto/xor.ko.zst",
                "kernel/lib/raid6/raid6_pq.ko.zst",
                "kernel/fs/btrfs/btrfs.ko.zst"
            ]
        );
        assert_eq!(load_order(deps, "vfat"), None);
        // A loop in the listing still ends, with each module once.
        let looped = "a.ko: b.ko\nb.ko: a.ko\n";
        assert_eq!(load_order(looped, "a").unwrap(), ["a.ko", "b.ko"]);
    }

    #[test]
    fn linux_loads_each_module_it_lacks_once() {
        let dir = std::env::temp_dir().join(format!("ob-bench-modules-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut image = vec![0u8; 0x1000];
        image[0x202..0x206].copy_from_slice(b"HdrS");
        image[0x20e..0x210].copy_from_slice(&0x0400u16.to_le_bytes());
        image[0x600..0x612].copy_from_slice(b"7.0.0-48-generic \0");
        let kernel = dir.join("vmlinuz");
        std::fs::write(&kernel, &image).unwrap();
        // The SCSI CD driver and XTS are built in, as in Ubuntu's kernels;
        // Btrfs, NVMe, the SD host's, the MMC block driver, AHCI, AES's
        // instructions, dm-crypt and the virtio graphics card's and input
        // devices' are modules, which each need what loads first. NVMe's
        // lines are Ubuntu 26.04's.
        std::fs::write(
            dir.join("modules.builtin"),
            "kernel/drivers/scsi/sr_mod.ko\nkernel/crypto/xts.ko\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("modules.dep"),
            "kernel/crypto/xor.ko.zst:\n\
             kernel/fs/btrfs/btrfs.ko.zst: kernel/crypto/xor.ko.zst\n\
             kernel/crypto/hkdf.ko.zst:\n\
             kernel/drivers/nvme/common/nvme-auth.ko.zst: kernel/crypto/hkdf.ko.zst\n\
             kernel/drivers/nvme/common/nvme-keyring.ko.zst:\n\
             kernel/drivers/nvme/host/nvme-core.ko.zst: kernel/drivers/nvme/common/nvme-keyring.ko.zst \
             kernel/drivers/nvme/common/nvme-auth.ko.zst kernel/crypto/hkdf.ko.zst\n\
             kernel/drivers/nvme/host/nvme.ko.zst: kernel/drivers/nvme/host/nvme-core.ko.zst \
             kernel/drivers/nvme/common/nvme-keyring.ko.zst kernel/drivers/nvme/common/nvme-auth.ko.zst \
             kernel/crypto/hkdf.ko.zst\n\
             kernel/drivers/mmc/host/sdhci.ko.zst:\n\
             kernel/drivers/mmc/host/sdhci-pci.ko.zst: kernel/drivers/mmc/host/sdhci.ko.zst\n\
             kernel/drivers/misc/rpmb-core.ko.zst:\n\
             kernel/drivers/mmc/core/mmc_block.ko.zst: kernel/drivers/misc/rpmb-core.ko.zst\n\
             kernel/drivers/ata/libahci.ko.zst: kernel/crypto/xor.ko.zst\n\
             kernel/drivers/ata/ahci.ko.zst: kernel/drivers/ata/libahci.ko.zst\n\
             kernel/drivers/ata/ahci_platform.ko.zst: kernel/drivers/ata/libahci.ko.zst\n\
             kernel/arch/x86/crypto/aesni-intel.ko.zst:\n\
             kernel/drivers/md/dm-crypt.ko.zst:\n\
             kernel/drivers/virtio/virtio_dma_buf.ko.zst:\n\
             kernel/drivers/gpu/drm/virtio/virtio-gpu.ko.zst: \
             kernel/drivers/virtio/virtio_dma_buf.ko.zst\n\
             kernel/drivers/virtio/virtio_input.ko.zst:\n",
        )
        .unwrap();
        let loaded = linux_modules(&kernel, Some(&dir), &LINUX_MODULES);
        let all_built_in = {
            std::fs::write(
                dir.join("modules.builtin"),
                "kernel/fs/btrfs/btrfs.ko\nkernel/drivers/nvme/host/nvme.ko\n\
                 kernel/drivers/mmc/host/sdhci-pci.ko\n\
                 kernel/drivers/mmc/core/mmc_block.ko\nkernel/drivers/ata/ahci.ko\n\
                 kernel/drivers/scsi/sr_mod.ko\nkernel/crypto/xts.ko\n\
                 kernel/arch/x86/crypto/aesni-intel.ko\nkernel/drivers/md/dm-crypt.ko\n\
                 kernel/drivers/gpu/drm/virtio/virtio-gpu.ko\n\
                 kernel/drivers/virtio/virtio_input.ko\n",
            )
            .unwrap();
            linux_modules(&kernel, Some(&dir), &LINUX_MODULES)
        };
        let _ = std::fs::remove_dir_all(&dir);
        let names: Vec<String> = loaded
            .unwrap()
            .iter()
            .map(|path| path.strip_prefix(&dir).unwrap().display().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "kernel/crypto/xor.ko.zst",
                "kernel/fs/btrfs/btrfs.ko.zst",
                "kernel/drivers/nvme/common/nvme-keyring.ko.zst",
                "kernel/crypto/hkdf.ko.zst",
                "kernel/drivers/nvme/common/nvme-auth.ko.zst",
                "kernel/drivers/nvme/host/nvme-core.ko.zst",
                "kernel/drivers/nvme/host/nvme.ko.zst",
                "kernel/drivers/mmc/host/sdhci.ko.zst",
                "kernel/drivers/mmc/host/sdhci-pci.ko.zst",
                "kernel/drivers/misc/rpmb-core.ko.zst",
                "kernel/drivers/mmc/core/mmc_block.ko.zst",
                "kernel/drivers/ata/libahci.ko.zst",
                "kernel/drivers/ata/ahci.ko.zst",
                "kernel/arch/x86/crypto/aesni-intel.ko.zst",
                "kernel/drivers/md/dm-crypt.ko.zst",
                "kernel/drivers/virtio/virtio_dma_buf.ko.zst",
                "kernel/drivers/gpu/drm/virtio/virtio-gpu.ko.zst",
                "kernel/drivers/virtio/virtio_input.ko.zst",
            ]
        );
        assert!(all_built_in.unwrap().is_empty());
    }

    #[test]
    fn the_btrfs_files_are_noise_and_text() {
        let plain = noise(3, 1 << 16);
        assert_eq!(plain.len(), 1 << 16);
        assert_ne!(plain, noise(4, 1 << 16), "each file differs");
        let words = text(3, 1 << 16);
        assert_eq!(words.len(), 1 << 16);
        assert!(words.iter().all(|&b| b.is_ascii_lowercase() || b == b' ' || b == b'\n'));
    }

    #[test]
    fn the_posix_command_line_fits_the_boots_slot() {
        for accel in [Accel::Kvm, Accel::Count] {
            assert!(accel.cmdline(POSIX_CMDLINE).len() <= test::CMDLINE_SLOT);
        }
    }

    #[test]
    fn initramfs_is_newc() {
        let modules = [("00-btrfs.ko.zst".to_string(), b"(\xb5/\xfd".to_vec())];
        let archive = initramfs(b"\x7fELF", b"\x7fELF", b"\x7fELF", &modules);
        assert!(archive.starts_with(b"070701"));
        assert_eq!(archive.len() % 4, 0);
        let text = String::from_utf8_lossy(&archive);
        for name in [
            "dev\0",
            "dev/console\0",
            "init\0",
            "posix-bench\0",
            "git\0",
            "modules\0",
            "modules/00-btrfs.ko.zst\0",
            "TRAILER!!!\0",
        ] {
            assert!(text.contains(name), "{name}");
        }
        // Every header starts on a 4-byte boundary: the next magic number
        // follows "init"'s padded data.
        let init = text.find("init\0").expect("init's entry");
        let header = init - 110;
        assert_eq!(header % 4, 0);
        assert_eq!(&text[header + 54..header + 62], "00000004", "init's size");
        assert_eq!(&text[header + 14..header + 22], "000081ed", "init's mode");
    }

    #[test]
    fn context_switches_are_counted_per_switch() {
        let mut radix = vec![measurement("context_switch", 100.0), measurement("cap_info", 50.0)];
        radix[0].iterations = 200;
        let counts = parse_counts("BENCHCOUNT group=context_switch rounds=100 switches=160\n");
        per_switch(&mut radix, &counts);
        assert_eq!(radix[0].iterations, 160);
        assert!((radix[0].ns - 125.0).abs() < 1e-9);
        assert_eq!(radix[1].ns, 50.0);
    }

    #[test]
    fn escapes_json() {
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
