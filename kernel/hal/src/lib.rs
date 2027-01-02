// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hardware abstraction layer (HAL) of the Radix kernel.
//!
//! The arch-independent kernel (`kernel/radix`) reaches the hardware only
//! through the traits in this crate. Each architecture crate implements all
//! of them on one zero-sized type, which the kernel names `Arch`:
//! `radix-arch-x86_64` for real, and `radix-arch-aarch64` with stubs that
//! only have to compile. CI checks the kernel for AArch64 too, so code that
//! assumes x86-64 cannot creep into the common part (roadmap Phase 1).
//!
//! The traits follow the plan's trait set: [`PageTable`],
//! [`InterruptController`], [`Timer`] and [`CpuLocal`], plus [`Cpu`] for the
//! processor itself, [`Smp`] for starting and stopping the other CPUs,
//! [`Threads`] for kernel threads' contexts and switching between them
//! (Phase 4), [`UserMode`] for programs' address spaces, system calls and
//! faults (Phase 5), [`Devices`] for PCI configuration space, device
//! registers, DMA memory and message-signalled interrupts (Phase 7, with
//! the safe types of `radix-hw`), and [`Platform`] for machine-wide
//! services such as restarting. All methods are associated functions:
//! there is exactly one machine.
//!
//! The architecture owns the entry point. It sets up the CPU, the consoles it
//! knows about and the kernel's page tables, then calls the kernel's
//! `radix_kernel_main` with a [`BootParams`].

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod boot;
pub mod clock;
pub mod cmdline;
pub mod hyperv;
pub mod idle;
pub mod lockdown;
pub mod standstill;
pub mod topology;
pub mod user;
pub mod vmware;

use core::ops::Range;
use core::sync::atomic::AtomicUsize;

pub use boot::{
    BootModule, BootParams, Channel, Firmware, Framebuffer, MemoryKind, MemoryRegion, PixelFormat,
    Reservation,
};
pub use hyperv::{Hyperv, Synic};
pub use idle::{FirmwareState, IdleState};
pub use radix_hw::aes::Piece;
pub use radix_hw::pci::Address as PciAddress;
pub use radix_hw::{Dma, Mmio, MsiMessage, Page};
pub use user::{
    ExtendedError, Holding, MapPageError, PageEdit, Scanned, SignalFrame, SyscallRegs, UserAccess,
    UserFault, UserFaultKind, UserMode,
};
pub use vmware::Vmware;

/// Most CPUs the kernel manages. Per-CPU tables are sized by this.
pub const MAX_CPUS: usize = 256;

/// The processor running the current code.
pub trait Cpu {
    /// Architecture name, such as `x86_64`.
    const NAME: &'static str;

    /// Stops this CPU for good, with interrupts disabled.
    fn halt() -> !;

    /// Sleeps until the next interrupt arrives.
    fn wait_for_interrupt();

    /// Sleeps until an interrupt arrives, or, in a state that watches
    /// (MWAIT's), until another CPU writes to `wake`'s cache line, setting
    /// `wake`'s lowest bit: in idle state `state` of this CPU's
    /// [`Cpu::idle_states`], or its first if there is no such state. The
    /// first is the CPU's light sleep: MONITOR and MWAIT on x86-64 when it
    /// has them, so a waker need not send an interrupt, else HLT. Call
    /// with interrupts masked; it returns with them masked, after any
    /// interrupt that woke it was handled. Returns at once if `wake`'s
    /// lowest bit is already set.
    fn idle_until(wake: &AtomicUsize, state: usize);

    /// Whether the first idle state notices writes to `wake` without an
    /// interrupt (MWAIT), and its name for the boot report.
    fn idle_mode() -> (bool, &'static str);

    /// CPU `cpu`'s idle states, shallowest first; never empty. Deeper
    /// states come once the firmware has described them
    /// ([`Devices::set_idle_states`]), and do not change after.
    fn idle_states(_cpu: usize) -> &'static [IdleState] {
        core::slice::from_ref(&idle::ONLY)
    }

    /// Whether the kernel runs in a virtual machine, where halting and
    /// interprocessor interrupts are exits to the hypervisor.
    fn virtualized() -> bool;

    /// The speculative-execution flaws the architecture reports on, by
    /// the names of their files in `/kernel/devices/system/cpu/
    /// vulnerabilities`, which are Linux's (ADR 0790); none by default.
    fn cpu_flaws() -> &'static [&'static str] {
        &[]
    }

    /// Writes the line, with its newline, that the file of flaw `name`
    /// shows: whether the processor has it and how the kernel closes it,
    /// in Linux's words. Fails for a name [`Cpu::cpu_flaws`] does not
    /// give.
    fn cpu_flaw(_name: &str, _out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        Err(core::fmt::Error)
    }

    /// Whether this CPU accepts interrupts.
    fn interrupts_enabled() -> bool;

    /// Lets this CPU accept interrupts.
    fn enable_interrupts();

    /// Masks interrupts on this CPU and returns whether they were enabled.
    fn disable_interrupts() -> bool;

    /// Undoes [`Cpu::disable_interrupts`].
    fn restore_interrupts(were_enabled: bool) {
        if were_enabled {
            Self::enable_interrupts();
        }
    }

    /// The caller's frame pointer, where a backtrace starts.
    fn frame_pointer() -> usize;

    /// Walks the chain of stack frames that starts at `frame_pointer` and
    /// stores each frame's return address in `out`, innermost first.
    /// Returns how many it stored. Only memory inside the current CPU's
    /// kernel stacks is read, so a corrupt chain ends the walk instead of
    /// faulting.
    fn backtrace(frame_pointer: usize, out: &mut [usize]) -> usize;

    /// Calls `word` with each 8-byte word of the kernel stack of CPU
    /// `index` that holds `stack_pointer`, from there towards the stack's
    /// top, for at most `max` bytes. Only memory inside that CPU's kernel
    /// stacks, or its running thread's, is read. Returns false, calling
    /// nothing, when `stack_pointer` is on none of them. For crash dumps,
    /// from the panic path, once the other CPUs have stopped.
    fn read_stack(
        _index: usize,
        _stack_pointer: usize,
        _max: usize,
        _word: &mut dyn FnMut(StackWord),
    ) -> bool {
        false
    }

    /// Stops in the kernel debugger's breakpoint handler, as a breakpoint
    /// instruction placed in the code would (`int3` on x86-64).
    fn breakpoint();

    /// Writes the cache lines holding `bytes` back to memory, so that they
    /// survive a reset that discards the caches.
    fn flush_to_memory(bytes: &[u8]);

    /// Copies `src` to `dst`, which are of one length, with every byte
    /// stored once and the lowest address first: the copy for a
    /// destination mapped write-combining, such as a framebuffer, which
    /// gathers stores a cache line at a time and is slow to take one
    /// that goes back. An architecture whose plain copy suits such
    /// memory keeps this one.
    fn copy_in_order(dst: &mut [u8], src: &[u8]) {
        dst.copy_from_slice(src);
    }

    /// How many banks each CPU reports hardware errors in, through its
    /// machine-check architecture (Phase 11, ADR 0145): 0 when it has none
    /// or reporting was turned off.
    fn machine_check_banks() -> usize;

    /// Whether those banks are of AMD's scalable machine-check
    /// architecture (Zen, ADR 0204), whose errors name the block of the
    /// chip they come from.
    fn scalable_machine_checks() -> bool;

    /// Reads the errors this CPU's machine-check banks hold and clears
    /// them, calling `found` with each ([`MachineCheck`]). Runs in thread
    /// context on the CPU whose banks it reads.
    fn poll_machine_checks(found: &mut MachineCheckFound<'_>);

    /// What interrupts a CPU when its banks corrected errors (ADR 0169),
    /// for the log: Intel's CMCI or AMD's thresholds; `None` if the banks
    /// are only polled.
    fn corrected_error_interrupt() -> Option<&'static str>;

    /// Calls `handler`, in an interrupt handler with interrupts masked,
    /// when a CPU's banks say they corrected errors, for the kernel to
    /// read them soon.
    fn set_corrected_error_handler(handler: fn());

    /// Masks this CPU's interrupt for corrected errors, or unmasks it: off
    /// during a storm of them.
    fn mask_corrected_errors(masked: bool);

    /// Leaves the machine-check banks `banks` (one bit each) to the
    /// firmware, which handles their errors first (ACPI's HEST says which):
    /// the kernel's interrupts for corrected errors from them are turned
    /// off on the running CPU, and its polls skip them, on every CPU,
    /// including those started later, once any CPU has recorded the mask.
    /// Bits above the CPU's banks are ignored. Calls add to the banks
    /// already left, never give one back.
    fn leave_banks_to_firmware(banks: u32);

    /// The running CPU's control of its own speed (ADR 0202), Intel's HWP
    /// or AMD's CPPC, if CPUID says it has one.
    fn performance_driver() -> Option<radix_pstate::Driver>;

    /// Turns the running CPU's control on, if it has one, and returns its
    /// levels and the request the firmware left.
    fn start_performance() -> Option<(radix_pstate::Levels, radix_pstate::Request)>;

    /// Asks the running CPU for `request`, if it has a control.
    fn request_performance(request: radix_pstate::Request);

    /// The running CPU's APERF and MPERF counts, if it has the counters,
    /// which count at its own frequency and at the cycle counter's while
    /// it runs.
    fn performance_counts() -> Option<(u64, u64)>;

    /// The frequencies of the running CPU's `levels`, and the level its
    /// highest frequency is that of where the CPUs rank their cores
    /// (AMD's), whose highest levels are then ranks.
    fn performance_scale(levels: radix_pstate::Levels) -> Option<(radix_pstate::Scale, u8)>;

    /// Calls `found` with each of the processor's temperature sensors that
    /// its chipset reaches (ADR 0205): AMD's, which Linux's `k10temp`
    /// shows. They are looked for at the first call.
    fn chipset_temperatures(found: &mut dyn FnMut(radix_sensors::k10temp::Sensor));

    /// Reads one of them, in thousandths of a degree Celsius.
    fn read_chipset_temperature(sensor: radix_sensors::k10temp::Sensor) -> Option<i32>;

    /// What the running CPU's own temperature sensors say (ADR 0205):
    /// Intel's digital thermal sensors, which Linux's `coretemp` shows.
    fn core_temperature() -> Option<radix_sensors::coretemp::Sample>;

    /// The energy the running CPU's package has counted (ADR 0668), if it
    /// has a counter.
    fn package_energy() -> Option<radix_sensors::rapl::Reading> {
        None
    }

    /// The revision of the microcode the running CPU runs, if its maker
    /// updates it.
    fn microcode_revision() -> Option<u32> {
        None
    }

    /// What kind of core the running CPU is, on a processor whose cores
    /// differ (ADR 0740).
    fn core_kind() -> CoreKind;
}

/// What kind of core a CPU is, on a processor with cores of more than
/// one kind, as Intel's from the 12th generation Core on have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CoreKind {
    /// The processor's cores are all of one kind, or it does not say.
    #[default]
    Only,
    /// One of the processor's faster cores (Intel's performance cores).
    Performance,
    /// One of its slower, smaller cores (Intel's efficient cores).
    Efficient,
}

impl CoreKind {
    /// The kind of core an Intel CPU says it is: `hybrid` when CPUID leaf
    /// 7's EDX bit 15 says the processor has cores of more than one kind,
    /// and `core_type` the top byte of leaf 1Ah's EAX, 40h for a
    /// performance core and 20h for an efficient one (Intel's Software
    /// Developer's Manual, volume 2A, CPUID).
    pub const fn of_intel(hybrid: bool, core_type: u8) -> CoreKind {
        match (hybrid, core_type) {
            (true, 0x40) => CoreKind::Performance,
            (true, 0x20) => CoreKind::Efficient,
            _ => CoreKind::Only,
        }
    }
}

/// An error a machine-check bank held, as [`Cpu::poll_machine_checks`]
/// found it.
pub struct MachineCheck<'a> {
    /// Its bank.
    pub bank: usize,
    /// Whether the hardware corrected it.
    pub corrected: bool,
    /// How many errors it stands for: the bank's count of the corrected
    /// errors since it was read, where it keeps one (CMCI, AMD's
    /// thresholds), else 1.
    pub count: u64,
    /// For a memory controller's error, `Some` with the channel it was
    /// on, if the bank says.
    pub memory: Option<Option<u8>>,
    /// The physical address of the page whose memory it says went bad, to
    /// be retired.
    pub page: Option<u64>,
    /// What it was.
    pub what: &'a dyn core::fmt::Display,
}

/// What [`Cpu::poll_machine_checks`] calls with each error a bank held.
pub type MachineCheckFound<'a> = dyn FnMut(&MachineCheck<'_>) + 'a;

/// Data and identity of the current CPU.
pub trait CpuLocal {
    /// Index of the CPU running this code; the boot CPU is 0, and the
    /// others are numbered in the order the firmware lists them.
    fn current_cpu() -> usize;

    /// Adds one to this CPU's preemption count. While it is not zero the
    /// running thread is not preempted (spin-lock holders, RCU readers).
    /// A single instruction, so it cannot be split by a migration.
    fn preempt_disable();

    /// Takes one from this CPU's preemption count and returns what is left.
    fn preempt_enable() -> u32;

    /// This CPU's preemption count.
    fn preempt_count() -> u32;

    /// Sets this CPU's preemption count: the scheduler saves and restores
    /// it with each thread.
    fn set_preempt_count(count: u32);

    /// How many interrupt handlers this CPU is running, nested (0 in thread
    /// context).
    fn interrupt_depth() -> u32;

    /// Whether the interrupt this CPU is handling came while it ran user
    /// code: what the timer interrupt samples to split a thread's CPU time
    /// between user mode and the kernel. False outside an interrupt.
    fn interrupted_user() -> bool;

    /// The word the scheduler keeps for the thread running on this CPU (0
    /// before it has one), read in one instruction that a migration cannot
    /// split: whatever CPU the code is on, the thread running there is the
    /// code's own.
    fn running_word() -> usize;

    /// Sets this CPU's running-thread word: the scheduler does at each
    /// switch.
    fn set_running_word(word: usize);

    /// Says that this CPU rests, as its idle loop is about to halt with
    /// interrupts masked, or that it rests no longer, as the halt ends. An
    /// interrupt that comes while it rests ends the rest before its
    /// handler runs; an exception's handler (a non-maskable interrupt's, a
    /// machine check's) does not, and reads nothing that
    /// [`CpuLocal::resting`]'s callers take away.
    ///
    /// Each write that changes it is sequentially consistent and followed
    /// by a full barrier (`fence(SeqCst)`). A CPU that takes something
    /// away, passes a full barrier and then sees another rest therefore
    /// knows that whatever the other reads once its rest ends, it reads
    /// after the taking: the grace periods' argument
    /// (`sched::rcu`, ADR 0812).
    fn rest(_resting: bool) {}

    /// Whether CPU `cpu` rests ([`CpuLocal::rest`]), read sequentially
    /// consistent: it runs nothing, not even an interrupt handler. Always
    /// false where the architecture does not keep it.
    fn resting(_cpu: usize) -> bool {
        false
    }
}

/// One CPU known to the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuInfo {
    /// Index used throughout the kernel.
    pub index: usize,
    /// The interrupt controller's ID for the CPU (the APIC ID on x86-64).
    pub hardware_id: u32,
    /// Whether this is the CPU the firmware started.
    pub boot_cpu: bool,
    /// Whether the CPU is running kernel code.
    pub online: bool,
}

/// Where one CPU sits in the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CpuPlace {
    /// Its package (socket).
    pub package: u32,
    /// Its last-level cache, unique within the package: 0 where the
    /// package has one, as most do.
    pub cache: u32,
    /// Its core, unique within the package.
    pub core: u32,
    /// Its hardware thread, unique within the core.
    pub thread: u32,
    /// Its NUMA node.
    pub node: u8,
}

/// Starting and stopping the other CPUs.
pub trait Smp {
    /// Number of CPUs the firmware reports as present, online or not.
    fn cpu_count() -> usize;

    /// Information about CPU `index`.
    fn cpu_info(index: usize) -> Option<CpuInfo>;

    /// Starts every present CPU except the boot CPU. Each runs `entry` with
    /// its index once it is ready, with interrupts disabled. Returns how
    /// many CPUs came online, including the boot CPU.
    fn start_secondary_cpus(entry: fn(usize) -> !) -> usize;

    /// Asks every other online CPU to stop and waits briefly for them.
    /// Returns how many confirmed. Used on the panic path.
    fn stop_other_cpus() -> usize;

    /// Where CPU `index` was when [`Smp::stop_other_cpus`] stopped it: the
    /// interrupted instruction, then the return addresses of its callers,
    /// as many as fit in `out`. Returns how many it stored: 0 for a CPU
    /// that did not stop.
    fn stopped_trace(index: usize, out: &mut [usize]) -> usize;

    /// The stack pointer CPU `index` had when [`Smp::stop_other_cpus`]
    /// stopped it, if it stopped and the architecture keeps it.
    fn stopped_stack_pointer(_index: usize) -> Option<usize> {
        None
    }

    /// The package, core, hardware thread and NUMA node of CPU `index`.
    fn cpu_place(index: usize) -> Option<CpuPlace>;
}

/// Kinds of inter-processor interrupt the common kernel sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ipi {
    /// Does nothing but count; used to test that IPIs arrive.
    Ping,
    /// Makes the target check whether it should switch threads, on its way
    /// back from the interrupt (see [`Threads::set_preempt_handler`]); a
    /// thread it interrupts in user mode also passes the return handler
    /// ([`UserMode`]) on that way, which takes a stop or a signal sent to
    /// the thread.
    Reschedule,
}

/// The interrupt controllers.
pub trait InterruptController {
    /// Short description, such as `x2APIC`.
    fn name() -> &'static str;

    /// Sends `ipi` to CPU `cpu`.
    fn send_ipi(cpu: usize, ipi: Ipi);

    /// How many [`Ipi::Ping`] interrupts CPU `cpu` has handled.
    fn pings_received(cpu: usize) -> u64;

    /// How many interprocessor interrupts CPU `cpu` has sent, of any kind.
    fn ipis_sent(cpu: usize) -> u64;
}

/// Clocks and the periodic timer interrupt.
pub trait Timer {
    /// Nanoseconds since an arbitrary point early in boot. Monotonic and
    /// consistent across CPUs; 0 until the clock has been calibrated.
    fn now_ns() -> u64;

    /// Rate of the periodic timer interrupt on every online CPU, or 0 when
    /// it is not running.
    fn tick_hz() -> u32;

    /// Timer interrupts CPU `cpu` has taken.
    fn ticks(cpu: usize) -> u64;

    /// Waits at least `us` microseconds without sleeping.
    fn delay_us(us: u64);

    /// Registers the function the timer interrupt calls, with interrupts
    /// masked: on every periodic tick (with `true`), and when the deadline
    /// set by [`Timer::set_deadline`] has passed.
    fn set_timer_handler(handler: fn(tick: bool));

    /// Asks for a timer interrupt on this CPU at `deadline_ns` (on the
    /// [`Timer::now_ns`] clock), besides the periodic tick. A later call
    /// replaces it; `u64::MAX` cancels it. Call with interrupts masked.
    fn set_deadline(deadline_ns: u64);

    /// As [`Timer::set_deadline`], for a deadline that takes the place
    /// of an earlier one which no longer holds: a timer armed for the
    /// earlier time is written again, so that it does not interrupt, or
    /// bring the CPU out of a halt, for nothing. The default leaves the
    /// timer armed, for one whose write costs more than an interrupt
    /// that finds nothing due. Call with interrupts masked.
    fn put_off_deadline(deadline_ns: u64) {
        Self::set_deadline(deadline_ns);
    }

    /// When this CPU's timer next interrupts, on the [`Timer::now_ns`]
    /// clock: the earlier of its next tick and its deadline, or
    /// `u64::MAX` when it is not armed. With interrupts masked.
    fn next_interrupt_ns() -> u64 {
        u64::MAX
    }

    /// Pauses this CPU's periodic tick while the CPU is idle, where the
    /// timer can: until `until_ns`, when the tick comes back by itself
    /// (`u64::MAX` for never), or until [`Timer::tick_resume`]. With
    /// `at_once` the timer is written for what is left to wake the CPU,
    /// its deadline or `until_ns`; without, nothing is written, and the
    /// tick that is armed comes once more before the pause holds. The
    /// deadline of [`Timer::set_deadline`] interrupts as ever. With
    /// interrupts masked.
    fn tick_pause(_until_ns: u64, _at_once: bool) {}

    /// Ends [`Timer::tick_pause`] on this CPU, as it leaves idle: its next
    /// tick comes within a tick's length. Returns whether the tick had
    /// stopped, so that what the CPU counts from tick to tick starts
    /// again from now. With interrupts masked.
    fn tick_resume() -> bool {
        false
    }

    /// How many times CPU `cpu` wrote its timer hardware to arm it. Under
    /// a hypervisor each write is usually a VM exit, so the benchmarks
    /// report it.
    fn timer_writes(cpu: usize) -> u64;

    /// How the timer is programmed, for the boot report.
    fn timer_mode() -> &'static str;

    /// The time of day: nanoseconds since 1970-01-01 00:00:00 UTC, read
    /// from the machine's real-time clock at boot (which is taken to keep
    /// UTC) and advanced with [`Timer::now_ns`], as set and slewed since
    /// ([`clock::WallClock`]); `None` while the kernel knows none: the
    /// machine has no clock it can read, and nothing has set it.
    fn wall_clock_ns() -> Option<u64>;

    /// [`Timer::wall_clock_ns`] for the panic path: `None` rather than
    /// waiting for a change that a stopped CPU left half made.
    fn wall_clock_ns_without_waiting() -> Option<u64> {
        None
    }

    /// Sets the time of day to `ns` since 1970 (UTC) at once, ending any
    /// slew.
    fn set_wall_clock_ns(ns: u64);

    /// Slews the time of day by `delta_ns` ([`clock::WallClock::slew`]),
    /// in place of any slew under way: returns what was left of that one,
    /// or `None` while the time of day is not known.
    fn slew_wall_clock(delta_ns: i64) -> Option<i64>;

    /// The slew still to come, in nanoseconds.
    fn wall_clock_slew_ns() -> i64;

    /// The physical address of the clock page ([`clock::ClockPage`]),
    /// which programs map read-only and read both clocks from, once it
    /// names the counter the monotonic clock runs on: `None` where
    /// programs have no vDSO to read it with.
    fn clock_page() -> Option<u64> {
        None
    }

    /// How long [`Timer::now_ns`] has stood still since boot, while the
    /// machine slept ([`Standstill`]): what CLOCK_BOOTTIME reads more.
    fn stood_ns() -> u64 {
        0
    }

    /// The real-time clock read now: seconds since 1970, if the machine
    /// has one the kernel reaches and it holds a valid date.
    fn rtc_seconds() -> Option<u64>;

    /// Writes `seconds` since 1970 into the real-time clock, as UTC;
    /// false if the machine has none the kernel reaches.
    fn write_rtc(seconds: u64) -> bool;
}

/// Stopping the kernel's clock while every CPU rests, for a machine that
/// sleeps (ADR 1181), in the rounds [`standstill`] describes. The defaults
/// are for an architecture whose clock cannot stop.
pub trait Standstill {
    /// Whether the clock can stop.
    fn can_stand_still() -> bool {
        false
    }

    /// Begins a round that the calling CPU leads, and returns its number,
    /// never 0. The time it takes to gather is up after `gather_ns`, and
    /// once the clock stands, after at most `most_ns` it runs again
    /// (`u64::MAX`: only an interrupt starts it). For one thread alone,
    /// which has seen the round before end.
    fn ask_standstill(_gather_ns: u64, _most_ns: u64) -> u32 {
        0
    }

    /// Ends the round `round` if it still gathers: the clock runs when
    /// this returns. For the thread that asked for it.
    fn give_up_standstill(_round: u32) {}

    /// Whether a round gathers, which a CPU about to halt may join.
    fn standstill_gathers() -> bool {
        false
    }

    /// Whether this CPU leads the round under way. The leader's tick must
    /// go on while a round gathers, as it sees by it when the time is up.
    fn leads_standstill() -> bool {
        false
    }

    /// Joins the round that gathers, unless this CPU's timer has something
    /// due before the round's time to gather is up; with `anyway` whatever
    /// is due. The leader joins last and stops the clock, or gives the
    /// round up once its time is up. Returns whether this CPU joined: it
    /// must then rest at once, and the end of its rest
    /// ([`CpuLocal::rest`]) takes it out of the round. With interrupts
    /// masked.
    fn join_standstill(_anyway: bool) -> bool {
        false
    }

    /// Whether the round `round` is over, and the clock runs.
    fn is_standstill_over(_round: u32) -> bool {
        true
    }
}

/// One PCI segment's configuration space, as the firmware describes it
/// (the ACPI MCFG table on x86-64).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciSegment {
    /// Physical address of the segment's ECAM window, where bus 0 would
    /// start.
    pub base: u64,
    /// The segment group number.
    pub segment: u16,
    /// The first bus the window decodes.
    pub first_bus: u8,
    /// The last bus the window decodes.
    pub last_bus: u8,
}

/// A hardware watchdog the kernel drives (Phase 11), as
/// [`Devices::find_watchdog`] finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watchdog {
    /// What it is, for the log and `/kernel/class/watchdog`.
    pub name: &'static str,
    /// The shortest timeout it takes, in seconds.
    pub min_seconds: u32,
    /// The longest timeout it takes, in seconds.
    pub max_seconds: u32,
    /// Whether it restarted the machine: the boot before this one ended
    /// with it running out.
    pub restarted: bool,
}

/// The serial port the firmware sends its console to
/// ([`Devices::firmware_console`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirmwareConsole {
    /// Its first I/O port: 0x2F8 for COM2.
    pub base: u16,
    /// Its speed in baud: 9600, 19200, 57600 or 115200, or `None` when
    /// the firmware leaves it as it was.
    pub rate: Option<u32>,
}

/// How long the firmware and the boot loader took before the kernel ran
/// ([`Devices::firmware_boot_times`], ADR 0474), in nanoseconds, each
/// where the firmware took the times it needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FirmwareBootTimes {
    /// From the firmware's start to its starting the boot loader.
    pub firmware_ns: Option<u64>,
    /// From the boot loader's start to the end of the firmware's boot
    /// services, when the kernel runs alone.
    pub loader_ns: Option<u64>,
}

/// The firmware's SMBIOS tables (Phase 11e, ADR 0231), as
/// [`Platform::smbios`] finds them, where the firmware keeps them.
#[derive(Clone, Copy, Debug)]
pub struct Smbios {
    /// The entry point, `_SM3_` or `_SM_`, as long as it says it is.
    pub entry: &'static [u8],
    /// The structures, up to and with the one that ends them.
    pub table: &'static [u8],
}

/// Why a call to the firmware's variable services failed (Phase 14, ADR
/// 0313): the UEFI status it gave, or why the kernel did not call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableError {
    /// The machine has no runtime services the kernel can call: it
    /// started under BIOS, the boot loader passed no UEFI memory map, or
    /// the firmware does not offer the service.
    NotSupported,
    /// No such variable, or no variable after the one named.
    NotFound,
    /// The buffer was too short: the variable, or the next name, needs
    /// this many bytes (or UCS-2 characters, for a name). Nothing was
    /// copied.
    TooSmall(usize),
    /// The firmware refused the arguments: an attribute it does not take,
    /// or a name or a value it finds malformed.
    InvalidParameter,
    /// The variable cannot be written now: one only the firmware sets,
    /// or one read-only once its boot services ended.
    WriteProtected,
    /// The firmware has no room left for the variable.
    NoSpace,
    /// The firmware could not reach its storage.
    Device,
    /// The firmware refused a write its Secure Boot rules do not allow.
    SecurityViolation,
    /// The firmware faulted in an earlier call, so the kernel calls it no
    /// more until the machine restarts.
    Faulted,
    /// Any other UEFI status.
    Other(u64),
}

/// How much room the firmware has for variables of some attributes, as
/// `QueryVariableInfo` says (Phase 14, ADR 0313).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VariableSpace {
    /// Bytes of storage for such variables.
    pub total: u64,
    /// Bytes of it still free.
    pub remaining: u64,
    /// The longest such variable the firmware takes, name and all.
    pub largest: u64,
}

/// One transaction on the SMBus (Phase 11e, ADR 0232), by the names of
/// the SMBus specification's protocols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmbusTransfer {
    /// Send Byte: one byte, with no command code.
    SendByte(u8),
    /// Receive Byte: one byte, with no command code.
    ReceiveByte,
    /// Read Byte: the byte at a command code.
    ReadByte(u8),
    /// Read Word: the word at a command code, low byte first.
    ReadWord(u8),
    /// Write Byte: a byte, at a command code.
    WriteByte(u8, u8),
}

/// Why an SMBus transaction failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmbusError {
    /// There is no controller, or the firmware's AML has taken it.
    NoController,
    /// No device acknowledged the address.
    NoDevice,
    /// The controller was busy, or another master took the bus.
    Busy,
    /// The controller said it failed, or it did not finish in time.
    Failed,
}

impl core::fmt::Display for SmbusError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            SmbusError::NoController => "the controller is not the kernel's",
            SmbusError::NoDevice => "no device answered",
            SmbusError::Busy => "the bus is busy",
            SmbusError::Failed => "the transaction failed",
        })
    }
}

/// Devices: what drivers need from the machine (Phase 7).
///
/// Drivers never see raw pointers: device registers come as
/// [`radix_hw::Mmio`] windows and DMA memory as [`radix_hw::Dma`], whose
/// accesses are checked; only the architecture creates them. Interrupts
/// are message-signalled (MSI or MSI-X), so no firmware routing table is
/// needed (ADR 0052).
pub trait Devices {
    /// Calls `found` with each PCI segment the firmware describes.
    fn pci_segments(found: &mut dyn FnMut(PciSegment));

    /// The whole firmware table with `signature` (`HEST`, `BERT`, `EINJ`,
    /// `MCFG`, `TPM2` or `TCPA`, as ACPI names them), header included, if the firmware
    /// has one whose length and checksum are right. The tables are mapped
    /// for the rest of the kernel's life. `None` for any other signature,
    /// and on machines without ACPI.
    fn firmware_table(signature: &[u8; 4]) -> Option<&'static [u8]>;

    /// The ACPI processor ID or `_UID` the firmware's interrupt controller
    /// table gives CPU `cpu`, by which its processor object in the
    /// namespace is found.
    fn acpi_processor_id(_cpu: usize) -> Option<u32> {
        None
    }

    /// Gives the running CPU the idle states its firmware describes,
    /// shallowest first, and returns how many of them it now uses beyond
    /// its first state: those the architecture can enter and that keep
    /// time and timers going. Only the first call on a CPU counts. Run on
    /// each CPU, from a thread.
    fn set_idle_states(_states: &[FirmwareState]) -> usize {
        0
    }

    /// Gives the running CPU the P-states its firmware describes, fastest
    /// first, of which the first `limit` are off limits, and returns how
    /// many it now uses: none if it controls its own speed, or has no
    /// register that chooses them (ADR 0796). Only the first call on a CPU
    /// counts. Run on each CPU, from a thread, before the speed control
    /// starts.
    fn set_performance_states(_states: &[radix_pstate::firmware::State], _limit: usize) -> usize {
        0
    }

    /// Maps `len` bytes of device registers from physical address `phys`,
    /// uncached, for the rest of the kernel's life. `None` when the
    /// mapping window or memory for page tables runs out.
    fn map_device(phys: u64, len: usize) -> Option<radix_hw::Mmio>;

    /// Whether a device answers on the PCI bus whose configuration space
    /// is the [`radix_hw::pci::BUS_SIZE`] bytes at physical address
    /// `phys` ([`radix_hw::pci::bus_answers`]). The bus is mapped only
    /// while it is looked at, so asking about every bus of a segment
    /// leaves no lasting mapping behind. False when it cannot be mapped.
    fn pci_bus_answers(phys: u64) -> bool;

    /// The NUMA node of ACPI proximity domain `domain`: its place among
    /// the domains the SRAT names, which is how the memory manager
    /// numbers nodes. `None` when the SRAT does not name `domain`, or the
    /// machine has no SRAT.
    fn numa_node_of_domain(domain: u32) -> Option<u8>;

    /// Allocates `pages` pages of zeroed, physically contiguous memory for
    /// the PCI function `source` to read and write, below 4 GiB if
    /// `below_4g`. Behind an IOMMU, `source` reaches it, at its physical
    /// address, until it is given back, when the [`radix_hw::Dma`] is
    /// dropped (ADR 0164).
    fn alloc_dma(source: PciAddress, pages: usize, below_4g: bool) -> Option<radix_hw::Dma>;

    /// Gives the PCI function `source` a domain of its own behind an
    /// IOMMU that translates its DMA and remaps its interrupts, which no
    /// other function shares from then on, so that a program may drive
    /// it (ADR 0198): it reaches only the memory mapped for it, and raises
    /// only the interrupts given to it. False, changing nothing, when no
    /// IOMMU translates it or remaps its interrupts, or another function's
    /// requests carry the same ID.
    fn isolate(source: PciAddress) -> bool;

    /// Lets the PCI function `source` reach the pages of `frames`
    /// (physical address, length) at their physical addresses, for one
    /// request, until [`Devices::unmap_dma`] takes them back: behind an
    /// IOMMU a device reaches only its DMA memory and what is mapped for
    /// it. A page mapped twice stays until it is unmapped twice. Returns
    /// false, mapping nothing, when memory for the IOMMU's tables runs out
    /// or a page is past what they reach. Without an IOMMU it does nothing.
    fn map_dma(source: PciAddress, frames: &[(u64, u32)]) -> bool;

    /// Takes back what [`Devices::map_dma`] gave `source` for `frames`,
    /// once the device is done with them: when it returns, the device can
    /// no longer reach them.
    fn unmap_dma(source: PciAddress, frames: &[(u64, u32)]);

    /// Allocates a zeroed page of ordinary RAM for the page cache, which
    /// disks read into and write from by DMA. It may sleep, and never takes
    /// the frame allocator's reserves; `None` when memory runs out even
    /// after reclaim. It is given back when the
    /// [`radix_hw::Page`] is dropped.
    fn alloc_cache_page() -> Option<radix_hw::Page>;

    /// As [`Devices::alloc_cache_page`], with whatever the page held and
    /// only if one is free right now above the reserves: nothing is given
    /// back, swapped out or ended for it. For what writes back.
    fn alloc_spare_page() -> Option<radix_hw::Page>;

    /// A buffer that ISA DMA reaches, kept at boot: below 16 MiB, within
    /// one 64 KiB line, and RAM that nothing else uses, for the floppy
    /// disk controller (ADR 0435). Its physical address and length;
    /// `None` on a machine without ISA DMA, or with no room for one.
    fn isa_dma_buffer() -> Option<(u64, usize)> {
        None
    }

    /// Allocates an interrupt vector whose interrupts call `handler(arg)`,
    /// with interrupts masked, on the CPU they arrive at, for the PCI
    /// function `source` to raise. Returns the vector's number and the
    /// message `source` writes to raise it. Behind an IOMMU that remaps
    /// interrupts only `source` can raise it (ADR 0166). `None` when no
    /// vector is free, or the IOMMU could not give it an entry.
    fn allocate_interrupt(
        source: PciAddress,
        handler: fn(usize),
        arg: usize,
    ) -> Option<(u32, radix_hw::MsiMessage)>;

    /// As [`Devices::allocate_interrupt`], with the interrupts sent to CPU
    /// `cpu` rather than the boot CPU: for a device with a queue for each
    /// CPU. A CPU the message cannot name gets the boot CPU's.
    fn allocate_interrupt_at(
        source: PciAddress,
        cpu: usize,
        handler: fn(usize),
        arg: usize,
    ) -> Option<(u32, radix_hw::MsiMessage)>;

    /// Frees a vector from [`Devices::allocate_interrupt`]; the device
    /// must no longer send its message. Behind an IOMMU that remaps
    /// interrupts, it can no longer raise it when this returns.
    fn free_interrupt(vector: u32);

    /// How many interrupts vector `vector` has delivered.
    fn interrupt_count(vector: u32) -> u64;

    /// Routes global system interrupt `gsi`, as a device's ACPI
    /// resources name it, to `handler(arg)` on the boot CPU, with
    /// interrupts masked: level-triggered or edge-triggered, active low or
    /// high, as they say (ADR 0233). Returns its vector, or `None` if no
    /// interrupt controller has it, it is routed already, or no vector is
    /// free. A level-triggered interrupt's handler must quiet its device
    /// before it returns.
    fn route_interrupt(
        gsi: u32,
        level: bool,
        active_low: bool,
        handler: fn(usize),
        arg: usize,
    ) -> Option<u32>;

    /// Masks or unmasks global system interrupt `gsi`, routed by
    /// [`Devices::route_interrupt`], keeping its route. A level-triggered
    /// interrupt whose device only a thread can quiet is masked by its
    /// handler, and unmasked once the thread has quieted the device.
    fn mask_interrupt(gsi: u32, masked: bool);

    /// Routes ISA interrupt `irq` to `handler(arg)` on the boot CPU, with
    /// interrupts masked, through the firmware's overrides of ISA's own
    /// edge-triggered, active-high interrupts: on a PC, COM2 and COM4's
    /// interrupt 3 (ADR 0480). Returns its vector and the global system
    /// interrupt it arrives at, or `None` if the machine has no ISA
    /// interrupts, the input has a handler already, or no vector is free.
    /// An edge-triggered handler must leave no device that shares the
    /// input with an interrupt pending, or it sends no more.
    fn route_isa_interrupt(irq: u8, handler: fn(usize), arg: usize) -> Option<(u32, u32)> {
        let _ = (irq, handler, arg);
        None
    }

    /// Starts the machine's built-in keyboard, if it has one: on a PC the
    /// PS/2 keyboard behind the i8042 controller (Phase 9). `byte` is
    /// called, in an interrupt handler with interrupts masked, with each
    /// byte the keyboard sends. Returns what the keyboard is, for the log,
    /// or `None` if the machine has none.
    fn start_keyboard(byte: fn(u8)) -> Option<&'static str>;

    /// Sends `byte` to the built-in keyboard: a command, or a command's
    /// argument, which the keyboard answers through the `byte` function of
    /// [`Devices::start_keyboard`]. Returns false if the controller did
    /// not take it in time.
    fn keyboard_send(byte: u8) -> bool;

    /// Turns on the port of the machine's built-in pointing device, if it
    /// has one: on a PC the PS/2 controller's second port and its
    /// interrupt (ADR 1133). `byte` is called, in an interrupt handler
    /// with interrupts masked, with each byte the device sends. Returns
    /// what the port is, for the log, or `None` if there is none or it
    /// would not turn on.
    fn start_mouse_port(byte: fn(u8)) -> Option<&'static str> {
        let _ = byte;
        None
    }

    /// Sends `byte` to the device on the port [`Devices::start_mouse_port`]
    /// turned on: a command, or a command's argument, which the device
    /// answers through that `byte` function. Returns false if the
    /// controller did not take it in time.
    fn mouse_send(byte: u8) -> bool {
        let _ = byte;
        false
    }

    /// Makes the machine's own serial port the line of a terminal, if it
    /// has one: on a PC, COM1, which the kernel log and `kdb` already use
    /// unless `serial-log=` leaves it out (ADRs 0318 and 0480). `byte` is
    /// called, in an interrupt handler with interrupts masked, with each
    /// byte the port receives once [`Devices::serial_line_open`] has
    /// turned its interrupt on. Returns
    /// what the port is, for the log, or `None` if the machine has none
    /// or its interrupt could not be routed.
    fn start_serial_line(byte: fn(u8)) -> Option<&'static str>;

    /// The serial line's terminal was opened (`open`), or closed for the
    /// last time. While it is open the port takes typing by interrupt and
    /// the kernel log stays off the line, which a program draws on, until
    /// [`Devices::serial_line_log_always`]; `kdb` and a panic report still
    /// go out on it.
    fn serial_line_open(open: bool);

    /// Sends the kernel log on the serial line from now on even while its
    /// terminal is open, for good: the machine is shutting down, and a
    /// console there shows it to its end (ADR 0932).
    fn serial_line_log_always();

    /// Hands the serial line as much of `bytes` as its transmitter takes
    /// now, without waiting. Returns how many it took.
    fn serial_line_send(bytes: &[u8]) -> usize;

    /// Sets the serial line's speed and character format: on a PC, the
    /// divisor of a 16550's 115200-baud clock and its line control
    /// register (`radix_uart::line_registers`).
    fn serial_line_set(divisor: u16, control: u8);

    /// The serial port the firmware sends its own console to, when it is
    /// a 16550 at an I/O port, as the kernel drives: on a PC, the one
    /// ACPI's SPCR names (ADR 0481). It may be asked before
    /// [`Platform::init`], which reads the firmware's tables then.
    fn firmware_console() -> Option<FirmwareConsole> {
        None
    }

    /// How long the firmware and the boot loader took before the kernel
    /// ran: on a PC, from ACPI's FPDT (ADR 0474). Asked after
    /// [`Platform::init`].
    fn firmware_boot_times() -> Option<FirmwareBootTimes> {
        None
    }

    /// Hears the machine's power button, if the kernel can: on a PC the
    /// ACPI button that is a fixed feature, through the System Control
    /// Interrupt (Phase 11). `pressed` is called, in an interrupt handler
    /// with interrupts masked, each time it is pressed. Returns what the
    /// button is, for the log, or `None`, leaving the button to the
    /// firmware, if the kernel cannot hear it.
    fn start_power_button(pressed: fn()) -> Option<&'static str>;

    /// Finds the machine's hardware watchdog, if it has one the kernel
    /// drives: on a PC, QEMU's i6300esb, or the TCO timer of an Intel
    /// ICH9 or ICH10 chipset (Phase 11). It is left stopped. Called once,
    /// after the PCI scan; `None` if there is none.
    fn find_watchdog() -> Option<Watchdog>;

    /// Starts the watchdog [`Devices::find_watchdog`] found, or changes its
    /// timeout, so that it restarts the machine unless petted within
    /// `seconds`, clamped to the timeouts it takes. Its count starts again
    /// from now. Returns the timeout set. The caller serializes the
    /// watchdog's methods.
    fn watchdog_start(seconds: u32) -> u32;

    /// Pets the running watchdog: its count starts again.
    fn watchdog_pet();

    /// Stops the watchdog.
    fn watchdog_stop();

    /// Finds the chipset's SMBus host controller, Intel's or that of AMD's
    /// FCH (Phase 11e, ADR 0206), and logs it and the memory modules'
    /// EEPROMs that answer on it. Called once, after the PCI scan; the PCI
    /// function it is, if there is one. `wait` waits so many microseconds
    /// between polls of the controller, asleep where the caller may sleep
    /// (ADR 0232).
    fn find_smbus(wait: fn(u64)) -> Option<PciAddress>;

    /// Runs one transaction on the controller [`Devices::find_smbus`]
    /// found, with the device at 7-bit `address`: what it read (a byte in
    /// the low 8 bits), 0 for a write. Callers may sleep: one transaction
    /// waits for another.
    fn smbus_transfer(address: u8, transfer: SmbusTransfer) -> Result<u16, SmbusError>;

    /// Writes the name of the controller [`Devices::find_smbus`] found, as
    /// Linux names its adapter; fails if there is none.
    fn smbus_name(out: &mut dyn core::fmt::Write) -> core::fmt::Result;

    /// Writes what became of the CPU microcode the boot loader handed the
    /// kernel, as `/kernel/firmware/microcode` shows it (ADR 0468); fails
    /// if it handed none.
    fn microcode_report(out: &mut dyn core::fmt::Write) -> core::fmt::Result;

    /// Reads I/O port `port` of the Chromium EC's host interface (Phase
    /// 11e, ADR 0207): its data and command ports (0x200 and 0x204), its
    /// packet (0x800 to 0x8ff) and its memory map (255 bytes from 0x900 or
    /// 0xe00). All ones for any other port, and where there are no I/O
    /// ports.
    fn ec_read(port: u16) -> u8;

    /// Writes the EC's command port or packet; does nothing for any other
    /// port.
    fn ec_write(port: u16, value: u8);

    /// Reads `size` bytes (1, 2 or 4) from I/O port `port` (Phase 11g,
    /// ADR 0243): only within the I/O BAR of a PCI function the caller
    /// drives, as a UHCI controller's registers are, or the fixed ports of
    /// a legacy device it drives, as COM2's are. All ones where there are
    /// no I/O ports.
    fn device_port_read(port: u16, size: u8) -> u32;

    /// Writes `size` bytes of `value` to I/O port `port`, within the I/O
    /// BAR of a PCI function the caller drives; does nothing where there
    /// are no I/O ports.
    fn device_port_write(port: u16, size: u8, value: u32);
}

/// What the interpreter of the firmware's AML needs from the machine
/// (Phase 11c, ADR 0200): on a PC, where the ACPI tables start, physical
/// memory, I/O ports and the System Control Interrupt.
///
/// AML reaches whatever the firmware's code names, so these do what they
/// are asked without knowing why. Only the interpreter calls them, for
/// the firmware's AML, which the kernel trusts as it trusts the firmware.
pub trait Aml {
    /// The physical address of the ACPI RSDP, or of a copy of it that
    /// stays in RAM; `None` on a machine without ACPI.
    fn acpi_rsdp() -> Option<u64>;

    /// Whether the firmware says that the machine, left idle, uses no more
    /// power than it would asleep in S3 (the FADT's
    /// LOW_POWER_S0_IDLE_CAPABLE).
    fn idles_in_s0() -> bool {
        false
    }

    /// Whether the firmware wants the power states of the PCI Express links
    /// left as it set them (the FADT's PCIe ASPM Controls).
    fn keeps_pcie_links() -> bool {
        false
    }

    /// Maps `len` bytes of physical memory from `phys`, readable and
    /// writable, until [`Aml::unmap_firmware`]: RAM as RAM, anything
    /// else uncached, as it may be device registers. Returns the address
    /// of `phys`; `None` when the mapping window or memory for page tables
    /// runs out, or for more than 256 MiB of what is not RAM.
    fn map_firmware(phys: u64, len: usize) -> Option<usize>;

    /// Undoes the [`Aml::map_firmware`] that returned `virt` for `len`
    /// bytes. Panics if nothing is mapped there.
    fn unmap_firmware(virt: usize, len: usize);

    /// Has the kernel's random number generator watch the 16 bytes at
    /// physical address `phys`, which the host of a virtual machine writes
    /// anew each time it takes the machine up from a snapshot (the VM
    /// Generation ID). The address is the firmware's, so it is checked
    /// against the memory map first. Once only; says what is wrong
    /// otherwise.
    fn watch_generation_id(_phys: u64) -> Result<(), &'static str> {
        Err("this port of the kernel cannot watch it")
    }

    /// Reads `width` bytes (1, 2 or 4) from I/O port `port`.
    fn read_port(port: u16, width: u8) -> u32;

    /// Writes `width` bytes (1, 2 or 4) of `value` to I/O port `port`.
    fn write_port(port: u16, width: u8, value: u32);

    /// Routes the firmware's interrupt `irq` (on a PC, the FADT's SCI, an
    /// ISA interrupt) so that each one calls `handler`, in an interrupt
    /// handler with interrupts masked, on the boot CPU: level-triggered and
    /// active low unless the firmware's tables say otherwise. Once only;
    /// returns false if it cannot, or did before.
    fn start_firmware_interrupt(irq: u32, handler: fn()) -> bool;

    /// Stops the interrupt [`Aml::start_firmware_interrupt`] routed.
    fn stop_firmware_interrupt();
}

/// Kernel threads: their saved contexts and switching between them.
///
/// A context is what a thread leaves behind while another runs on its CPU:
/// its stack, its saved registers and its extended state (the FPU and
/// vector registers, saved eagerly on every switch). The scheduler decides
/// what runs; this trait only switches, so it knows nothing of run queues.
pub trait Threads {
    /// A saved execution context. Dropping one frees its stack, unless it
    /// is running on a CPU, in which case the memory is leaked and a
    /// warning logged.
    type Context: Send + Sync;

    /// Makes a context of the code this CPU runs now, on the stack it runs
    /// on (the boot thread, or a CPU's start-up code that becomes its idle
    /// thread). Its stack is not freed when the context is dropped.
    fn adopt_current() -> Option<Self::Context>;

    /// A new context that, when first switched to, runs `entry(arg)` on a
    /// fresh stack of `stack_pages` pages with an unmapped guard page
    /// below. `entry` starts with interrupts masked and a preemption count
    /// of 1, as if it had just returned from [`Threads::switch`]. `None`
    /// when memory runs out.
    fn new_context(entry: fn(usize) -> !, arg: usize, stack_pages: usize) -> Option<Self::Context>;

    /// Saves the running context `from` and continues `to`, waiting first
    /// if another CPU is still switching away from `to`. Returns when some
    /// CPU switches back to `from`. Call with interrupts masked; panics if
    /// `from` is not the context running on this CPU.
    fn switch(from: &Self::Context, to: &Self::Context);

    /// Whether `context` is on a CPU: from the switch to it until the
    /// switch away from it has saved everything.
    fn is_running(context: &Self::Context) -> bool;

    /// The stack of `context`.
    fn stack(context: &Self::Context) -> Range<usize>;

    /// Walks the stack of `context`, which another thread asks about, from
    /// where it switched away, as [`Cpu::backtrace`] does the running
    /// code's. Returns how many return addresses it stored in `out`, none
    /// for a context on a CPU. Of one that a CPU takes up meanwhile some
    /// may be wrong, but only its own stack is read.
    fn context_backtrace(_context: &Self::Context, _out: &mut [usize]) -> usize {
        0
    }

    /// Registers the function called on the way out of an interrupt that
    /// came in from thread context with interrupts on and a preemption
    /// count of 0, with interrupts masked: the scheduler switches threads
    /// there if it must.
    fn set_preempt_handler(handler: fn());

    /// Describes how extended state is saved, for the boot report.
    fn extended_state() -> &'static str;

    /// Fills the vector registers with a pattern made from `seed`, for the
    /// self-test that checks every switch keeps them.
    fn self_test_fill_vectors(seed: u64);

    /// Whether the vector registers still hold the pattern made from
    /// `seed`.
    fn self_test_vectors_hold(seed: u64) -> bool;
}

/// The kernel's page tables.
pub trait PageTable {
    /// The physical address that kernel virtual address `virt` maps to, or
    /// `None` if it is not mapped.
    fn translate(virt: usize) -> Option<u64>;

    /// Copies kernel memory from `virt` into `buf`, for the debugger.
    /// Returns `false`, copying nothing, unless every byte is mapped and
    /// backed by RAM; device memory is never read, because reads can have
    /// side effects.
    fn read(virt: usize, buf: &mut [u8]) -> bool;

    /// How far KASLR moved the kernel image from the address it was linked
    /// at (0 when it did not). Symbol tables hold link addresses.
    fn kernel_slide() -> u64;

    /// Describes the address-space layout and the memory protections in
    /// use, one line per call of `line`, for the boot report.
    fn describe(line: &mut dyn FnMut(core::fmt::Arguments<'_>));

    /// Maps `pages` pages of fresh zeroed memory, writable, at a free place
    /// in the kernel's address space with an unmapped guard page below,
    /// and returns the address of the first. Returns `None` when memory or
    /// address space runs out.
    fn map_area(pages: usize) -> Option<usize>;

    /// Unmaps an area from [`PageTable::map_area`], removes it from every
    /// CPU's TLB and frees its memory.
    fn unmap_area(virt: usize, pages: usize);

    /// Checks that TLB shootdowns reach every CPU and that switching
    /// address spaces never uses stale TLB entries. `on_others` runs a
    /// function on every other online CPU and returns once all have run
    /// it. Returns what went wrong, if anything.
    fn self_test_tlb(on_others: &dyn Fn(fn())) -> Result<(), &'static str>;

    /// What the TLB shootdowns CPU `cpu` made cost it, for the
    /// benchmarks.
    fn shootdowns(cpu: usize) -> Shootdowns;
}

/// What a CPU's TLB shootdowns cost it, counted since boot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shootdowns {
    /// Nanoseconds spent waiting for other CPUs' answers.
    pub wait_ns: u64,
    /// Other CPUs left to the hypervisor to flush, because the host had
    /// stopped them, instead of being interrupted or waited for.
    pub left: u64,
}

/// A deliberate fault for a self-test of the fault path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultTest {
    /// Write to an address that is never mapped.
    Unmapped,
    /// Run code in a user page, which SMEP forbids the kernel.
    UserCode,
    /// Read a user page, which SMAP forbids the kernel.
    UserData,
}

/// Register state saved when an exception or breakpoint interrupted the
/// kernel.
#[derive(Clone, Copy, Debug)]
pub struct Fault {
    /// Address of the instruction that faulted, or that follows a
    /// breakpoint.
    pub pc: usize,
    /// Frame pointer at that point, where its backtrace starts.
    pub frame_pointer: usize,
    /// Stack pointer at that point.
    pub stack_pointer: usize,
    /// Every register worth showing, as (name, value) pairs.
    pub registers: [(&'static str, u64); 24],
    /// How many entries of `registers` are used.
    pub register_count: usize,
}

impl Fault {
    /// The used part of [`Fault::registers`].
    pub fn registers(&self) -> &[(&'static str, u64)] {
        &self.registers[..self.register_count.min(self.registers.len())]
    }
}

/// One 8-byte word of a kernel stack, as [`Cpu::read_stack`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackWord {
    /// Where it is.
    pub address: usize,
    /// What it holds.
    pub value: usize,
    /// Whether `value` is an address in the kernel's code, such as a
    /// return address.
    pub code: bool,
}

/// Machine-wide services.
pub trait Platform {
    /// Discovers the machine's firmware tables, interrupt controllers and
    /// timers, and starts the periodic timer on the boot CPU. Called once,
    /// on the boot CPU, before [`Smp::start_secondary_cpus`].
    fn init(params: &BootParams);

    /// The fault this CPU is panicking for, if the panic came from an
    /// exception handler.
    fn current_fault() -> Option<Fault>;

    /// Registers the function a breakpoint instruction calls. Without one,
    /// breakpoints are logged and skipped.
    fn set_breakpoint_handler(handler: fn(&Fault));

    /// Registers the function a non-maskable interrupt calls, in the NMI
    /// handler, unless the panic path is stopping the CPUs: it takes no
    /// lock, allocates nothing, and returns whether the NMI was one it
    /// expected (the firmware's error reports, ADR 0662). Without one, or
    /// when it returns false, the NMI is only traced. Once only; a
    /// platform without NMIs ignores it.
    fn set_nmi_handler(handler: fn() -> bool) {
        let _ = handler;
    }

    /// Registers the function that hears of an NMI nothing expected, which
    /// a server's NMI button and a hypervisor's `nmi` command send every
    /// CPU. Each CPU it came to calls the function in an ordinary interrupt,
    /// as soon as it takes interrupts again. Once only; a platform without
    /// NMIs ignores it.
    fn set_unexpected_nmi_handler(handler: fn()) {
        let _ = handler;
    }

    /// Restarts the machine without powering it off, so RAM keeps its
    /// contents where the hardware allows.
    fn reset() -> !;

    /// Cuts the power: ACPI's soft-off state, S5, on a PC (Phase 9). The
    /// caller has put everything on disk first. Returns only if the
    /// machine cannot be powered off, and then the caller halts or
    /// restarts it.
    fn power_off();

    /// A byte typed on the debug console (the serial port), if any.
    fn console_read() -> Option<u8>;

    /// Whether a key was pressed on the built-in keyboard since the last
    /// call.
    fn key_pressed() -> bool;

    /// The memory reserved for the crash log, which the next boot reads.
    /// Returns it once; `None` if there is none on this machine.
    fn take_crash_log_region() -> Option<&'static mut [u8]>;

    /// Tells an emulator that runs the kernel for tests to exit with the
    /// given outcome. Returns when there is no such emulator.
    fn emulator_exit(success: bool);

    /// Prints the firmware tables found by [`Platform::init`], one per call
    /// of `line`.
    fn describe_firmware(line: &mut dyn FnMut(core::fmt::Arguments<'_>));

    /// The firmware's SMBIOS tables, which [`Platform::init`] found: on a
    /// PC, through the UEFI system table or in the BIOS's area. `None`
    /// where there are none.
    fn smbios() -> Option<Smbios>;

    /// Whether there is a debug console (a serial port) for the kernel
    /// debugger to talk on.
    fn has_debug_console() -> bool;

    /// Writes to the debug console (the serial port) only, for the kernel
    /// debugger.
    fn console_write(text: &str);

    /// The kernel symbol table that `ob build` wrote into the image (see
    /// `radix-ksyms`), or an empty slice.
    fn kernel_symbols() -> &'static [u8];

    /// Causes the fault `test` names, to test the fault path: the fault
    /// panics with a full report. Returns, with the reason, only when this
    /// machine cannot run the test (no SMEP or SMAP).
    fn self_test_fault(test: FaultTest) -> &'static str;

    /// Reads a model-specific register every processor has, which must
    /// read, and one none has, which must fault and go on: what that read
    /// gave where it did not fault (as under QEMU without KVM), or what
    /// went wrong. `None` where the architecture has no such registers.
    fn self_test_msr() -> Option<Result<Option<u64>, &'static str>>;

    /// Reads the firmware's variable `name` of vendor `vendor` (UEFI's
    /// runtime services, ADR 0313) into `data`, giving its attributes and
    /// length. `name` is UCS-2 and ends in a NUL; `vendor` is the GUID's
    /// 16 bytes as they lie in memory. Where the firmware has none, as
    /// every architecture but x86-64 for now, it fails with
    /// [`VariableError::NotSupported`].
    fn firmware_variable(
        vendor: &[u8; 16],
        name: &[u16],
        data: &mut [u8],
    ) -> Result<(u32, usize), VariableError> {
        let _ = (vendor, name, data);
        Err(VariableError::NotSupported)
    }

    /// Writes the firmware's variable `name` of `vendor` with
    /// `attributes` and `data`, or deletes it if `data` is empty. Callers
    /// check what may be written first (the platform capability does).
    fn set_firmware_variable(
        vendor: &[u8; 16],
        name: &[u16],
        attributes: u32,
        data: &[u8],
    ) -> Result<(), VariableError> {
        let _ = (vendor, name, attributes, data);
        Err(VariableError::NotSupported)
    }

    /// Replaces `vendor` and `name` (a NUL alone for the first) with the
    /// next variable's, in the firmware's order, and gives the new
    /// name's length in UCS-2 characters, its NUL included. Fails with
    /// [`VariableError::NotFound`] after the last.
    fn next_firmware_variable(
        vendor: &mut [u8; 16],
        name: &mut [u16],
    ) -> Result<usize, VariableError> {
        let _ = (vendor, name);
        Err(VariableError::NotSupported)
    }

    /// How much room the firmware has for variables with `attributes`.
    fn firmware_variable_space(attributes: u32) -> Result<VariableSpace, VariableError> {
        let _ = attributes;
        Err(VariableError::NotSupported)
    }
}

/// Signature of the kernel's entry point, `radix_kernel_main`, which the
/// architecture calls once it has set up the boot CPU.
pub type KernelMain = fn(BootParams) -> !;

#[cfg(test)]
mod tests {
    use super::CoreKind;

    #[test]
    fn intel_names_its_kinds_of_core_only_on_a_hybrid_processor() {
        assert_eq!(CoreKind::of_intel(true, 0x40), CoreKind::Performance);
        assert_eq!(CoreKind::of_intel(true, 0x20), CoreKind::Efficient);
        assert_eq!(CoreKind::of_intel(true, 0x10), CoreKind::Only);
        assert_eq!(CoreKind::of_intel(false, 0x40), CoreKind::Only);
    }
}
