// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How `delete`, `kill` and a `create` that failed end a container, and
//! know that it has ended before they say so or remove its state folder.
//!
//! The keeper ends its container when it is asked to stop: it stops the
//! domain and ends itself. One that does not answer or does not end is
//! killed. The kernel lets this program signal its own domain's processes,
//! the keeper among them, and not the container's: when the keeper goes,
//! linuxd ends every other process of the container's domain, which is its
//! own, and then itself (linuxd(8)). The signals sent here to process 1
//! and to what is in the domain reach them only from above them in the
//! tree, as `hull run` is once it adopts process 1.
//!
//! Only what is proved to be the container's is signaled or waited for: a
//! process by its number and when it was made, a domain by what the kernel
//! tells it by ([`State::domain_id`]), never by a path another container
//! may share. A state without them names nothing here.
//!
//! When something is left, the failure names each process by its machine
//! number, which `ps` shows, and `state.json` stays, so that the container
//! can be deleted again.

use std::io;
use std::time::{Duration, Instant};

use super::state::State;
use crate::proc::{self, Process};
use crate::util::strip_os_error;

/// How long the processes have to end, once they were asked to and again
/// once they were killed.
pub const END: Duration = Duration::from_secs(10);
/// How long to wait between two looks at what still lives.
const LOOK: Duration = Duration::from_millis(20);

/// The machine's processes, as the end of a container asks after them.
pub trait Processes {
    /// Whether process `number`, made at `started`, is there and has not
    /// ended.
    fn alive(&self, number: u64, started: u64) -> bool;
    /// Kills process `number`.
    fn kill(&self, number: u64) -> io::Result<()>;
    /// The processes that have not ended of the resource domain the kernel
    /// tells by `domain_id`, none for an empty one. Nothing in a container
    /// makes domains below its own.
    fn within(&self, domain_id: &str) -> Vec<u64>;
}

/// Whether process `number` that was made at `started`, as a state tells
/// of it, is there and has not ended. A `started` of 0 is no process's.
#[must_use]
pub fn lives(number: u64, started: u64) -> bool {
    proc::process(number).is_ok_and(|process| made_at(&process, started))
}

/// Whether `process` is the one that was made at `started`, and has not
/// ended.
fn made_at(process: &Process, started: u64) -> bool {
    started != 0 && process.started_ns == started && !process.zombie()
}

/// The numbers of those of `processes` that are in the domain the kernel
/// tells by `domain_id` and have not ended.
fn in_domain<'a>(processes: impl IntoIterator<Item = &'a Process>, domain_id: &str) -> Vec<u64> {
    let own = |process: &&Process| {
        !domain_id.is_empty() && process.domain_id == domain_id && !process.zombie()
    };
    processes.into_iter().filter(own).map(|process| process.number).collect()
}

/// The kernel's.
pub struct Machine;

impl Processes for Machine {
    fn alive(&self, number: u64, started: u64) -> bool {
        lives(number, started)
    }

    fn kill(&self, number: u64) -> io::Result<()> {
        let pid = libc::pid_t::try_from(number).map_err(io::Error::other)?;
        sysapi::process::kill(pid, libc::SIGKILL)
    }

    fn within(&self, domain_id: &str) -> Vec<u64> {
        in_domain(&proc::processes().unwrap_or_default(), domain_id)
    }
}

/// Sees the container `state` tells of to its end, once its keeper was
/// asked to stop it and gave the answer `stopped`: kills the keeper if it
/// refused or does not end in `time`, then what is left of the container,
/// with `time` for each to end in.
///
/// # Errors
///
/// What still lives, and what the keeper or the kernel said. A keeper that
/// refused and that `state` does not tell apart from other processes is
/// left alone, and so is its container.
pub fn end(
    state: &State,
    stopped: &Result<(), Option<String>>,
    processes: &dyn Processes,
    time: Duration,
) -> Result<(), String> {
    let named = || {
        let known = [
            ("its keeper", state.keeper, state.keeper_started),
            ("process 1", state.pid, state.pid_started),
        ];
        known
            .into_iter()
            .map(|(what, number, started)| (what, u64::from(number), started))
            .filter(|&(_, number, started)| processes.alive(number, started))
            .map(|(what, number, _)| (what, number))
            .collect()
    };
    let rest = || {
        let within = processes.within(&state.domain_id);
        within.into_iter().map(|number| ("a process of its domain", number)).collect()
    };
    let mut why = String::new();
    if let Err(Some(said)) = stopped {
        if state.keeper_started == 0 {
            return Err(format!("container {} has not ended: its keeper: {said}", state.id));
        }
        why = format!(": {said}");
    } else if gone(&named, time) && stopped.is_ok() {
        return Ok(());
    }
    // Process 1 before the rest, as linuxd, among them, answers for it
    // until it has gone.
    for left in [&named as &dyn Fn() -> Vec<(&'static str, u64)>, &rest] {
        for (_, number) in left() {
            if let Err(error) = processes.kill(number) {
                why = format!(": {}", strip_os_error(&error));
            }
        }
        if !gone(left, time) {
            let left: Vec<String> =
                left().iter().map(|(what, number)| format!("{what} ({number})")).collect();
            let left = left.join(" and ");
            return Err(format!("container {} has not ended: {left} still runs{why}", state.id));
        }
    }
    Ok(())
}

/// Whether `left` is empty within `time`.
fn gone(left: &dyn Fn() -> Vec<(&'static str, u64)>, time: Duration) -> bool {
    let began = Instant::now();
    loop {
        if left().is_empty() {
            return true;
        }
        if began.elapsed() >= time {
            return false;
        }
        std::thread::sleep(LOOK.min(time));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    const KEEPER: u64 = 40;
    const LINUXD: u64 = 41;
    const FIRST: u64 = 42;
    const DOMAIN: &str = "7-1";
    const TIME: Duration = Duration::from_millis(5);

    /// Processes that live until they are killed, by number, with whether
    /// this one may signal them.
    #[derive(Default)]
    struct Fake {
        live: RefCell<BTreeMap<u64, (Process, bool)>>,
        killed: RefCell<Vec<u64>>,
        /// Whether linuxd ends the domain's processes when the keeper goes.
        linuxd_ends: bool,
    }

    /// Process `number` of the container: made at ten times its number, as
    /// [`state`] has it, in the container's domain.
    fn own(number: u64) -> Process {
        Process {
            number,
            started_ns: number * 10,
            run: "sleeping".into(),
            domain_path: "people/alice/web".into(),
            domain_id: DOMAIN.into(),
            ..Process::default()
        }
    }

    /// One of another container, whose domain has the same path.
    fn others(number: u64) -> Process {
        Process { started_ns: number * 10 + 1, domain_id: "8-1".into(), ..own(number) }
    }

    impl Fake {
        fn of(live: &[(u64, bool)], linuxd_ends: bool) -> Fake {
            Fake::with(live.iter().map(|&(number, may)| (own(number), may)), linuxd_ends)
        }

        fn with(live: impl IntoIterator<Item = (Process, bool)>, linuxd_ends: bool) -> Fake {
            let live = live.into_iter().map(|(process, may)| (process.number, (process, may)));
            Fake { live: RefCell::new(live.collect()), linuxd_ends, ..Fake::default() }
        }

        fn has(&self, number: u64) -> bool {
            self.live.borrow().contains_key(&number)
        }
    }

    impl Processes for Fake {
        fn alive(&self, number: u64, started: u64) -> bool {
            self.live.borrow().get(&number).is_some_and(|(process, _)| made_at(process, started))
        }

        fn kill(&self, number: u64) -> io::Result<()> {
            self.killed.borrow_mut().push(number);
            let mut live = self.live.borrow_mut();
            if live.get(&number).is_some_and(|&(_, may)| !may) {
                return Err(io::Error::from_raw_os_error(libc::EPERM));
            }
            live.remove(&number);
            if number == KEEPER && self.linuxd_ends && live.contains_key(&LINUXD) {
                live.clear();
            }
            Ok(())
        }

        fn within(&self, domain_id: &str) -> Vec<u64> {
            let live = self.live.borrow();
            let below = live.values().map(|(process, _)| process);
            in_domain(below.filter(|process| process.number != KEEPER), domain_id)
        }
    }

    fn state() -> State {
        serde_json::from_value(serde_json::json!({
            "ociVersion": "1.3.0", "id": "web", "pid": FIRST, "status": "running",
            "bundle": "/b", "rootfs": "/b/rootfs", "created": "2026-12-01T00:00:00Z",
            "owner": "alice", "keeper": KEEPER, "domain": "people/alice/web",
            "configDigest": "sha256:00", "pidStarted": FIRST * 10,
            "keeperStarted": KEEPER * 10, "domainId": DOMAIN
        }))
        .unwrap()
    }

    #[test]
    fn a_container_its_keeper_stopped_is_ended_and_nothing_is_killed() {
        let machine = Fake::default();
        assert_eq!(end(&state(), &Ok(()), &machine, TIME), Ok(()));
        assert!(machine.killed.borrow().is_empty());
    }

    #[test]
    fn a_keeper_that_does_not_answer_or_end_is_killed_and_linuxd_ends_the_rest() {
        for stopped in [Ok(()), Err(None), Err(Some("no answer in 30 s".to_string()))] {
            let live = [(KEEPER, true), (LINUXD, true), (FIRST, false)];
            let machine = Fake::of(&live, true);
            assert_eq!(end(&state(), &stopped, &machine, TIME), Ok(()), "{stopped:?}");
            // Never linuxd before process 1 has gone.
            assert_eq!(*machine.killed.borrow(), [KEEPER, FIRST], "{stopped:?}");
        }
    }

    #[test]
    fn a_process_1_that_outlives_its_keeper_is_no_ended_container() {
        let machine = Fake::of(&[(LINUXD, false), (FIRST, false)], false);
        let why = end(&state(), &Err(None), &machine, TIME).unwrap_err();
        assert_eq!(
            why,
            "container web has not ended: process 1 (42) still runs: Operation not permitted"
        );
        assert!(machine.has(FIRST));
    }

    #[test]
    fn another_containers_processes_are_not_touched_or_waited_for() {
        let unknown =
            State { keeper_started: 0, pid_started: 0, domain_id: String::new(), ..state() };
        // One that made no keeper, one of the same numbers and the same
        // domain's path as the other's, and one that tells none of them.
        let states = [State { keeper: 0, pid: 0, ..unknown.clone() }, state(), unknown];
        for state in states {
            for stopped in [Ok(()), Err(None)] {
                let machine =
                    Fake::with([KEEPER, FIRST, 50].map(|number| (others(number), true)), false);
                assert_eq!(end(&state, &stopped, &machine, Duration::MAX), Ok(()), "{state:?}");
                assert!(machine.killed.borrow().is_empty(), "{state:?}");
            }
        }
    }

    #[test]
    fn a_keeper_that_refuses_and_is_not_told_from_others_is_left() {
        let state = State { keeper_started: 0, ..state() };
        let machine = Fake::of(&[(KEEPER, true)], false);
        let refused = Err(Some("no answer in 30 s".to_string()));
        assert_eq!(
            end(&state, &refused, &machine, TIME),
            Err("container web has not ended: its keeper: no answer in 30 s".into())
        );
        assert!(machine.killed.borrow().is_empty());
    }

    #[test]
    fn a_process_that_has_ended_does_not_live() {
        let ended = Process { run: "zombie".into(), ..own(FIRST) };
        assert!(made_at(&own(FIRST), FIRST * 10) && !made_at(&ended, FIRST * 10));
        assert!(!made_at(&Process::default(), 0));
        assert_eq!(in_domain(&[own(FIRST), ended, others(50)], DOMAIN), [FIRST]);
        assert!(in_domain(&[Process { domain_id: String::new(), ..own(1) }], "").is_empty());
    }

    #[test]
    fn what_is_left_in_the_domain_is_ended_too() {
        let machine = Fake::of(&[(FIRST, true), (50, true)], false);
        assert_eq!(end(&state(), &Err(None), &machine, TIME), Ok(()));
        assert_eq!(*machine.killed.borrow(), [FIRST, 50]);
        let machine = Fake::of(&[(50, false)], false);
        let why = end(&state(), &Err(None), &machine, TIME).unwrap_err();
        assert!(
            why.contains("a process of its domain (50) still runs: Operation not permitted"),
            "{why}"
        );
    }
}
