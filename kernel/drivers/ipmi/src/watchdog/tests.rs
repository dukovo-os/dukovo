// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The watchdog against a BMC that counts, restarts, refuses, and does not
//! answer.

use super::*;

const S: u64 = 1_000_000_000;

/// The timer a BMC has, as section 27 describes it.
#[derive(Default)]
struct Bmc {
    now_ns: u64,
    /// A Set came since it started.
    initialized: bool,
    /// Action and timeout, in tenths of a second, from the last Set.
    action: u8,
    tenths: u64,
    /// When it expires, while it counts.
    ends_ns: Option<u64>,
    expired: bool,
    /// The commands it was sent that it refuses, with this code.
    refuses: Option<(u8, u8)>,
    /// It takes nothing and answers nothing.
    hangs: bool,
    /// It takes this command, and its answer is lost.
    mute: Option<u8>,
    /// The commands it was sent.
    sent: std::vec::Vec<u8>,
}

impl Bmc {
    fn send(&mut self, cmd: u8, data: &[u8], answer: &mut Answer) -> Result<usize, Error> {
        self.sent.push(cmd);
        if self.hangs {
            return Err(Error::Timeout);
        }
        if let Some((_, code)) = self.refuses.filter(|&(refused, _)| refused == cmd) {
            answer[0] = code;
            return Ok(1);
        }
        answer[0] = 0;
        match (cmd, data) {
            (GET, []) => {
                answer[4] = if self.expired { EXPIRED_OS } else { 0 };
                return Ok(9);
            }
            (SET, &[used, action, 0, clear, low, high]) => {
                assert_eq!(used & !DONT_STOP, USE_OS);
                self.initialized = true;
                self.action = action;
                self.tenths = u16::from_le_bytes([low, high]).into();
                self.expired &= clear & EXPIRED_OS == 0;
                let counts = self.ends_ns.is_some() && used & DONT_STOP != 0;
                self.ends_ns = counts.then(|| self.now_ns + self.tenths * S / 10);
            }
            (RESET, []) if !self.initialized => answer[0] = NOT_INITIALIZED,
            (RESET, []) => self.ends_ns = Some(self.now_ns + self.tenths * S / 10),
            _ => panic!("command {cmd:#x} {data:x?}"),
        }
        if self.mute == Some(cmd) {
            return Err(Error::Timeout);
        }
        Ok(1)
    }

    fn tend(&mut self, timer: &mut Timer) -> Result<Tended, Error> {
        self.sent.clear();
        let done = timer.tend(self.now_ns, |cmd, data, answer| self.send(cmd, data, answer));
        // What the kernel says of it is so.
        assert_eq!(timer.runs().is_some(), self.runs(), "{timer:?}");
        done
    }

    /// Whether it counts, to a reset of the machine.
    fn runs(&self) -> bool {
        self.ends_ns.is_some() && self.action == HARD_RESET
    }

    /// `seconds` pass; the machine is not reset meanwhile.
    fn pass(&mut self, seconds: u64) {
        self.now_ns += seconds * S;
        assert!(!self.runs() || self.ends_ns.unwrap() > self.now_ns, "the machine was reset");
    }

    /// It restarts, and knows nothing of what it was sent.
    fn restart(&mut self) {
        *self = Bmc { now_ns: self.now_ns, ..Bmc::default() };
    }
}

/// A watchdog that runs with a timeout of 60 s.
fn started(bmc: &mut Bmc) -> Timer {
    let mut timer = Timer::new();
    assert_eq!(timer.ask(Some(60)), Some(60));
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Started));
    assert_eq!((timer.runs(), bmc.tenths), (Some(60), 600));
    timer
}

#[test]
fn it_is_found_stopped_and_says_once_that_it_expired() {
    let look = |bmc: &mut Bmc| find(|cmd, data, answer| bmc.send(cmd, data, answer));
    let mut bmc = Bmc { expired: true, ..Bmc::default() };
    assert_eq!(look(&mut bmc), Some(Ok(true)));
    assert_eq!(look(&mut bmc), Some(Ok(false)));
    assert!(!bmc.runs() && bmc.action == NO_ACTION);
    bmc.refuses = Some((SET, 0xc1));
    assert_eq!(look(&mut bmc), Some(Err(Error::Completion(0xc1))), "one that cannot be stopped");
    bmc.refuses = Some((GET, 0xc1));
    assert_eq!(look(&mut bmc), None, "a BMC without one");
}

#[test]
fn a_pet_starts_the_countdown_again() {
    let mut bmc = Bmc::default();
    let mut timer = started(&mut bmc);
    for _ in 0..10 {
        bmc.pass(50);
        assert_eq!(bmc.tend(&mut timer), Ok(Tended::Petted));
        assert_eq!(bmc.sent, [RESET]);
    }
    assert_eq!(timer.ask(None), None);
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Stopped));
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Nothing));
    assert_eq!(bmc.sent, []);
}

#[test]
fn a_new_timeout_does_not_stop_the_countdown() {
    let mut bmc = Bmc::default();
    let mut timer = started(&mut bmc);
    assert_eq!(timer.ask(Some(1_000_000)), Some(MAX_SECONDS));
    // Between the two commands too.
    bmc.refuses = Some((RESET, 0xc3));
    assert_eq!(bmc.tend(&mut timer), Err(Error::Completion(0xc3)));
    assert_eq!((timer.runs(), bmc.tenths), (Some(MAX_SECONDS), u64::from(MAX_SECONDS) * 10));
    bmc.refuses = None;
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Petted));
}

#[test]
fn a_bmc_that_restarted_is_given_the_watchdog_again() {
    let mut bmc = Bmc::default();
    let mut timer = started(&mut bmc);
    bmc.pass(20);
    bmc.restart();
    assert!(!bmc.runs());
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::StartedAgain));
    assert_eq!(bmc.sent, [RESET, SET, RESET]);
    assert_eq!((timer.runs(), bmc.tenths, bmc.runs()), (Some(60), 600, true));
    // One that takes only a part of it is known not to run.
    bmc.restart();
    bmc.refuses = Some((SET, 0xff));
    assert_eq!(bmc.tend(&mut timer), Err(Error::Completion(0xff)));
    assert_eq!(timer.runs(), None);
    bmc.refuses = None;
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Started));
}

#[test]
fn a_start_the_bmc_does_not_take_is_no_start() {
    let mut bmc = Bmc { hangs: true, ..Bmc::default() };
    let mut timer = Timer::new();
    timer.ask(Some(60));
    assert_eq!(bmc.tend(&mut timer), Err(Error::Timeout));
    assert_eq!(timer.runs(), None);
    bmc.hangs = false;
    for refused in [SET, RESET] {
        bmc.refuses = Some((refused, 0xc1));
        assert_eq!(bmc.tend(&mut timer), Err(Error::Completion(0xc1)));
        assert_eq!(timer.runs(), None);
    }
    bmc.refuses = None;
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Started), "the next pet starts it");
}

#[test]
fn a_stop_the_bmc_does_not_take_is_no_stop() {
    let mut bmc = Bmc::default();
    let mut timer = started(&mut bmc);
    timer.ask(None);
    bmc.hangs = true;
    assert_eq!(bmc.tend(&mut timer), Err(Error::Timeout));
    assert_eq!(timer.runs(), Some(60));
    bmc.hangs = false;
    bmc.refuses = Some((SET, 0xc3));
    assert_eq!(bmc.tend(&mut timer), Err(Error::Completion(0xc3)));
    assert_eq!(timer.runs(), Some(60));
    bmc.refuses = None;
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Stopped), "it is tried again");
    assert!(!bmc.runs());
}

/// What the kernel shows of it is what the BMC said; whether it is stopped
/// goes by what the BMC was sent.
#[test]
fn a_start_whose_answer_is_lost_is_stopped_all_the_same() {
    let mut bmc = Bmc { mute: Some(RESET), ..Bmc::default() };
    let mut timer = Timer::new();
    timer.ask(Some(60));
    let tend = |bmc: &mut Bmc, timer: &mut Timer| {
        timer.tend(bmc.now_ns, |cmd, data, answer| bmc.send(cmd, data, answer))
    };
    assert_eq!(tend(&mut bmc, &mut timer), Err(Error::Timeout));
    assert_eq!((timer.runs(), timer.may_count(), bmc.runs()), (None, true, true));
    timer.ask(None);
    assert_eq!(tend(&mut bmc, &mut timer), Ok(Tended::Stopped));
    assert_eq!((timer.may_count(), bmc.runs()), (false, false));
    assert_eq!(tend(&mut bmc, &mut timer), Ok(Tended::Nothing));
}

/// A BMC that restarts for longer than the timeout, or whose interface is
/// stuck: the machine is still up, so nothing counts.
#[test]
fn a_timer_the_machine_outlived_does_not_run() {
    let mut bmc = Bmc::default();
    let mut timer = started(&mut bmc);
    bmc.restart();
    bmc.hangs = true;
    for _ in 0..3 {
        bmc.pass(20);
        let _ = timer.tend(bmc.now_ns, |cmd, data, answer| bmc.send(cmd, data, answer));
        assert_eq!(timer.runs(), Some(60), "it may count");
    }
    bmc.pass(20);
    assert_eq!(bmc.tend(&mut timer), Err(Error::Timeout));
    assert_eq!(timer.runs(), None);
    bmc.hangs = false;
    assert_eq!(bmc.tend(&mut timer), Ok(Tended::Started));
}
