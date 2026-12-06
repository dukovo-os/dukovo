// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The container's health check timer (ADR 0636).
//!
//! On Linux systemd runs a container's health checks: Podman's
//! `createTimer` makes a transient timer that starts `podman healthcheck
//! run` an interval after the last check ended (`--on-unit-inactive`),
//! `startTimer` runs a check at once, and `removeTransientFiles` takes the
//! timer away. Dukovo has no systemd, so the monitor, which lives exactly as
//! long as the container, keeps that timer. Podman names the command that
//! runs one check on the monitor's command line (`--healthcheck-command`
//! and its `--healthcheck-command-arg`s) and sets, starts and stops the
//! timer with lines on the `ctl` fifo ([`super::attach::CtlMessage`]).
//!
//! [`HealthTimer`] decides when a check runs; the session loop starts the
//! command and says when its process ended. One check runs at a time. A
//! start that comes while a check runs, as when a startup check that passed
//! has Podman swap the startup timer for the regular one, runs the next
//! check as soon as that one ends, where systemd would restart the check's
//! unit. A timer that stops lets a check that runs finish.

use std::time::{Duration, Instant};

use sysapi::Pid;

/// The timer Podman set last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Timer {
    /// How long after a check ends the next one starts.
    every: Duration,
    /// Whether it is the startup check's timer.
    startup: bool,
    /// Whether Podman started it, after which it runs checks.
    started: bool,
    /// When the next check starts; `None` while one runs.
    due: Option<Instant>,
}

/// When the container's health checks run.
#[derive(Debug, Default)]
pub struct HealthTimer {
    timer: Option<Timer>,
    /// The process of the check that runs.
    running: Option<Pid>,
    /// Whether a start came while a check ran.
    again: bool,
}

impl HealthTimer {
    /// Sets a timer that runs a check `every` so long after the last one
    /// ended, the startup check's when `startup` says so, in place of any
    /// timer before. It runs nothing until it is started.
    pub fn set(&mut self, every: Duration, startup: bool) {
        self.timer = Some(Timer { every, startup, started: false, due: None });
        self.again = false;
    }

    /// Starts the timer: a check runs now, or when the one that runs ends.
    pub fn start(&mut self, now: Instant) {
        let Some(timer) = &mut self.timer else { return };
        timer.started = true;
        if self.running.is_some() {
            self.again = true;
        } else {
            timer.due = Some(now);
        }
    }

    /// Takes the timer away if it is the startup one when `startup` says
    /// so, or the regular one when it does not: Podman stops the old timer
    /// after it set the new one.
    pub fn stop(&mut self, startup: bool) {
        if self.timer.is_some_and(|timer| timer.startup == startup) {
            self.timer = None;
            self.again = false;
        }
    }

    /// When the next check starts, while none runs.
    pub fn next(&self) -> Option<Instant> {
        if self.running.is_some() {
            return None;
        }
        self.timer.and_then(|timer| timer.due)
    }

    /// Whether a check is to start at `now`.
    pub fn due(&self, now: Instant) -> bool {
        self.next().is_some_and(|due| due <= now)
    }

    /// The check started as process `pid`.
    pub fn started(&mut self, pid: Pid) {
        self.running = Some(pid);
        if let Some(timer) = &mut self.timer {
            timer.due = None;
        }
    }

    /// The check could not start at `now`; the timer tries again an
    /// interval later.
    pub fn not_started(&mut self, now: Instant) {
        if let Some(timer) = &mut self.timer {
            timer.due = Some(now + timer.every);
        }
    }

    /// Process `pid` ended at `now`. If it was the check, the next one is
    /// due an interval later, or at once when a start came meanwhile.
    pub fn ended(&mut self, pid: Pid, now: Instant) {
        if self.running != Some(pid) {
            return;
        }
        self.running = None;
        let again = std::mem::take(&mut self.again);
        if let Some(timer) = self.timer.as_mut().filter(|timer| timer.started) {
            timer.due = Some(if again { now } else { now + timer.every });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: Duration = Duration::from_secs(30);

    /// A timer that runs a check every 30 seconds and was started at `now`.
    fn started_at(now: Instant) -> HealthTimer {
        let mut health = HealthTimer::default();
        health.set(EVERY, false);
        health.start(now);
        health
    }

    #[test]
    fn a_timer_runs_nothing_until_it_is_started() {
        let now = Instant::now();
        let mut health = HealthTimer::default();
        assert_eq!(health.next(), None);
        health.set(EVERY, false);
        assert_eq!(health.next(), None);
        assert!(!health.due(now + EVERY * 10));
        health.start(now);
        assert_eq!(health.next(), Some(now));
        assert!(health.due(now));
    }

    #[test]
    fn the_next_check_is_due_an_interval_after_the_last_one_ended() {
        let now = Instant::now();
        let mut health = started_at(now);
        health.started(7);
        assert_eq!(health.next(), None, "nothing more starts while a check runs");
        let ended = now + Duration::from_secs(4);
        health.ended(7, ended);
        assert_eq!(health.next(), Some(ended + EVERY));
        assert!(!health.due(ended + EVERY - Duration::from_millis(1)));
        assert!(health.due(ended + EVERY));
    }

    #[test]
    fn another_process_that_ends_is_not_the_check() {
        let now = Instant::now();
        let mut health = started_at(now);
        health.started(7);
        health.ended(8, now);
        assert_eq!(health.next(), None);
    }

    #[test]
    fn a_check_that_cannot_start_is_tried_an_interval_later() {
        let now = Instant::now();
        let mut health = started_at(now);
        health.not_started(now);
        assert_eq!(health.next(), Some(now + EVERY));
    }

    #[test]
    fn a_startup_check_that_passed_swaps_the_timer_and_the_next_check_runs_at_once() {
        // Podman's `podman healthcheck run`, which the monitor started, sets
        // the regular timer, starts it and stops the startup one.
        let now = Instant::now();
        let mut health = HealthTimer::default();
        health.set(Duration::from_secs(1), true);
        health.start(now);
        health.started(7);
        health.set(EVERY, false);
        health.start(now);
        health.stop(true);
        assert_eq!(health.next(), None, "the startup check still runs");
        let ended = now + Duration::from_secs(2);
        health.ended(7, ended);
        assert_eq!(health.next(), Some(ended));
        health.started(9);
        health.ended(9, ended);
        assert_eq!(health.next(), Some(ended + EVERY), "then the regular interval");
    }

    #[test]
    fn a_stopped_timer_lets_its_check_finish_and_runs_no_more() {
        let now = Instant::now();
        let mut health = started_at(now);
        health.started(7);
        health.stop(false);
        health.ended(7, now);
        assert_eq!(health.next(), None);
        assert!(!health.due(now + EVERY * 10));
    }

    #[test]
    fn a_stop_for_the_other_timer_leaves_this_one() {
        let now = Instant::now();
        let mut health = started_at(now);
        health.stop(true);
        assert_eq!(health.next(), Some(now));
    }

    #[test]
    fn a_timer_set_while_a_check_runs_waits_for_its_start() {
        let now = Instant::now();
        let mut health = started_at(now);
        health.started(7);
        health.set(EVERY, false);
        health.ended(7, now);
        assert_eq!(health.next(), None);
        health.start(now);
        assert_eq!(health.next(), Some(now));
    }

    #[test]
    fn a_start_without_a_timer_does_nothing() {
        let now = Instant::now();
        let mut health = HealthTimer::default();
        health.start(now);
        assert_eq!(health.next(), None);
    }
}
