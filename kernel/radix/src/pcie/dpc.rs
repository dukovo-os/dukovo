// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Downstream Port Containment (PCIe 6.0, 6.2.11 and 7.9.14): a port
//! that receives ERR_FATAL from below takes its link down at once, so
//! that nothing the failed device sends goes further.
//!
//! The port interrupts ([`super::aer`] sets it up and hears it). Here the
//! kernel says why the port fired and for whom, reads the port's own
//! uncorrected errors, waits for the link to go down (up to a second),
//! and, where the port has the root port extensions, for it to finish
//! what it had started; then it clears the trigger, which lets the link
//! train again, waits the 100 ms the specification asks before the
//! device below is spoken to, and up to a second for the link. The
//! device below has been reset by then, so its functions are marked
//! failed, until their driver has set them up again, if it can
//! ([`super::recover`]). Each containment is recorded in `/kernel/ras`
//! as a fatal error of the function that sent the message.

use core::fmt::{self, Write};

use radix_hw::pci::Address;
use radix_hw::pcie::dpc::{self, Reason};
use radix_klog::{TextBuf, error};
use radix_mca::record::Severity;

use super::port::{LINK_NS, Port, READY_NS, wait};
use super::{aer, recover, requester};
use crate::sched;

/// What a containment was, for the record.
struct Contained {
    /// Why the port fired.
    reason: Reason,
    /// The port.
    port: Address,
}

impl fmt::Display for Contained {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "uncorrected fatal error contained by {}: {}", self.port, self.reason)
    }
}

/// Handles `port`'s containment, if its trigger has fired. From the
/// `pcie-aer` thread.
pub(super) fn contain(port: &Port) {
    let Some(at) = port.dpc else { return };
    let _card = port.card.lock();
    let entry = &port.entry;
    let function = &entry.function;
    let status = function.read16(at + dpc::STATUS);
    if status == u16::MAX || status & dpc::TRIGGERED == 0 {
        return;
    }
    let reason = dpc::reason(status);
    let address = entry.address();
    // The source register names the sender of a message; for the other
    // reasons the error is the port's own.
    let source = match reason {
        Reason::Fatal | Reason::Nonfatal => {
            requester(address.segment, function.read16(at + dpc::SOURCE))
        }
        _ => address,
    };
    aer::uncorrected(entry, entry);
    port.wait_for_link(false);
    if function.read16(at + dpc::CAPABILITY) & dpc::RP_EXTENSIONS != 0 {
        let busy = || function.read16(at + dpc::STATUS) & dpc::RP_BUSY != 0;
        wait(busy, LINK_NS);
    }
    function.write16(at + dpc::STATUS, dpc::TRIGGERED);
    sched::sleep_ns(READY_NS);
    let back = port.wait_for_link(true);
    let marked = recover::mark_below(entry);
    let revived = back && marked > 0 && recover::revive(port);
    if !aer::record(source, Severity::Fatal, &Contained { reason, port: address }) {
        return;
    }
    let link = if back { "the link was reset" } else { "the link was reset and is not back" };
    let mut failed = TextBuf::<48>::new();
    let _ = match marked {
        0 => Ok(()),
        _ if revived => write!(failed, "; what is below runs again"),
        1 => write!(failed, "; the device below is marked failed"),
        _ => write!(failed, "; the {marked} functions below are marked failed"),
    };
    error!("PCIe: {address} contained an error below it ({reason}, from {source}): {link}{failed}");
}
