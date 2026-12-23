// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A firmware that faults or stops answering while the driver runs.

use std::vec::Vec;

use crate::frame::PENDING;
use crate::regs::State;
use crate::tests::{all_families, buffer, read10, up};
use crate::{Direction, Error, Target};

#[test]
fn a_fault_while_a_management_command_runs_is_an_error_with_its_code() {
    for (family, _) in all_families() {
        let (sim, mut raid) = up(family);
        {
            let mut inner = sim.lock();
            inner.holding = true;
            inner.fault_at = Some((inner.now + 5, 0x1bad));
        }
        let mut wait = sim.waiter();
        let result = raid.run_dcmd(1, &[0; 12], &[], Direction::None, &mut wait, 1000);
        assert_eq!(result.err(), Some(Error::Fault(0x1bad)), "{family:?}");
        // It took the 5 milliseconds to find, not the whole timeout.
        assert_eq!(sim.now(), 5, "{family:?}");
    }
}

#[test]
fn a_firmware_that_faulted_before_the_command_is_found_at_once() {
    for (family, _) in all_families() {
        let (sim, mut raid) = up(family);
        sim.lock().fault(0x0042);
        let mut wait = sim.waiter();
        let result = raid.run_dcmd(1, &[0; 12], &[], Direction::None, &mut wait, 1000);
        assert_eq!(result.err(), Some(Error::Fault(0x42)), "{family:?}");
        assert_eq!(sim.now(), 0);
        assert_eq!(raid.status().state(), State::Fault);
        assert_eq!(raid.status().fault_code(), 0x42);
    }
}

#[test]
fn a_management_command_that_never_ends_times_out() {
    for (family, _) in all_families() {
        let (sim, mut raid) = up(family);
        sim.lock().holding = true;
        let mut wait = sim.waiter();
        let result = raid.run_dcmd(1, &[0; 12], &[], Direction::None, &mut wait, 100);
        assert_eq!(
            result.err(),
            Some(Error::Device("a management command did not end")),
            "{family:?}"
        );
        assert_eq!(sim.now(), 100, "{family:?}");
        // The command is still in flight: the caller decides what to do.
        assert_eq!(raid.in_flight(), 1);
    }
}

#[test]
fn commands_sent_to_a_faulted_firmware_do_not_end() {
    for (family, _) in all_families() {
        let (sim, mut raid) = up(family);
        sim.lock().fault(0x0042);
        let memory = buffer(4096);
        let run = [(memory.phys(), 512)];
        let context =
            raid.submit(Target::Disk(5), 0, &read10(0, 1), &run, Direction::FromDevice).unwrap();
        assert_eq!(context, 0);
        assert!(raid.complete().is_none(), "{family:?}");
        assert_eq!(raid.in_flight(), 1);
        assert!(sim.lock().seen.is_empty(), "the firmware never saw it");
    }
}

#[test]
fn a_controller_that_is_given_up_gives_each_command_back_once() {
    for (family, _) in all_families() {
        let (sim, mut raid) = up(family);
        sim.lock().holding = true;
        let memory = buffer(4096);
        let run = [(memory.phys(), 512)];
        let mut sent = Vec::new();
        for lba in 0..5 {
            let target = if lba % 2 == 0 { Target::Volume(0) } else { Target::Disk(5) };
            sent.push(raid.submit(target, 0, &read10(lba, 1), &run, Direction::FromDevice));
        }
        sent.push(raid.submit_dcmd(1, &[0; 12], &[], Direction::None));
        let sent: Vec<u16> = sent.into_iter().map(Result::unwrap).collect();
        // The first ends before the fault, and nobody has looked yet.
        sim.release(1);
        sim.lock().fault(0x0042);
        assert!(!raid.given_up());
        raid.give_up();
        assert!(raid.given_up());
        let (first, answer) = raid.complete().unwrap();
        assert_eq!(first, sent[0], "{family:?}");
        assert!(answer.good(), "{family:?}: it had ended");
        let mut back = std::vec![first];
        while let Some((context, answer)) = raid.complete() {
            assert_eq!(answer.status, PENDING, "{family:?}");
            back.push(context);
        }
        back.sort_unstable();
        assert_eq!(back, sent, "{family:?}");
        assert_eq!(raid.in_flight(), 0, "{family:?}");
        assert!(raid.complete().is_none(), "{family:?}");
    }
}

#[test]
fn a_controller_that_is_given_up_takes_no_command() {
    for (family, _) in all_families() {
        let (sim, mut raid) = up(family);
        raid.give_up();
        let none = Direction::None;
        let test_unit_ready = [0; 6];
        let tried = [
            raid.submit(Target::Volume(0), 0, &test_unit_ready, &[], none),
            raid.submit(Target::Disk(5), 0, &test_unit_ready, &[], none),
            raid.submit_member(5, &test_unit_ready, &[], none),
            raid.submit_dcmd(1, &[0; 12], &[], none),
        ];
        assert_eq!(tried, [Err(Error::GivenUp); 4], "{family:?}");
        assert!(raid.complete().is_none() && sim.lock().seen.is_empty(), "{family:?}");
    }
}

#[test]
fn a_management_command_that_ends_before_the_fault_is_still_answered() {
    for (family, _) in all_families() {
        let (sim, mut raid) = up(family);
        sim.lock().fault_at = Some((50, 0x1bad));
        let mut wait = sim.waiter();
        let answer = raid.run_dcmd(1, &[0; 12], &[], Direction::None, &mut wait, 1000).unwrap();
        assert!(answer.good(), "{family:?}");
    }
}
