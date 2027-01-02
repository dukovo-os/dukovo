// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scheduler's self-tests (Phase 4), which `selftest` runs by name:
//!
//! - `fpu`: three threads on every CPU fill the vector registers with their
//!   own pattern and switch away, by yielding, sleeping and being
//!   preempted, about a thousand times each; every pattern must survive.
//!   Then one thread moves back and forth between two CPUs, filling them on
//!   each: on each arrival it must hold what it filled on the other CPU,
//!   though the registers of the one it comes to still hold what it filled
//!   there before.
//! - `sched-fair`: threads spinning on one CPU share it by weight: equally
//!   at equal nice levels, about 3:1 between nice 0 and nice 5, and by CPU
//!   weight between resource domains, however many threads each has.
//! - `sched-rt`: waking a more urgent real-time thread runs it before the
//!   wake returns, and a less urgent one only once the waker sleeps; a
//!   sleeping FIFO thread wakes on time on a CPU busy with fair work; FIFO
//!   threads of one priority run one after the other, round-robin ones
//!   take turns.
//! - `sched-pi`: priority inversion, plain and through a chain of two
//!   mutexes, ends as soon as the low-priority holder lets go, because the
//!   holder inherits the waiter's priority.
//! - `sched-mutex`: three fair threads per CPU and a FIFO one take one
//!   mutex in turn, its holders now and then giving up the CPU: every
//!   increment under it counts, every thread gets through, the mutex is
//!   let go to its waiters and handed to the FIFO thread, and no thread
//!   waits long for it.
//! - `sched-balance`: threads started on one CPU spread over every CPU, on
//!   both NUMA nodes.
//! - `sched-hand-on`: two threads that take turns, each waking the other
//!   and then waiting, come to share a CPU (ADR 0831); while one of them
//!   goes on working after it wakes the other, the other runs on a CPU of
//!   its own and is soon no longer kept back; and they share a CPU again
//!   once both wait.
//! - `lockdep`: the lock checker reports a seeded AB-BA deadlock between
//!   spin locks and one between mutexes, each half in its own thread, and
//!   a mutex taken under a spin lock.
//! - `rcu`: readers on the other CPUs never see an object retired while
//!   they were reading it.
//! - `oom`: a domain's memory limit refuses a charge with an error; when
//!   the machine runs out of memory an app domain is stopped first, then a
//!   service domain, which its supervisor restarts, and no thread of the
//!   system domain is touched.
//!
//! Each test logs `selftest NAME: passed; ...` or one `failed` line per
//! problem. The timing bounds are loose enough for emulation, and tight
//! enough that a scheduler without the property tested would miss them.

use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_cap::{Rights, SlotRef};
use radix_hal::{CpuLocal, Smp, Threads};
use radix_klog::{error, info, warn};
use radix_lockdep::Problem;
use radix_mm::{FRAMES, Flags, HEAP, Kmalloc, Owner};
use radix_sched::{CpuSet, handon};
use radix_sync::{Mutex, SpinLock};

use crate::Arch;
use crate::domains::{self, DomainRef, OomClass, SERVER_RESERVE, Settings};
use crate::sched::{self, Options, Policy, Run, STACK_PAGES, ThreadRef, wait};

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

fn key<T>(value: &'static T) -> usize {
    core::ptr::from_ref::<T>(value) as usize
}

/// Tells the threads of the running test to stop.
static STOP: AtomicBool = AtomicBool::new(false);

/// Problems found by one test.
struct Outcome {
    name: &'static str,
    problems: u32,
}

impl Outcome {
    fn new(name: &'static str) -> Outcome {
        Outcome { name, problems: 0 }
    }

    fn fail(&mut self, what: fmt::Arguments<'_>) {
        error!("selftest {}: failed; {what}", self.name);
        self.problems += 1;
    }

    fn check(&mut self, ok: bool, what: fmt::Arguments<'_>) {
        if !ok {
            self.fail(what);
        }
    }

    fn finish(self, passed: fmt::Arguments<'_>) {
        if self.problems == 0 {
            info!("selftest {}: passed; {passed}", self.name);
        }
    }
}

/// The threads one part of a test starts, stopped and joined together.
struct Crew {
    threads: Vec<ThreadRef, Kmalloc>,
    failed: bool,
}

/// The most threads a crew holds.
const CREW_MAX: usize = 64;

impl Crew {
    fn new() -> Crew {
        STOP.store(false, Ordering::SeqCst);
        let mut threads = Vec::new_in(kmalloc());
        let failed = threads.try_reserve_exact(CREW_MAX).is_err();
        Crew { threads, failed }
    }

    fn spawn(
        &mut self,
        name: &str,
        entry: fn(usize),
        arg: usize,
        options: Options,
    ) -> Option<ThreadRef> {
        if self.failed {
            return None;
        }
        match sched::spawn(name, entry, arg, options) {
            Ok(thread) => {
                if self.threads.push_within_capacity(thread.clone()).is_err() {
                    error!("selftest: more than {CREW_MAX} threads in one part");
                    self.failed = true;
                }
                Some(thread)
            }
            Err(err) => {
                error!("selftest: could not start a `{name}` thread: {err}");
                self.failed = true;
                None
            }
        }
    }

    fn threads(&self) -> &[ThreadRef] {
        &self.threads
    }

    /// Stops every thread and waits until all have exited.
    fn join(self) {
        STOP.store(true, Ordering::SeqCst);
        for thread in &self.threads {
            thread.request_stop();
            sched::wake(thread);
        }
        for thread in &self.threads {
            sched::join(thread);
        }
    }
}

/// The CPU the single-CPU tests run on: the last one, away from `kmain`.
fn test_cpu() -> usize {
    sched::online().iter().last().unwrap_or(0)
}

/// Waits up to two seconds for `thread` to block.
fn wait_blocked(thread: &ThreadRef) -> bool {
    wait_for(|| thread.info().is_some_and(|info| matches!(info.run, Run::Blocked(_))))
}

/// Waits up to two seconds for `condition`, polling.
pub fn wait_for(condition: impl Fn() -> bool) -> bool {
    let deadline = sched::now_ns() + 2_000_000_000;
    while !condition() {
        if sched::now_ns() >= deadline {
            return false;
        }
        sched::sleep_ns(200_000);
    }
    true
}

/// Spins until the time comes or the test stops.
fn spin_until(deadline_ns: u64) {
    while sched::now_ns() < deadline_ns && !STOP.load(Ordering::Relaxed) {
        core::hint::spin_loop();
    }
}

fn spin(_: usize) {
    while !STOP.load(Ordering::Relaxed) {
        core::hint::spin_loop();
    }
}

/// `part` of `whole`, in tenths of a per cent.
fn permille(part: u64, whole: u64) -> u64 {
    (u128::from(part) * 1000 / u128::from(whole.max(1))) as u64
}

/// Whether `got_num / got_den` is within `percent` per cent of
/// `want_num / want_den`.
fn near(got_num: u64, got_den: u64, want_num: u64, want_den: u64, percent: u64) -> bool {
    let got = u128::from(got_num) * u128::from(want_den) * 100;
    let want = u128::from(want_num) * u128::from(got_den);
    got >= want * u128::from(100 - percent) && got <= want * u128::from(100 + percent)
}

// ---- fpu ----

const FPU_THREADS_PER_CPU: usize = 3;
const FPU_ROUNDS: u64 = 1000;
static FPU_BAD: AtomicU64 = AtomicU64::new(0);
/// How many times a page was encrypted in borrowed vector registers, and
/// how many times it did not come back right.
static FPU_BORROWED: AtomicU64 = AtomicU64::new(0);
static FPU_GARBLED: AtomicU64 = AtomicU64::new(0);

/// A page that is encrypted and decrypted again, in the vector registers
/// that the kernel's AES borrows from whoever has them (ADR 0974).
struct Borrower {
    key: radix_crypt::xts::Xts,
    page: radix_block::mem::CachePage,
}

impl Borrower {
    /// One with a key made from `seed`; `None` if memory ran out, and on a
    /// processor whose AES is software, which borrows nothing.
    fn new(seed: u8) -> Option<Borrower> {
        use radix_crypt::xts::Xts;

        let key: [u8; 64] = core::array::from_fn(|at| seed.wrapping_add(at as u8));
        let key = Xts::new(&key).ok().filter(Xts::is_fast)?;
        Some(Borrower { key, page: radix_block::mem::CachePage::new().ok()? })
    }

    /// Encrypts and decrypts the page, whose bytes are `seed`'s.
    fn run(&mut self, seed: u64) {
        use radix_crypt::xts::{Piece, Units};

        let units = Units { bytes: 4096, first: seed, step: 8 };
        let bytes = self.page.bytes_mut();
        bytes.fill(seed as u8);
        self.key.encrypt(units, &mut core::iter::once(Piece::in_place(bytes)));
        let hidden = bytes.iter().any(|&byte| byte != seed as u8);
        self.key.decrypt(units, &mut core::iter::once(Piece::in_place(bytes)));
        if !hidden || bytes.iter().any(|&byte| byte != seed as u8) {
            FPU_GARBLED.fetch_add(1, Ordering::Relaxed);
        }
        FPU_BORROWED.fetch_add(1, Ordering::Relaxed);
    }
}

/// A thread that keeps nothing in the vector registers and borrows them,
/// from the threads that do.
fn fpu_borrower(index: usize) {
    let Some(mut borrower) = Borrower::new(index as u8) else { return };
    for round in 0..FPU_ROUNDS {
        borrower.run(round);
        sched::yield_now();
    }
}

fn fpu_thread(index: usize) {
    let mut borrower = Borrower::new(index as u8);
    for round in 0..FPU_ROUNDS {
        let seed = ((index as u64) << 32) | round;
        Arch::self_test_fill_vectors(seed);
        // Its own pattern comes back after it borrows them itself.
        if let Some(borrower) = borrower.as_mut().filter(|_| round % 4 == 0) {
            borrower.run(round);
        }
        match round % 64 {
            // Blocks and is woken by the timer.
            0 => sched::sleep_ns(200_000),
            // Runs past its slice, so the timer preempts it.
            1 => spin_until(sched::now_ns() + 4_000_000),
            _ => sched::yield_now(),
        }
        if !Arch::self_test_vectors_hold(seed) {
            FPU_BAD.fetch_add(1, Ordering::Relaxed);
        }
    }
}

const FPU_MOVES: u64 = 200;
/// How many times the moving thread found the wrong pattern.
static FPU_STALE: AtomicU64 = AtomicU64::new(0);
/// Set if the moving thread could not move.
static FPU_STUCK: AtomicBool = AtomicBool::new(false);

/// Moves between CPUs `cpus & 0xffff` and `cpus >> 16`, filling the vector
/// registers on each and sleeping there, so that only idle runs on the
/// other meanwhile and leaves its registers holding the last pattern.
fn fpu_mover(cpus: usize) {
    let Some(me) = sched::current() else {
        FPU_STUCK.store(true, Ordering::Relaxed);
        return;
    };
    let ends = [cpus & 0xffff, cpus >> 16];
    let mut last = None;
    for round in 0..FPU_MOVES {
        let cpu = ends[(round % 2) as usize];
        if sched::set_affinity(&me, CpuSet::single(cpu)).is_err() {
            FPU_STUCK.store(true, Ordering::Relaxed);
            return;
        }
        let mut tries = 0;
        while me.cpu() != cpu {
            tries += 1;
            if tries > 1000 {
                FPU_STUCK.store(true, Ordering::Relaxed);
                return;
            }
            sched::yield_now();
        }
        if last.is_some_and(|seed| !Arch::self_test_vectors_hold(seed)) {
            FPU_STALE.fetch_add(1, Ordering::Relaxed);
        }
        let seed = (1 << 63) | round;
        Arch::self_test_fill_vectors(seed);
        // Only idle runs here meanwhile: the registers stay as they are.
        sched::sleep_ns(50_000);
        if !Arch::self_test_vectors_hold(seed) {
            FPU_STALE.fetch_add(1, Ordering::Relaxed);
        }
        last = Some(seed);
    }
}

/// `selftest=fpu`.
pub fn fpu() {
    let mut outcome = Outcome::new("fpu");
    for count in [&FPU_BAD, &FPU_BORROWED, &FPU_GARBLED] {
        count.store(0, Ordering::Relaxed);
    }
    FPU_STALE.store(0, Ordering::Relaxed);
    FPU_STUCK.store(false, Ordering::Relaxed);
    let mut crew = Crew::new();
    let mut index = 0;
    for cpu in sched::online().iter() {
        for _ in 0..FPU_THREADS_PER_CPU {
            crew.spawn("fpu", fpu_thread, index, Options::new().pinned(cpu));
            index += 1;
        }
        crew.spawn("fpu-borrow", fpu_borrower, index, Options::new().pinned(cpu));
    }
    for thread in crew.threads() {
        sched::join(thread);
    }
    let switches: u64 = crew.threads().iter().map(|t| t.switches()).sum();
    let threads = crew.threads().len();
    let failed = crew.failed;
    crew.join();
    outcome.check(!failed, format_args!("not every thread started"));
    let bad = FPU_BAD.load(Ordering::Relaxed);
    outcome.check(bad == 0, format_args!("{bad} vector-register patterns were lost in a switch"));
    let borrowed = FPU_BORROWED.load(Ordering::Relaxed);
    let garbled = FPU_GARBLED.load(Ordering::Relaxed);
    outcome.check(
        garbled == 0,
        format_args!(
            "{garbled} of {borrowed} pages encrypted in borrowed registers came back wrong"
        ),
    );

    // Alone now, so that the CPU it comes back to has run no other thread
    // with registers of its own since it left.
    let online = sched::online();
    let mut online = online.iter();
    let moved = match (online.next(), online.next()) {
        (Some(a), Some(b)) => {
            let mut crew = Crew::new();
            crew.spawn("fpu-mover", fpu_mover, a | (b << 16), Options::new().pinned(a));
            for thread in crew.threads() {
                sched::join(thread);
            }
            let failed = crew.failed;
            crew.join();
            outcome.check(!failed, format_args!("the moving thread did not start"));
            outcome.check(
                !FPU_STUCK.load(Ordering::Relaxed),
                format_args!("the moving thread could not move between CPUs {a} and {b}"),
            );
            let stale = FPU_STALE.load(Ordering::Relaxed);
            outcome.check(
                stale == 0,
                format_args!("a thread moving between CPUs found the wrong pattern {stale} times"),
            );
            true
        }
        _ => false,
    };
    outcome.finish(format_args!(
        "{threads} threads kept their vector registers through {switches} switches{}, and \
         {borrowed} pages were encrypted in borrowed ones ({})",
        if moved { ", and one through moves between two CPUs" } else { "" },
        <Arch as Threads>::extended_state()
    ));
}

// ---- sched-fair ----

/// How long the spinners run before and while they are measured.
const WARM_UP_NS: u64 = 60_000_000;
const WINDOW_NS: u64 = 600_000_000;

/// Runs one spinner per entry of `setups` on `cpu`, lets `adjust` change
/// them once they run, and returns the CPU time each got while measured.
fn shares(
    cpu: usize,
    setups: &[(Policy, Option<&DomainRef>)],
    adjust: fn(&[ThreadRef]) -> bool,
) -> Option<Vec<u64, Kmalloc>> {
    let mut crew = Crew::new();
    for (index, (policy, domain)) in setups.iter().enumerate() {
        let mut options = Options::new().pinned(cpu).policy(*policy);
        if let Some(domain) = domain {
            options = options.domain((*domain).clone());
        }
        crew.spawn("fair-spin", spin, index, options);
    }
    if crew.failed || !adjust(crew.threads()) {
        crew.join();
        return None;
    }
    sched::sleep_ns(WARM_UP_NS);
    let mut got = Vec::new_in(kmalloc());
    got.try_reserve_exact(setups.len()).ok()?;
    for thread in crew.threads() {
        let _ = got.push_within_capacity(thread.runtime_ns());
    }
    sched::sleep_ns(WINDOW_NS);
    for (before, thread) in got.iter_mut().zip(crew.threads()) {
        *before = thread.runtime_ns().saturating_sub(*before);
    }
    crew.join();
    Some(got)
}

/// `selftest=sched-fair`.
pub fn fair() {
    let mut outcome = Outcome::new("sched-fair");
    let cpu = test_cpu();
    let fair = |nice| (Policy::Fair { nice }, None);

    let leave = |_: &[ThreadRef]| true;

    // Equal nice levels: equal shares.
    let Some(equal) = shares(cpu, &[fair(0), fair(0), fair(0), fair(0)], leave) else {
        return outcome.fail(format_args!("could not start the spinners"));
    };
    let total: u64 = equal.iter().sum();
    for (index, &got) in equal.iter().enumerate() {
        outcome.check(
            near(got, total, 1, 4, 20),
            format_args!(
                "spinner {index} of 4 at nice 0 got {}.{}% of the CPU, not 25%",
                permille(got, total) / 10,
                permille(got, total) % 10
            ),
        );
    }

    // Nice 0 against nice 5, set while both run: weights 1024 and 335.
    let renice = |threads: &[ThreadRef]| {
        threads.get(1).is_some_and(|t| sched::set_policy(t, Policy::Fair { nice: 5 }).is_ok())
    };
    let Some(nice) = shares(cpu, &[fair(0), fair(0)], renice) else {
        return outcome.fail(format_args!("could not start the spinners"));
    };
    outcome.check(
        near(nice[0], nice[1], 1024, 335, 20),
        format_args!(
            "nice 0 against nice 5 got {} ms to {} ms, not about 3:1",
            nice[0] / 1_000_000,
            nice[1] / 1_000_000
        ),
    );

    // Domains of CPU weight 200 (one thread) and 100 (two threads), and a
    // thread of the system domain, whose own threads count as one child of
    // weight 100: shares 2:1:1, the weight-100 domain's split in two.
    let root = domains::root();
    let heavy = domains::create("fair-200", &root, Settings::new(OomClass::App), None);
    let light = domains::create("fair-100", &root, Settings::new(OomClass::App), None);
    let (Ok(heavy), Ok(light)) = (heavy, light) else {
        return outcome.fail(format_args!("could not make the domains"));
    };
    if heavy.set_weight(200).is_err() || heavy.set_weight(0).is_ok() {
        outcome.fail(format_args!("a domain's CPU weight could not be set, or 0 was taken"));
    }
    let got = shares(
        cpu,
        &[
            (Policy::DEFAULT, Some(&heavy)),
            (Policy::DEFAULT, Some(&light)),
            (Policy::DEFAULT, Some(&light)),
            (Policy::DEFAULT, None),
        ],
        leave,
    );
    domains::remove(&heavy);
    domains::remove(&light);
    let Some(got) = got else {
        return outcome.fail(format_args!("could not start the spinners"));
    };
    let (heavy_ns, light_ns, system_ns) = (got[0], got[1] + got[2], got[3]);
    outcome.check(
        near(heavy_ns, light_ns, 2, 1, 20) && near(light_ns, system_ns, 1, 1, 20),
        format_args!(
            "domains of weight 200 and 100 and the system domain's thread got {} ms, {} ms and {} \
             ms, not 2:1:1",
            heavy_ns / 1_000_000,
            light_ns / 1_000_000,
            system_ns / 1_000_000
        ),
    );
    outcome.check(
        near(got[1], got[2], 1, 1, 20),
        format_args!(
            "the two threads of one domain got {} ms and {} ms",
            got[1] / 1_000_000,
            got[2] / 1_000_000
        ),
    );
    if let Err(what) = sched::check_queues() {
        outcome.fail(format_args!("a run queue is inconsistent: {what}"));
    }
    outcome.finish(format_args!(
        "on CPU {cpu}, 4 equal threads got {}/{}/{}/{} ms, nice 0 and 5 got {}:{} ms, domains of \
         weight 200 and 100 and a system thread got {}:{}:{} ms",
        equal[0] / 1_000_000,
        equal[1] / 1_000_000,
        equal[2] / 1_000_000,
        equal[3] / 1_000_000,
        nice[0] / 1_000_000,
        nice[1] / 1_000_000,
        heavy_ns / 1_000_000,
        light_ns / 1_000_000,
        system_ns / 1_000_000
    ));
}

// ---- sched-rt ----

const RT_ROUNDS: u64 = 100;
static SEQ: AtomicU64 = AtomicU64::new(0);
static ROUND: AtomicU64 = AtomicU64::new(0);
static ACK: AtomicU64 = AtomicU64::new(0);
static WOKEN: AtomicU64 = AtomicU64::new(0);
static RT_BAD: AtomicU64 = AtomicU64::new(0);

fn tick() -> u64 {
    SEQ.fetch_add(1, Ordering::SeqCst) + 1
}

fn rt_sleeper(_: usize) {
    let mut seen = 0;
    loop {
        wait::wait_until(key(&ROUND), "selftest", || {
            ROUND.load(Ordering::Acquire) != seen || STOP.load(Ordering::Acquire)
        });
        if STOP.load(Ordering::Acquire) {
            return;
        }
        seen = ROUND.load(Ordering::Acquire);
        WOKEN.store(tick(), Ordering::SeqCst);
        ACK.store(seen, Ordering::Release);
        wait::wake_all(key(&ACK));
    }
}

/// Wakes the sleeper `RT_ROUNDS` times; `higher` says whether it is the
/// more urgent of the two.
fn rt_waker(higher: usize) {
    for round in 1..=RT_ROUNDS {
        let before = tick();
        ROUND.store(round, Ordering::Release);
        wait::wake_all(key(&ROUND));
        let after = tick();
        wait::wait_until(key(&ACK), "selftest", || ACK.load(Ordering::Acquire) == round);
        let woken = WOKEN.load(Ordering::SeqCst);
        let right = if higher == 1 { before < woken && woken < after } else { woken > after };
        if !right {
            RT_BAD.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Runs the waker at `waker` and the sleeper at `sleeper` on `cpu`;
/// returns the rounds that ran in the wrong order.
fn wake_order(cpu: usize, waker: u8, sleeper: u8) -> Option<u64> {
    ROUND.store(0, Ordering::SeqCst);
    ACK.store(0, Ordering::SeqCst);
    RT_BAD.store(0, Ordering::SeqCst);
    let mut crew = Crew::new();
    let options = |prio| Options::new().pinned(cpu).policy(Policy::Fifo { prio });
    let sleeping = crew.spawn("rt-sleeper", rt_sleeper, 0, options(sleeper));
    let blocked = sleeping.as_ref().is_some_and(wait_blocked);
    let waking = blocked
        .then(|| crew.spawn("rt-waker", rt_waker, usize::from(sleeper > waker), options(waker)))
        .flatten();
    if let Some(waking) = &waking {
        sched::join(waking);
    }
    let ok = !crew.failed && waking.is_some();
    crew.join();
    ok.then(|| RT_BAD.load(Ordering::Relaxed))
}

const LATENCY_SAMPLES: usize = 200;
static LATENCIES: [AtomicU64; LATENCY_SAMPLES] = [const { AtomicU64::new(0) }; LATENCY_SAMPLES];

fn rt_timer(_: usize) {
    for (index, latency) in LATENCIES.iter().enumerate() {
        let target = sched::now_ns() + 1_000_000 + (index as u64 % 7) * 137_000;
        sched::sleep_until(target);
        latency.store(sched::now_ns().saturating_sub(target), Ordering::Relaxed);
    }
}

static RT_START: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static RT_END: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static RT_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Spins for 60 ms of wall time.
fn rt_spin_for(index: usize) {
    RT_START[index].store(sched::now_ns(), Ordering::SeqCst);
    spin_until(sched::now_ns() + 60_000_000);
    RT_END[index].store(sched::now_ns(), Ordering::SeqCst);
}

/// Spins until `RT_UNTIL`.
fn rt_spin_until(index: usize) {
    RT_START[index].store(sched::now_ns(), Ordering::SeqCst);
    spin_until(RT_UNTIL.load(Ordering::SeqCst));
    RT_END[index].store(sched::now_ns(), Ordering::SeqCst);
}

/// `selftest=sched-rt`.
pub fn rt() {
    let mut outcome = Outcome::new("sched-rt");
    let cpu = test_cpu();

    // Waking a more urgent thread switches to it at once; a less urgent
    // one waits for the waker to sleep.
    match wake_order(cpu, 10, 20) {
        Some(0) => {}
        Some(bad) => outcome.fail(format_args!(
            "a FIFO 20 thread woken by a FIFO 10 one did not run at once in {bad} of \
             {RT_ROUNDS} rounds"
        )),
        None => outcome.fail(format_args!("could not run the wake-up test")),
    }
    match wake_order(cpu, 20, 10) {
        Some(0) => {}
        Some(bad) => outcome.fail(format_args!(
            "a FIFO 10 thread woken by a FIFO 20 one ran before its waker slept in {bad} of \
             {RT_ROUNDS} rounds"
        )),
        None => outcome.fail(format_args!("could not run the wake-up test")),
    }

    // A sleeping FIFO thread wakes on time on a CPU kept busy by a fair
    // thread (which, alone, has no slice to end: without preemption the
    // waker would wait for the next tick).
    let mut crew = Crew::new();
    crew.spawn("rt-busy", spin, 0, Options::new().pinned(cpu));
    let timer = crew.spawn(
        "rt-timer",
        rt_timer,
        0,
        Options::new().pinned(cpu).policy(Policy::Fifo { prio: 50 }),
    );
    if let Some(timer) = &timer {
        sched::join(timer);
    }
    crew.join();
    let mut late = [0u64; LATENCY_SAMPLES];
    for (late, latency) in late.iter_mut().zip(&LATENCIES) {
        *late = latency.load(Ordering::Relaxed);
    }
    late.sort_unstable();
    let (median, p90, max) =
        (late[LATENCY_SAMPLES / 2], late[LATENCY_SAMPLES * 9 / 10], late[LATENCY_SAMPLES - 1]);
    outcome.check(
        timer.is_some() && median < 1_000_000 && p90 < 3_000_000,
        format_args!(
            "a FIFO thread woke {} us late (median) and {} us (90th percentile) on a busy CPU",
            median / 1000,
            p90 / 1000
        ),
    );

    // FIFO threads of one priority run one after the other.
    let mut crew = Crew::new();
    for index in 0..2 {
        crew.spawn(
            "rt-fifo",
            rt_spin_for,
            index,
            Options::new().pinned(cpu).policy(Policy::Fifo { prio: 30 }),
        );
    }
    for thread in crew.threads() {
        sched::join(thread);
    }
    crew.join();
    let fifo_ok = RT_START[1].load(Ordering::SeqCst) >= RT_END[0].load(Ordering::SeqCst);
    outcome.check(
        fifo_ok,
        format_args!("a FIFO thread ran before its peer of equal priority finished"),
    );

    // Round-robin threads take turns, a quantum each.
    RT_UNTIL.store(sched::now_ns() + 450_000_000, Ordering::SeqCst);
    let mut crew = Crew::new();
    for index in 0..2 {
        crew.spawn(
            "rt-rr",
            rt_spin_until,
            index,
            Options::new().pinned(cpu).policy(Policy::RoundRobin { prio: 30 }),
        );
    }
    for thread in crew.threads() {
        sched::join(thread);
    }
    let runtimes: [u64; 2] =
        core::array::from_fn(|i| crew.threads().get(i).map_or(0, |t| t.runtime_ns()));
    crew.join();
    let total = runtimes[0] + runtimes[1];
    outcome.check(
        runtimes.iter().all(|&ns| permille(ns, total) >= 300),
        format_args!(
            "two round-robin threads got {} ms and {} ms, not turns",
            runtimes[0] / 1_000_000,
            runtimes[1] / 1_000_000
        ),
    );
    outcome.finish(format_args!(
        "wake-ups preempt by priority in {} of {} rounds; a FIFO thread on a busy CPU woke {} us \
         late (median; 90th percentile {} us, worst {} us); FIFO peers ran in turn and \
         round-robin peers got {} ms and {} ms",
        2 * RT_ROUNDS,
        2 * RT_ROUNDS,
        median / 1000,
        p90 / 1000,
        max / 1000,
        runtimes[0] / 1_000_000,
        runtimes[1] / 1_000_000
    ));
}

// ---- sched-pi ----

static PI_A: Mutex<u32> = Mutex::new(0);
static PI_B: Mutex<u32> = Mutex::new(0);
static PI_HOLDING: AtomicBool = AtomicBool::new(false);
static PI_BOOST: AtomicU8 = AtomicU8::new(0);
static PI_WAITED: AtomicU64 = AtomicU64::new(0);
static PI_GOT: AtomicU64 = AtomicU64::new(0);
static PI_MEDIUM_DONE: AtomicU64 = AtomicU64::new(u64::MAX);
/// CPU time the low-priority thread needs with the lock held.
const PI_HOLD_NS: u64 = 30_000_000;
/// How long the medium-priority thread spins.
const PI_MEDIUM_NS: u64 = 300_000_000;

fn pi_low(_: usize) {
    let Some(me) = sched::current() else { return };
    let mut guard = PI_A.lock();
    *guard += 1;
    PI_HOLDING.store(true, Ordering::SeqCst);
    let start = me.runtime_ns();
    while me.runtime_ns().saturating_sub(start) < PI_HOLD_NS && !STOP.load(Ordering::Relaxed) {
        if let Some(info) = me.info() {
            PI_BOOST.fetch_max(info.boost, Ordering::Relaxed);
        }
        for _ in 0..1000 {
            core::hint::spin_loop();
        }
    }
    drop(guard);
}

/// Holds `PI_B` while it waits for `PI_A`.
fn pi_middle(_: usize) {
    let mut b = PI_B.lock();
    *b += 1;
    let mut a = PI_A.lock();
    *a += 1;
    drop(a);
    drop(b);
}

/// Takes `PI_A` (0) or `PI_B` (1), timing the wait.
fn pi_high(which: usize) {
    let start = sched::now_ns();
    let mut guard = if which == 0 { PI_A.lock() } else { PI_B.lock() };
    let now = sched::now_ns();
    *guard += 1;
    PI_GOT.store(now, Ordering::SeqCst);
    PI_WAITED.store(now - start, Ordering::SeqCst);
    drop(guard);
}

fn pi_medium(_: usize) {
    spin_until(sched::now_ns() + PI_MEDIUM_NS);
    PI_MEDIUM_DONE.store(sched::now_ns(), Ordering::SeqCst);
}

/// A low-priority holder, optionally a middle thread chained behind it,
/// a high-priority waiter, then a medium-priority spinner. Returns the
/// waiter's wait, whether it ended before the spinner did, and the highest
/// priority the holder was lent.
fn inversion(cpu: usize, chain: bool) -> Option<(u64, bool, u8)> {
    PI_HOLDING.store(false, Ordering::SeqCst);
    PI_BOOST.store(0, Ordering::SeqCst);
    PI_GOT.store(0, Ordering::SeqCst);
    PI_MEDIUM_DONE.store(u64::MAX, Ordering::SeqCst);
    let options = |prio| Options::new().pinned(cpu).policy(Policy::Fifo { prio });
    let mut crew = Crew::new();
    let started = (|| {
        crew.spawn("pi-low", pi_low, 0, options(10))?;
        wait_for(|| PI_HOLDING.load(Ordering::SeqCst)).then_some(())?;
        if chain {
            let middle = crew.spawn("pi-middle", pi_middle, 0, options(15))?;
            wait_blocked(&middle).then_some(())?;
        }
        let high = crew.spawn("pi-high", pi_high, usize::from(chain), options(30))?;
        wait_blocked(&high).then_some(())?;
        crew.spawn("pi-medium", pi_medium, 0, options(20))?;
        sched::join(&high);
        Some(())
    })();
    crew.join();
    started?;
    let got = PI_GOT.load(Ordering::SeqCst);
    Some((
        PI_WAITED.load(Ordering::SeqCst),
        got < PI_MEDIUM_DONE.load(Ordering::SeqCst),
        PI_BOOST.load(Ordering::SeqCst),
    ))
}

/// `selftest=sched-pi`.
pub fn pi() {
    let mut outcome = Outcome::new("sched-pi");
    if sched::online().len() < 2 {
        warn!("selftest sched-pi: skipped; it needs two CPUs");
        return;
    }
    let cpu = test_cpu();
    let mut waits = [0u64; 2];
    for (chain, wait) in [false, true].into_iter().zip(&mut waits) {
        let what = if chain { "through a chain of two mutexes" } else { "on one mutex" };
        let Some((waited, before_medium, boost)) = inversion(cpu, chain) else {
            outcome.fail(format_args!("could not set up the inversion {what}"));
            continue;
        };
        *wait = waited;
        outcome.check(
            boost == 30,
            format_args!("the low-priority holder was lent priority {boost}, not 30, {what}"),
        );
        outcome.check(
            before_medium && waited < 150_000_000,
            format_args!(
                "the FIFO 30 waiter {what} waited {} ms{}",
                waited / 1_000_000,
                if before_medium { "" } else { ", until the medium-priority spinner finished" }
            ),
        );
    }
    outcome.check(
        !PI_A.is_locked() && !PI_B.is_locked(),
        format_args!("a mutex is still held after the test"),
    );
    outcome.finish(format_args!(
        "a FIFO 30 thread waited {} ms for a FIFO 10 holder despite a FIFO 20 spinner ({} ms \
         through a chain of two mutexes); the holder was lent priority 30",
        waits[0] / 1_000_000,
        waits[1] / 1_000_000
    ));
}

// ---- sched-mutex ----

/// The mutex the `sched-mutex` threads share, and the count they add to
/// under it, read and written apart so that a second holder would lose
/// increments.
static MX: Mutex<()> = Mutex::new(());
static MX_COUNT: AtomicU64 = AtomicU64::new(0);
/// Threads that have done all their rounds.
static MX_DONE: AtomicU32 = AtomicU32::new(0);
/// The longest any thread waited for the mutex, in nanoseconds.
static MX_LONGEST: AtomicU64 = AtomicU64::new(0);
/// Rounds each fair thread does, and the FIFO thread.
const MX_ROUNDS: u64 = 20_000;
const MX_FIFO_ROUNDS: u64 = 2_000;
/// A holder gives up the CPU once in this many rounds, so that waiters
/// find the owner not running and sleep.
const MX_YIELD_EVERY: u64 = 64;

fn mx_worker(rounds: usize) {
    for round in 0..rounds as u64 {
        if STOP.load(Ordering::Relaxed) {
            return;
        }
        let asked = sched::now_ns();
        let guard = MX.lock();
        MX_LONGEST.fetch_max(sched::now_ns() - asked, Ordering::Relaxed);
        let count = MX_COUNT.load(Ordering::Relaxed);
        for _ in 0..20 {
            core::hint::spin_loop();
        }
        MX_COUNT.store(count + 1, Ordering::Relaxed);
        if round % MX_YIELD_EVERY == 0 {
            sched::yield_now();
        }
        drop(guard);
    }
    MX_DONE.fetch_add(1, Ordering::SeqCst);
}

/// `selftest=sched-mutex`.
pub fn mutex() {
    let mut outcome = Outcome::new("sched-mutex");
    let cpus = sched::online().len();
    if cpus < 2 {
        warn!("selftest sched-mutex: skipped; it needs two CPUs");
        return;
    }
    MX_COUNT.store(0, Ordering::SeqCst);
    MX_DONE.store(0, Ordering::SeqCst);
    MX_LONGEST.store(0, Ordering::SeqCst);
    let before = sched::mutex_counts();
    let fair = (3 * cpus).min(CREW_MAX - 1);
    let mut crew = Crew::new();
    for _ in 0..fair {
        crew.spawn("mx-fair", mx_worker, MX_ROUNDS as usize, Options::new());
    }
    let fifo = Options::new().pinned(test_cpu()).policy(Policy::Fifo { prio: 10 });
    crew.spawn("mx-fifo", mx_worker, MX_FIFO_ROUNDS as usize, fifo);
    let threads = crew.threads().len() as u32;
    let deadline = sched::now_ns() + 120_000_000_000;
    while MX_DONE.load(Ordering::SeqCst) < threads && sched::now_ns() < deadline {
        sched::sleep_ns(10_000_000);
    }
    let done = MX_DONE.load(Ordering::SeqCst);
    crew.join();
    let after = sched::mutex_counts();
    let contended = after.contended - before.contended;
    let sleeps = after.waits - before.waits;
    let handoffs = after.handoffs - before.handoffs;
    let wakes = after.wakes - before.wakes;
    let want = fair as u64 * MX_ROUNDS + MX_FIFO_ROUNDS;
    let count = MX_COUNT.load(Ordering::SeqCst);
    let longest_ms = MX_LONGEST.load(Ordering::SeqCst) / 1_000_000;
    outcome.check(
        done == threads,
        format_args!("{} of {threads} threads got through in two minutes", done),
    );
    outcome.check(
        count == want,
        format_args!("the count under the mutex is {count}, not {want}: two threads held it"),
    );
    outcome.check(
        wakes > 0,
        format_args!("the mutex was never let go to its waiters ({sleeps} sleeps)"),
    );
    outcome.check(
        handoffs > 0,
        format_args!("the mutex was never handed to a waiter, not even the FIFO thread"),
    );
    outcome
        .check(longest_ms < 10_000, format_args!("a thread waited {longest_ms} ms for the mutex"));
    outcome.check(!MX.is_locked(), format_args!("the mutex is still held after the test"));
    outcome.finish(format_args!(
        "{threads} threads took one mutex {want} times; {contended} found it taken, {sleeps} \
         sleeps, {wakes} let-gos to the waiters, {handoffs} handoffs; the longest wait was \
         {longest_ms} ms"
    ));
}

// ---- sched-balance ----

/// `selftest=sched-balance`.
pub fn balance() {
    let mut outcome = Outcome::new("sched-balance");
    let online = sched::online();
    let cpus = online.len();
    if cpus < 2 {
        warn!("selftest sched-balance: skipped; it needs two CPUs");
        return;
    }
    let start = test_cpu();
    let pulled_before = pulled();
    let mut crew = Crew::new();
    for index in 0..2 * cpus {
        crew.spawn("balance", spin, index, Options::new().pinned(start));
    }
    sched::sleep_ns(20_000_000);
    for thread in crew.threads() {
        if let Err(err) = sched::set_affinity(thread, online) {
            outcome.fail(format_args!("could not widen a thread's affinity: {err}"));
        }
    }
    sched::sleep_ns(1_000_000_000);
    let mut counts = [0usize; radix_hal::MAX_CPUS];
    for thread in crew.threads() {
        counts[thread.cpu().min(radix_hal::MAX_CPUS - 1)] += 1;
    }
    let threads = crew.threads().len();
    crew.join();
    let pulled = pulled().map2(pulled_before);
    let (min, max) = online
        .iter()
        .map(|cpu| counts[cpu])
        .fold((usize::MAX, 0), |(min, max), n| (min.min(n), max.max(n)));
    let mut spread = radix_klog::TextBuf::<128>::new();
    for (index, cpu) in online.iter().enumerate() {
        let _ = fmt::Write::write_fmt(
            &mut spread,
            format_args!("{}{}", if index == 0 { "" } else { "/" }, counts[cpu]),
        );
    }
    outcome.check(
        min >= 1 && max - min <= 2,
        format_args!("{threads} threads started on CPU {start} ended up spread {spread}"),
    );
    let node_of = |cpu: usize| <Arch as Smp>::cpu_place(cpu).map_or(0, |place| place.node);
    let elsewhere: usize =
        online.iter().filter(|&cpu| node_of(cpu) != node_of(start)).map(|cpu| counts[cpu]).sum();
    if FRAMES.nodes() > 1 {
        outcome.check(elsewhere > 0, format_args!("no thread moved to the other NUMA node"));
    }
    outcome.finish(format_args!(
        "{threads} threads started on CPU {start} spread {spread} over {cpus} CPUs, {elsewhere} \
         to another NUMA node; pulled {} within cores, {} within caches, {} within packages, {} \
         within nodes and {} across them",
        pulled[0], pulled[1], pulled[2], pulled[3], pulled[4]
    ));
}

/// Threads pulled by balancing, by level, over every CPU.
fn pulled() -> Pulled {
    let mut total = [0u64; LEVELS];
    for cpu in sched::online().iter() {
        if let Some(pulled) = sched::pulled(cpu) {
            for (total, n) in total.iter_mut().zip(pulled) {
                *total += n;
            }
        }
    }
    Pulled(total)
}

#[derive(Clone, Copy)]
struct Pulled([u64; LEVELS]);

/// The topology's levels, for [`Pulled`].
const LEVELS: usize = radix_sched::Level::ALL.len();

impl Pulled {
    fn map2(self, before: Pulled) -> [u64; LEVELS] {
        core::array::from_fn(|i| self.0[i].saturating_sub(before.0[i]))
    }
}

// ---- sched-hand-on ----

/// The times each of the two threads hands on in each of the test's three
/// parts.
const HO_ROUNDS: u64 = 100;
/// The turns in one part: one a hand-on.
const HO_PART: u64 = 2 * HO_ROUNDS;
/// The turn at which the test is over.
const HO_END: u64 = 3 * HO_PART;
/// How long thread 0 goes on once it has handed on, in the middle part:
/// several times the grace of a thread it keeps.
const HO_GOES_ON_NS: u64 = 10 * handon::GRACE_NS;
/// How many turns there have been; thread 0 has the even ones.
static HO_TURN: AtomicU64 = AtomicU64::new(0);
/// The CPU thread 0 handed on from last.
static HO_FROM: AtomicUsize = AtomicUsize::new(0);
/// The turns thread 1 had on the CPU thread 0 handed on from, by part.
static HO_SHARED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// The threads kept so far, and those let go, as each part started and
/// as the last one ended.
static HO_KEPT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static HO_LET_GO: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// One of the two threads that take turns: waits for its turn, hands the
/// next one on to the other, and waits again. In the middle part thread 0
/// goes on working instead, as one that fills a pipe faster than its
/// reader empties it.
fn ho_thread(index: usize) {
    loop {
        wait::wait_until(key(&HO_TURN), "selftest", || {
            HO_TURN.load(Ordering::Acquire) % 2 == index as u64 || STOP.load(Ordering::Acquire)
        });
        if STOP.load(Ordering::Acquire) {
            return;
        }
        let turn = HO_TURN.load(Ordering::Acquire);
        let part = (turn / HO_PART) as usize;
        let here = Arch::current_cpu();
        if index == 0 {
            if turn.is_multiple_of(HO_PART) {
                let counters = sched::counters();
                HO_KEPT[part].store(counters.kept, Ordering::Relaxed);
                HO_LET_GO[part].store(counters.let_go, Ordering::Relaxed);
            }
            if turn == HO_END {
                return;
            }
            HO_FROM.store(here, Ordering::Relaxed);
        } else if here == HO_FROM.load(Ordering::Relaxed) {
            HO_SHARED[part].fetch_add(1, Ordering::Relaxed);
        }
        HO_TURN.store(turn + 1, Ordering::Release);
        sched::maybe_handing_on(|| wait::wake_all(key(&HO_TURN)));
        if index == 0 && part == 1 {
            spin_until(sched::now_ns() + HO_GOES_ON_NS);
        }
    }
}

/// Runs the two threads, allowed on the CPUs of `pair`, through their
/// turns. Returns the turn they came to, [`HO_END`] if all went well, or
/// nothing if they could not be started.
fn ho_turns(pair: CpuSet) -> Option<u64> {
    HO_TURN.store(0, Ordering::SeqCst);
    for shared in &HO_SHARED {
        shared.store(0, Ordering::SeqCst);
    }
    let mut crew = Crew::new();
    let second = crew.spawn("hand-on", ho_thread, 1, Options::new().affinity(pair));
    let waits = second.as_ref().is_some_and(wait_blocked);
    let first =
        waits.then(|| crew.spawn("hand-on", ho_thread, 0, Options::new().affinity(pair))).flatten();
    // Up to 20 seconds: the middle part alone takes `HO_ROUNDS` times
    // `HO_GOES_ON_NS`, and an emulated machine is slow.
    let done = (0..10).any(|_| wait_for(|| HO_TURN.load(Ordering::Acquire) == HO_END));
    if let Some(first) = first.as_ref().filter(|_| done) {
        sched::join(first);
    }
    let started = !crew.failed && first.is_some();
    crew.join();
    started.then(|| HO_TURN.load(Ordering::Acquire))
}

/// `selftest=sched-hand-on`.
pub fn hand_on() {
    let mut outcome = Outcome::new("sched-hand-on");
    let online = sched::online();
    if online.len() < 3 {
        warn!("selftest sched-hand-on: skipped; it needs three CPUs");
        return;
    }
    // The last two CPUs, away from `kmain`, which looks in now and then.
    let mut pair = CpuSet::EMPTY;
    for cpu in online.iter().skip(online.len() - 2) {
        pair.insert(cpu);
    }
    match ho_turns(pair) {
        Some(HO_END) => {}
        Some(turn) => {
            outcome.fail(format_args!("the threads stopped taking turns after {turn} of {HO_END}"));
            return;
        }
        None => {
            outcome.fail(format_args!("could not start the two threads"));
            return;
        }
    }
    let part = |counts: &[AtomicU64; 4], part: usize| {
        counts[part + 1].load(Ordering::Relaxed) - counts[part].load(Ordering::Relaxed)
    };
    let kept: [u64; 3] = core::array::from_fn(|i| part(&HO_KEPT, i));
    let let_go: [u64; 3] = core::array::from_fn(|i| part(&HO_LET_GO, i));
    let shared: [u64; 3] = core::array::from_fn(|i| HO_SHARED[i].load(Ordering::Relaxed));
    for (i, when) in [(0, "at first"), (2, "once both waited again")] {
        outcome.check(
            kept[i] >= HO_ROUNDS && shared[i] >= HO_ROUNDS / 2,
            format_args!(
                "{when}, two threads that take turns shared a CPU in {} of {HO_ROUNDS} rounds, \
                 and {} of {HO_PART} wake-ups kept the woken thread by its waker",
                shared[i], kept[i]
            ),
        );
    }
    outcome.check(
        let_go[1] >= 1,
        format_args!("no thread kept by a waker that went on was given to another CPU"),
    );
    outcome.check(
        kept[1] <= HO_ROUNDS / 4 && shared[1] <= HO_ROUNDS / 4,
        format_args!(
            "a waker that went on kept the thread it woke {} times in {HO_ROUNDS}, which ran on \
             the waker's CPU {} times",
            kept[1], shared[1]
        ),
    );
    outcome.finish(format_args!(
        "two threads that take turns shared a CPU in {} of {HO_ROUNDS} rounds, kept by their \
         wakers {} times; while one went on, the other was kept {} times and let go {}, and ran \
         beside it in {} rounds; then they shared a CPU in {} rounds again, kept {} times",
        shared[0],
        kept[0],
        kept[1],
        let_go[1],
        HO_ROUNDS - shared[1],
        shared[2],
        kept[2]
    ));
}

// ---- lockdep ----

static LD_A: SpinLock<u32> = SpinLock::new(0);
static LD_B: SpinLock<u32> = SpinLock::new(0);
static LD_MA: Mutex<u32> = Mutex::new(0);
static LD_MB: Mutex<u32> = Mutex::new(0);
static LD_S: SpinLock<u32> = SpinLock::new(0);
static LD_M: Mutex<u32> = Mutex::new(0);

/// Takes two locks in the order `which` says.
fn lock_pair(which: usize) {
    match which {
        0 => {
            let mut a = LD_A.lock();
            let mut b = LD_B.lock();
            *a += 1;
            *b += 1;
        }
        1 => {
            let mut b = LD_B.lock();
            let mut a = LD_A.lock();
            *a += 1;
            *b += 1;
        }
        2 => {
            let mut a = LD_MA.lock();
            let mut b = LD_MB.lock();
            *a += 1;
            *b += 1;
        }
        3 => {
            let mut b = LD_MB.lock();
            let mut a = LD_MA.lock();
            *a += 1;
            *b += 1;
        }
        _ => {
            let mut spin = LD_S.lock();
            let mut mutex = LD_M.lock();
            *spin += 1;
            *mutex += 1;
        }
    }
}

/// Runs `lock_pair` for each of `steps`, one thread after the other, and
/// returns the reports the checker made and its last problem.
fn seeded(steps: &[usize]) -> Option<(u32, Option<Problem>)> {
    let before = sched::lockdep_reports();
    for &step in steps {
        let mut crew = Crew::new();
        let thread = crew.spawn("lockdep", lock_pair, step, Options::new())?;
        sched::join(&thread);
        crew.join();
    }
    Some((sched::lockdep_reports() - before, sched::lockdep_last_problem()))
}

/// `selftest=lockdep`.
pub fn lockdep() {
    let mut outcome = Outcome::new("lockdep");
    sched::set_lockdep_expecting(true);
    let cases: [(&[usize], Problem, &str); 3] = [
        (&[0, 1], Problem::Inversion, "an AB-BA deadlock between spin locks"),
        (&[2, 3], Problem::Inversion, "an AB-BA deadlock between mutexes"),
        (&[4], Problem::SleepInAtomic, "a mutex taken under a spin lock"),
    ];
    for (steps, problem, what) in cases {
        info!("selftest lockdep: seeding {what}; the lock checker should report it");
        match seeded(steps) {
            Some((1, Some(found))) if found == problem => {}
            Some((reports, found)) => outcome.fail(format_args!(
                "seeding {what} made {reports} reports (last: {found:?}), not one {problem:?}"
            )),
            None => outcome.fail(format_args!("could not start the threads for {what}")),
        }
    }
    sched::set_lockdep_expecting(false);
    outcome.finish(format_args!(
        "the lock checker caught an AB-BA deadlock between spin locks and one between mutexes, \
         each half in its own thread, and a mutex taken under a spin lock"
    ));
}

// ---- rcu ----

const RCU_ROUNDS: u64 = 100;
static RCU_CURRENT: AtomicUsize = AtomicUsize::new(0);
static RCU_ALIVE: [AtomicBool; 2] = [AtomicBool::new(true), AtomicBool::new(false)];
static RCU_BAD: AtomicU64 = AtomicU64::new(0);
static RCU_READS: AtomicU64 = AtomicU64::new(0);
/// Objects retired by deferred calls, then the one readers reach now.
const RCU_DEFERRED: u64 = 1000;
static RCU_OBJECT: core::sync::atomic::AtomicPtr<Retired> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
static RCU_FREED: AtomicU64 = AtomicU64::new(0);

/// An object readers reach through `RCU_OBJECT`, freed by a deferred call.
struct Retired {
    alive: AtomicBool,
    deferred: radix_sync::rcu::Deferred,
}

/// The deferred call: marks the object dead, as readers check, and frees
/// it.
#[allow(unsafe_code)]
unsafe fn retire(item: core::ptr::NonNull<radix_sync::rcu::Deferred>) {
    let offset = core::mem::offset_of!(Retired, deferred);
    let object = item.as_ptr().wrapping_byte_sub(offset).cast::<Retired>();
    // SAFETY: `object` came from `Box::into_raw` (`rcu_defers`), and this
    // call is its last use.
    let object = unsafe { alloc::boxed::Box::from_raw_in(object, HEAP.with(Flags::MAY_SLEEP)) };
    object.alive.store(false, Ordering::Release);
    drop(object);
    RCU_FREED.fetch_add(1, Ordering::Relaxed);
}

fn rcu_reader(_: usize) {
    let mut sections = 0u64;
    while !STOP.load(Ordering::Relaxed) {
        {
            let _reading = radix_sync::rcu::read_lock();
            let slot = RCU_CURRENT.load(Ordering::Acquire);
            let object = RCU_OBJECT.load(Ordering::Acquire);
            for _ in 0..64 {
                if !RCU_ALIVE[slot].load(Ordering::Acquire) {
                    RCU_BAD.fetch_add(1, Ordering::Relaxed);
                    break;
                }
                // SAFETY: a read section holds off the deferred call that
                // frees it, which retires it first.
                #[allow(unsafe_code)]
                if !object.is_null() && !unsafe { &*object }.alive.load(Ordering::Acquire) {
                    RCU_BAD.fetch_add(1, Ordering::Relaxed);
                    break;
                }
                core::hint::spin_loop();
            }
        }
        sections += 1;
        if sections.is_multiple_of(16) {
            sched::yield_now();
        }
    }
    RCU_READS.fetch_add(sections, Ordering::Relaxed);
}

/// Replaces the readers' object `RCU_DEFERRED` times, each old one freed
/// by a deferred call, then waits (up to 10 s) for the calls; gives how
/// many ran.
#[allow(unsafe_code)]
fn rcu_defers() -> u64 {
    RCU_FREED.store(0, Ordering::Relaxed);
    let heap = HEAP.with(Flags::MAY_SLEEP);
    let mut made = 0;
    for round in 0..=RCU_DEFERRED {
        let next = if round < RCU_DEFERRED {
            let object = Retired {
                alive: AtomicBool::new(true),
                deferred: radix_sync::rcu::Deferred::new(retire),
            };
            match alloc::boxed::Box::try_new_in(object, heap) {
                Ok(object) => alloc::boxed::Box::into_raw_with_allocator(object).0,
                Err(_) => break,
            }
        } else {
            core::ptr::null_mut()
        };
        let old = RCU_OBJECT.swap(next, Ordering::AcqRel);
        if let Some(old) = core::ptr::NonNull::new(old) {
            // SAFETY: `old` is a live object no longer published, whose
            // `Deferred` is in no queue; `retire` frees it.
            unsafe { radix_sync::rcu::defer(core::ptr::NonNull::from(&(*old.as_ptr()).deferred)) };
            made += 1;
        }
        if round % 64 == 0 {
            sched::yield_now();
        }
    }
    let deadline = sched::now_ns() + 10_000_000_000;
    while RCU_FREED.load(Ordering::Relaxed) < made && sched::now_ns() < deadline {
        sched::sleep_ns(1_000_000);
    }
    RCU_FREED.load(Ordering::Relaxed)
}

/// `selftest=rcu`.
pub fn rcu() {
    let mut outcome = Outcome::new("rcu");
    let me = Arch::current_cpu();
    let others = sched::online().minus(&CpuSet::single(me));
    if others.is_empty() {
        warn!("selftest rcu: skipped; it needs two CPUs");
        return;
    }
    RCU_BAD.store(0, Ordering::Relaxed);
    RCU_READS.store(0, Ordering::Relaxed);
    let before = (sched::rcu::completed(), sched::now_ns());
    let mut crew = Crew::new();
    for cpu in others.iter() {
        crew.spawn("rcu-reader", rcu_reader, cpu, Options::new().pinned(cpu));
    }
    sched::sleep_ns(10_000_000);
    for _ in 0..RCU_ROUNDS {
        let old = RCU_CURRENT.load(Ordering::Acquire);
        let new = 1 - old;
        RCU_ALIVE[new].store(true, Ordering::Release);
        RCU_CURRENT.store(new, Ordering::Release);
        radix_sync::rcu::synchronize();
        // No reader can still be looking at the old one.
        RCU_ALIVE[old].store(false, Ordering::Release);
    }
    let deferred = rcu_defers();
    let elapsed = sched::now_ns() - before.1;
    let readers = crew.threads().len();
    let failed = crew.failed;
    crew.join();
    let grace_periods = sched::rcu::completed() - before.0;
    let (bad, reads) = (RCU_BAD.load(Ordering::Relaxed), RCU_READS.load(Ordering::Relaxed));
    outcome.check(!failed, format_args!("not every reader started"));
    outcome.check(bad == 0, format_args!("readers saw a retired object {bad} times"));
    outcome.check(reads > 0, format_args!("the readers read nothing"));
    outcome.check(
        deferred == RCU_DEFERRED,
        format_args!("only {deferred} of {RCU_DEFERRED} deferred calls ran"),
    );
    outcome.check(
        grace_periods >= RCU_ROUNDS,
        format_args!("{RCU_ROUNDS} synchronizations took only {grace_periods} grace periods"),
    );
    outcome.finish(format_args!(
        "{readers} readers on other CPUs made {reads} read sections while {RCU_ROUNDS} objects \
         were retired, and {RCU_DEFERRED} freed by deferred calls, none too early; \
         {grace_periods} grace periods in {} ms ({} us each on average)",
        elapsed / 1_000_000,
        sched::rcu::average_ns() / 1000
    ));
}

// ---- oom ----

/// The hog's block size: 2^3 pages, the largest the policy acts for.
const HOG_ORDER: u32 = 3;
static HOG_FAILED: AtomicBool = AtomicBool::new(false);
static HOG_STOPPED: AtomicBool = AtomicBool::new(false);
static HOG_PAGES: AtomicU64 = AtomicU64::new(0);
static RESTARTS: AtomicU32 = AtomicU32::new(0);
static RESTARTED: SpinLock<Option<ThreadRef>> = SpinLock::new(None);

/// Allocates blocks until an allocation fails, then gives them all back.
fn hog(_: usize) {
    let Some(me) = sched::current() else { return };
    let room = (FRAMES.free_pages() >> HOG_ORDER) as usize + 64;
    let mut blocks = Vec::new_in(kmalloc());
    if blocks.try_reserve_exact(room).is_err() {
        error!("selftest oom: no memory for the hog's list");
        return;
    }
    let pages = 1u64 << HOG_ORDER;
    while !me.should_stop() {
        let Ok(phys) = FRAMES.alloc(HOG_ORDER, Flags::MAY_SLEEP, Owner::Kernel) else {
            HOG_FAILED.store(true, Ordering::SeqCst);
            break;
        };
        if me.domain().charge(pages).is_err() || blocks.push_within_capacity(phys).is_err() {
            let _ = FRAMES.free(phys, HOG_ORDER, Owner::Kernel);
            break;
        }
    }
    HOG_STOPPED.store(me.should_stop(), Ordering::SeqCst);
    HOG_PAGES.store(blocks.len() as u64 * pages, Ordering::SeqCst);
    while let Some(phys) = blocks.pop() {
        let _ = FRAMES.free(phys, HOG_ORDER, Owner::Kernel);
        me.domain().uncharge(pages);
    }
}

/// Sleeps until asked to stop.
fn sleeper(_: usize) {
    while !sched::should_stop() {
        sched::sleep_ns(5_000_000);
    }
}

/// The supervisor of the test's service domain.
fn restart_service(domain: &DomainRef) {
    match sched::spawn("oom-service", sleeper, 0, Options::new().domain(domain.clone())) {
        Ok(thread) => {
            *RESTARTED.lock_irq() = Some(thread);
            RESTARTS.fetch_add(1, Ordering::SeqCst);
        }
        Err(err) => error!("selftest oom: could not restart the service: {err}"),
    }
}

/// Runs a hog in `domain` until it is stopped.
fn run_hog(domain: &DomainRef) -> Option<u64> {
    HOG_FAILED.store(false, Ordering::SeqCst);
    HOG_STOPPED.store(false, Ordering::SeqCst);
    let mut crew = Crew::new();
    let hog = crew.spawn("oom-hog", hog, 0, Options::new().domain(domain.clone()))?;
    sched::join(&hog);
    crew.join();
    Some(HOG_PAGES.load(Ordering::SeqCst))
}

/// `selftest=oom`.
pub fn oom() {
    let mut outcome = Outcome::new("oom");
    let root = domains::root();
    let app = |name, limit| {
        domains::create(
            name,
            &root,
            Settings { limit_pages: limit, ..Settings::new(OomClass::App) },
            None,
        )
    };

    // A domain's limit refuses charges with an error.
    let Ok(limited) = app("oom-limited", None) else {
        return outcome.fail(format_args!("could not make the domains"));
    };
    limited.set_limit_pages(Some(64));
    let mut crew = Crew::new();
    let mut made = 0;
    let refusal = loop {
        match sched::spawn("oom-limited", sleeper, 0, Options::new().domain(limited.clone())) {
            Ok(thread) => {
                made += 1;
                if crew.threads.push_within_capacity(thread).is_err() || made > 64 {
                    break None;
                }
            }
            Err(err) => break Some(err),
        }
    };
    crew.join();
    let expected = 64 / (STACK_PAGES as u64 + 1);
    outcome.check(
        refusal == Some(sched::SpawnError::OverLimit) && made == expected && limited.refused() == 1,
        format_args!(
            "a domain limited to 64 pages took {made} threads, not {expected}, then said {refusal:?}"
        ),
    );
    outcome.check(
        limited.usage_pages() == 0,
        format_args!("the limited domain still has {} pages charged", limited.usage_pages()),
    );
    // Its server goes on past the limit, up to the reserve, which nobody
    // else has any of.
    let refused = |pages, server| limited.charge_for(pages, server).is_err();
    let held = 64 + SERVER_RESERVE;
    let served = !refused(64, false)
        && refused(1, false)
        && !refused(SERVER_RESERVE, true)
        && refused(1, true)
        && limited.usage_pages() == held;
    // With the others' pages gone, the server's still fill the limit.
    limited.uncharge(64);
    let kept = refused(1, false) && !refused(1, true);
    // A server of a domain below has no part in this one's reserve.
    let below = Settings { limit_pages: Some(1), ..Settings::new(OomClass::App) };
    let above = match domains::create("oom-below", &limited, below, None) {
        Ok(below) => {
            let refused = below.charge_for(1, true).is_err();
            domains::remove(&below);
            refused
        }
        Err(_) => false,
    };
    limited.uncharge(SERVER_RESERVE + 1);
    outcome.check(
        served && kept && above && limited.usage_pages() == 0,
        format_args!(
            "a domain's reserve for its server: within it {served}, the server's alone {kept}, \
             not for a domain below {above}, {} pages left",
            limited.usage_pages()
        ),
    );
    domains::remove(&limited);

    // The stopping mark and the thread count move together: a stop leaves
    // an empty domain without a supervisor alone; once it has marked one,
    // no thread joins, and its last thread to leave clears the mark.
    let Ok(machine) = app("oom-state", None) else {
        return outcome.fail(format_args!("could not make the domains"));
    };
    machine.set_stopping(true, false);
    let empty_left = !machine.is_stopping();
    let first = sched::spawn("oom-state", sleeper, 0, Options::new().domain(machine.clone()));
    machine.set_stopping(true, false);
    let refused = sched::spawn("oom-state", sleeper, 0, Options::new().domain(machine.clone()));
    let refused = refused.err();
    if let Ok(first) = &first {
        first.request_stop();
        sched::wake(first);
        sched::join(first);
    }
    let cleared = wait_for(|| !machine.is_stopping() && machine.threads() == 0);
    let again = sched::spawn("oom-state", sleeper, 0, Options::new().domain(machine.clone()));
    if let Ok(again) = &again {
        again.request_stop();
        sched::wake(again);
        sched::join(again);
    }
    outcome.check(
        empty_left
            && first.is_ok()
            && refused == Some(sched::SpawnError::Stopping)
            && cleared
            && again.is_ok(),
        format_args!(
            "a stopped domain: left alone while empty {empty_left}, refused a thread with \
             {refused:?}, took threads again {cleared} {}",
            again.is_ok()
        ),
    );
    // Their stacks go back when the reaper has freed them.
    drop((first, again));
    outcome.check(
        wait_for(|| machine.usage_pages() == 0),
        format_args!("the stopped domain still has {} pages charged", machine.usage_pages()),
    );
    domains::remove(&machine);

    // Out of memory: the app goes first.
    let free_before = FRAMES.free_pages();
    let service = domains::create(
        "oom-service",
        &root,
        Settings { supervisor: Some(restart_service), ..Settings::new(OomClass::Service) },
        None,
    );
    // The app's domain is made the way programs will get theirs: as a
    // kernel object behind a capability.
    let Ok(space) = crate::caps::store().and_then(|store| store.create_space(4)) else {
        return outcome.fail(format_args!("could not make a capability space"));
    };
    let slot = SlotRef::new(space, 0);
    let apps = crate::caps::create_domain(slot, &root, "oom-app", Settings::new(OomClass::App));
    let (Ok(apps), Ok(service)) = (apps, service) else {
        let _ = crate::caps::destroy_space(space);
        return outcome.fail(format_args!("could not make the domains"));
    };
    let named = crate::caps::domain_at(slot, Rights::READ);
    outcome.check(
        named.is_ok_and(|named| DomainRef::ptr_eq(&named, &apps)),
        format_args!("the domain capability does not name the domain it made"),
    );
    let first_service =
        sched::spawn("oom-service", sleeper, 0, Options::new().domain(service.clone()));
    let Ok(first_service) = first_service else {
        return outcome.fail(format_args!("could not start the service"));
    };
    info!("selftest oom: an app runs the machine out of memory");
    let hogged = run_hog(&apps);
    outcome.check(
        hogged.is_some() && HOG_FAILED.load(Ordering::SeqCst) && HOG_STOPPED.load(Ordering::SeqCst),
        format_args!("the app's hog was not stopped when memory ran out"),
    );
    outcome.check(
        apps.oom_stops() == 1 && service.oom_stops() == 0 && !first_service.should_stop(),
        format_args!(
            "the app was stopped {} times and the service {} times, not once and never",
            apps.oom_stops(),
            service.oom_stops()
        ),
    );

    // Then a service hogs, with another app around: the app goes, then the
    // service, which its supervisor restarts.
    let Ok(other_app) = app("oom-app2", None) else {
        return outcome.fail(format_args!("could not make the domains"));
    };
    let bystander = sched::spawn("oom-app2", sleeper, 0, Options::new().domain(other_app.clone()));
    info!("selftest oom: a service runs the machine out of memory while another app runs");
    let hogged_again = run_hog(&service);
    if let Ok(bystander) = &bystander {
        sched::join(bystander);
    }
    sched::join(&first_service);
    outcome.check(
        hogged_again.is_some() && HOG_STOPPED.load(Ordering::SeqCst),
        format_args!("the service's hog was not stopped when memory ran out"),
    );
    outcome.check(
        other_app.oom_stops() == 1 && service.oom_stops() == 1,
        format_args!(
            "the other app was stopped {} times and the service {} times, not once each",
            other_app.oom_stops(),
            service.oom_stops()
        ),
    );
    let restarted = wait_for(|| RESTARTS.load(Ordering::SeqCst) > 0);
    outcome.check(restarted, format_args!("the supervisor did not restart the service"));

    // No system thread was asked to stop, and the memory came back.
    let mut touched = 0;
    sched::for_each_thread(|thread| {
        if thread.domain().class() == OomClass::System && thread.should_stop() {
            touched += 1;
        }
    });
    outcome.check(touched == 0, format_args!("{touched} system threads were asked to stop"));
    let free_after = FRAMES.free_pages();
    outcome.check(
        free_after + 1024 >= free_before,
        format_args!("{} pages did not come back", free_before - free_after),
    );

    let restarted = RESTARTED.lock_irq().take();
    if let Some(thread) = restarted {
        thread.request_stop();
        sched::wake(&thread);
        sched::join(&thread);
    }
    for domain in [&other_app, &service] {
        domains::remove(domain);
    }
    // A domain whose last capability is deleted leaves the table with its
    // last thread, so that the policy finds it until then.
    let listed = || {
        let mut listed = false;
        domains::for_each(|domain| listed |= DomainRef::ptr_eq(domain, &apps));
        listed
    };
    let last = sched::spawn("oom-last", sleeper, 0, Options::new().domain(apps.clone()));
    let destroyed = crate::caps::destroy_space(space);
    let kept = listed();
    if let Ok(last) = &last {
        last.request_stop();
        sched::wake(last);
        sched::join(last);
    }
    let gone = wait_for(|| !listed());
    outcome.check(
        last.is_ok() && destroyed.is_ok() && kept && gone,
        format_args!(
            "the app's domain without a capability: in the table with a thread {kept}, gone \
             after it {gone}"
        ),
    );
    outcome.finish(format_args!(
        "a 64-page domain refused its {}th thread; out of memory, the policy stopped the app \
         holding {} pages, then an idle app before the service holding {} pages, which its \
         supervisor restarted; no system thread was touched",
        expected + 1,
        hogged.unwrap_or(0),
        hogged_again.unwrap_or(0)
    ));
}
