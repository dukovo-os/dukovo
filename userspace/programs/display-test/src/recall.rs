// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `display-test recall`: the front taken back (ADR 1122), on a machine
//! where consoled has the screens to lend, as for `handover`. It draws
//! nothing and waits for no key: the boot test `login-sessions` runs it
//! with elevate from a person's console and reads its lines there.
//!
//! The test borrows the screens from consoled, lends them to a second
//! holder and takes them back with RECALL: the second holder reads
//! EVENT_BACK and EVENT_RECALLED, the first reads EVENT_FRONT, and the
//! front is the first's to lend again. A holder that lent nothing, one
//! that was lent the front and one that never held it, are refused with
//! EBUSY when they RECALL, and a holder the secure key has not raised is
//! refused ATTENTION_PASS with EPERM.

use std::io;

use display::abi::{EVENT_BACK, EVENT_FRONT, EVENT_RECALLED};

use crate::handover::{borrow_seat, told};
use crate::rig::{Outcome, Seat};

/// Fails unless `made` was refused with the error number `errno`, which
/// `what` says.
fn refused(made: io::Result<()>, errno: i32, what: &str) -> Outcome {
    match made {
        Err(err) if err.raw_os_error() == Some(errno) => Ok(()),
        other => Err(format!("{what}: {other:?}, not error {errno}")),
    }
}

/// Runs the test.
pub fn run() -> Outcome {
    let mut lender = borrow_seat()?;
    let mut borrower = Seat::open()?;
    let outsider = Seat::open()?;
    lender.holder.lend(borrower.slot()).map_err(|err| format!("LEND: {err}"))?;
    told(&mut lender, EVENT_BACK, "EVENT_BACK for the lender")?;
    told(&mut borrower, EVENT_FRONT, "EVENT_FRONT for the borrower")?;
    // The holder in front lent nothing, and the outsider holds no place:
    // neither has a holder over it to take the front back from.
    refused(borrower.holder.recall(), libc::EBUSY, "RECALL by the borrower, which lent nothing")?;
    refused(outsider.holder.recall(), libc::EBUSY, "RECALL by a holder that never had the front")?;
    // No raise stands, which only the secure key makes.
    refused(
        lender.holder.attention_pass(borrower.slot()),
        libc::EPERM,
        "ATTENTION_PASS by a holder that is not raised",
    )?;
    println!("display-test: RECALL and ATTENTION_PASS refused as they are to holders that may not");
    lender.holder.recall().map_err(|err| format!("RECALL by the lender: {err}"))?;
    told(&mut borrower, EVENT_BACK, "EVENT_BACK for the recalled borrower")?;
    told(&mut borrower, EVENT_RECALLED, "EVENT_RECALLED for the borrower")?;
    told(&mut lender, EVENT_FRONT, "EVENT_FRONT for the lender")?;
    println!("display-test: the lender recalled the front: the borrower read EVENT_RECALLED");
    // The lender is in front again, and the borrower is out of the stack:
    // the lender lends to it a second time, and the borrower, which is in
    // front, gives the front back.
    lender.holder.lend(borrower.slot()).map_err(|err| format!("LEND after RECALL: {err}"))?;
    told(&mut borrower, EVENT_FRONT, "EVENT_FRONT for the borrower, lent again")?;
    borrower.holder.give_back().map_err(|err| format!("RETURN: {err}"))?;
    told(&mut lender, EVENT_FRONT, "EVENT_FRONT for the lender, given the front back")?;
    refused(lender.holder.recall(), libc::EBUSY, "RECALL with nobody over the lender")?;
    lender.holder.give_back().map_err(|err| format!("RETURN to consoled: {err}"))?;
    println!("display-test: the front is the lender's again, and back with consoled");
    Ok(())
}
