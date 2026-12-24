// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's thread pools (sections 38.2 and 38.3 of the design, ADR 1028).
//!
//! - **The CPU pool** runs work that computes: `spawn_compute` tasks, the
//!   pieces of `dukui::par` loops and of a frame. It runs at most as many
//!   jobs of `UserInitiated` and above as the app may use CPUs, and apart
//!   from them as many again of `Utility` and below.
//! - **The blocking pool** runs work that waits in the kernel:
//!   `spawn_blocking` tasks on the app's 64 threads, and DukUI's own
//!   writes and reads on a reserve of 8 the app's work never takes.
//! - **The async runtime** runs `spawn`'s futures: tokio, made on the
//!   first spawn, with one thread, or two at eight CPUs or more.
//!
//! Each pool keeps a set of threads for each scheduling class: nice 0 for
//! `Interactive` and `UserInitiated`, nice 5 for `Utility`, and the idle
//! class for `Background`. A thread takes its class once, as it starts,
//! and keeps it, since no thread may raise its class (ADR 0074); the
//! keeper makes every pool thread so that each starts from the class the
//! program started in. A raise of a job that something more urgent waits
//! on moves it while it is queued; a job running keeps its class.

mod cpu;
mod engine;
mod keeper;
#[cfg(test)]
mod stress;
#[cfg(test)]
mod tests;
pub(crate) mod work;

use std::cell::Cell;
use std::future::Future;
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub(crate) use cpu::{BlockingKind, BlockingRules, CpuRules};
pub(crate) use engine::{Engine, Job, JobId};
use keeper::Keeper;
pub(crate) use work::run_loop;

use crate::{Priority, log};

/// A scheduling class, which a pool thread takes once and keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// The class a program starts in (nice 0): `Interactive` and
    /// `UserInitiated`.
    Normal,
    /// Nice 5: `Utility`.
    Utility,
    /// The idle class (`SCHED_IDLE`), or nice 19 where it is refused:
    /// `Background`.
    Idle,
}

impl Class {
    pub(crate) const ALL: [Class; 3] = [Class::Normal, Class::Utility, Class::Idle];

    /// The class whose threads run work at `priority`.
    fn of(priority: Priority) -> Class {
        match priority {
            Priority::Interactive | Priority::UserInitiated => Class::Normal,
            Priority::Utility => Class::Utility,
            Priority::Background => Class::Idle,
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    /// The priorities whose jobs this class's threads run, most urgent
    /// first.
    fn priorities(self) -> &'static [Priority] {
        match self {
            Class::Normal => &[Priority::Interactive, Priority::UserInitiated],
            Class::Utility => &[Priority::Utility],
            Class::Idle => &[Priority::Background],
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Class::Normal => "normal",
            Class::Utility => "utility",
            Class::Idle => "idle",
        }
    }

    /// Puts the calling thread, which the keeper made, in this class.
    fn enter(self) {
        use sysapi::process::{Policy, Who, set_policy, set_priority};
        let refused = match self {
            Class::Normal => None,
            Class::Utility => set_priority(Who::Process(0), 5).err(),
            Class::Idle => {
                set_policy(Policy::Idle).or_else(|_| set_priority(Who::Process(0), 19)).err()
            }
        };
        if let Some(error) = refused {
            log::debug(format_args!(
                "a pool thread for the {} class keeps its maker's class: {error}",
                self.name()
            ));
        }
    }
}

/// What a thread does for DukUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// The UI thread, or a thread DukUI did not make.
    Other,
    Cpu,
    Blocking,
    Async,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::Other => "other",
            Role::Cpu => "CPU",
            Role::Blocking => "blocking",
            Role::Async => "async",
        }
    }
}

thread_local! {
    /// The role of this thread, and the priority of the work it runs now.
    static ROLE: Cell<Option<(Role, Priority)>> = const { Cell::new(None) };
    /// The size the CPU pool takes for this thread's loops, in tests.
    static WORKERS: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Runs `work` as a thread of `role` running work at `priority`.
pub(crate) fn with_role<T>(role: Role, priority: Priority, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<(Role, Priority)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ROLE.set(self.0);
        }
    }
    let _restore = Restore(ROLE.replace(Some((role, priority))));
    work()
}

/// The calling thread's role.
pub(crate) fn role() -> Role {
    ROLE.get().map_or(Role::Other, |(role, _)| role)
}

/// The priority of the work the calling thread runs: a pool job's or a
/// task's; `Interactive` on the UI thread; `UserInitiated` on a thread
/// DukUI did not make.
pub(crate) fn priority() -> Priority {
    match ROLE.get() {
        Some((_, priority)) => priority,
        None if crate::context::is_running() => Priority::Interactive,
        None => Priority::UserInitiated,
    }
}

/// The pools, made at their first use.
pub(crate) struct Pools {
    pub(crate) cpu: Arc<Engine<CpuRules>>,
    pub(crate) blocking: Arc<Engine<BlockingRules>>,
    keeper: Keeper,
}

/// How long a blocking thread waits for a job before it ends.
const BLOCKING_IDLE_END: Duration = Duration::from_secs(10);

static POOLS: OnceLock<Pools> = OnceLock::new();

/// The pools. The first call makes them and their keeper, which takes the
/// calling thread's class: the runtime makes that call on the UI thread.
pub(crate) fn pools() -> &'static Pools {
    POOLS.get_or_init(|| Pools::start(cpu_count(), true))
}

impl Pools {
    /// Pools for `cpus` CPUs, with a keeper that follows the CPU set when
    /// `follow`.
    fn start(cpus: usize, follow: bool) -> Pools {
        Pools::start_with(cpus, follow, BLOCKING_IDLE_END)
    }

    /// As `start`, with the blocking pool's threads ending after
    /// `blocking_idle_end` without a job.
    fn start_with(cpus: usize, follow: bool, blocking_idle_end: Duration) -> Pools {
        let (keeper, orders) = Keeper::channel();
        let cpu = Engine::new(Role::Cpu, None, follow, CpuRules::new(cpus), keeper.clone());
        let blocking = Engine::new(
            Role::Blocking,
            Some(blocking_idle_end),
            false,
            BlockingRules::default(),
            keeper.clone(),
        );
        keeper::start(orders, Arc::clone(&cpu));
        Pools { cpu, blocking, keeper }
    }
}

/// What a pool does now, as the inspector shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Load {
    /// The threads alive in each of [`Class::ALL`].
    pub(crate) threads: [usize; 3],
    /// The jobs running, and those that wait for a thread or a cap.
    pub(crate) running: usize,
    pub(crate) queued: usize,
}

/// What each pool does now, by its name.
pub(crate) fn loads() -> [(&'static str, Load); 2] {
    let pools = pools();
    [("cpu", pools.cpu.load()), ("blocking", pools.blocking.load())]
}

/// The CPU pool's size, which a parallel loop cuts its work for: the CPUs
/// the app may use (section 38.2).
pub(crate) fn workers() -> usize {
    WORKERS.get().unwrap_or_else(|| pools().cpu.read(CpuRules::allowed))
}

/// Runs `work` with loops on this thread taking the CPU pool's size as
/// `workers`, as `dukui::testing::with_workers` does.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn with_workers<T>(workers: usize, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            WORKERS.set(self.0);
        }
    }
    let _restore = Restore(WORKERS.replace(Some(workers.max(1))));
    work()
}

/// Runs `future` on the async runtime.
pub(crate) fn spawn_async(future: impl Future<Output = ()> + Send + 'static) {
    drop(async_runtime().spawn(future));
}

fn async_runtime() -> &'static tokio::runtime::Runtime {
    static ASYNC: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    ASYNC.get_or_init(|| {
        // Built on the keeper, so its threads start in the program's class.
        let (send, built) = mpsc::channel();
        pools().keeper.call(Box::new(move || {
            let threads = if cpu_count() >= 8 { 2 } else { 1 };
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(threads)
                .thread_name("dukui async")
                .enable_all()
                .build();
            // The caller waits on the other end until this send.
            let _ = send.send(runtime);
        }));
        match built.recv() {
            Ok(Ok(runtime)) => runtime,
            Ok(Err(error)) => panic!("DukUI could not start its async runtime: {error}"),
            Err(_) => panic!("DukUI's pools' keeper ended"),
        }
    })
}

/// The CPUs the calling thread may run on: its CPU mask (ADR 1028).
/// Radix tells a program nothing of which CPUs share a core, so this
/// counts CPUs, not cores, until sysapi gives the topology.
pub(crate) fn cpu_count() -> usize {
    #[cfg(feature = "measure")]
    if let Some(cpus) = crate::measure::pool_cpus() {
        return cpus;
    }
    sysapi::process::allowed_cpus()
        .ok()
        .map(|cpus| cpus.len())
        .filter(|&cpus| cpus > 0)
        .or_else(|| std::thread::available_parallelism().ok().map(std::num::NonZero::get))
        .unwrap_or(1)
}

/// The CPU time the calling thread has used, where the system tells it:
/// Linux. Radix has no thread clock yet, so the debug lines that need it
/// say nothing there.
fn thread_cpu() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    {
        Some(Duration::from_nanos(sysapi::linux::thread_cpu_ns()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
