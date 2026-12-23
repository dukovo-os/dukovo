// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Large packets (ADR 0674).
//!
//! A trip through the TCP/IP stack costs about as much for a frame of 1,500
//! bytes as for a packet of 64 KiB, so the stack is given, and gives, the
//! largest packets TCP allows, and what is done for each frame is done
//! beside it:
//!
//! - a packet to send is *cut* into frames ([`Cutter`]) by the card, or here
//!   for a card that cannot;
//! - frames received that follow one another in a connection are *merged*
//!   into one packet ([`Merge`]) before the stack sees them, several
//!   connections' at a time in a card's receive queue ([`Gather`]);
//! - the checksums of TCP and UDP ([`sum`]) are made and checked by the
//!   card, or here.
//!
//! [`Work`] says what is still to be done to a packet that is on its way:
//! where its headers are, and how it is to be cut. It goes with a packet
//! through bridges, VLANs and bonds, so that the card at the end does the
//! work, or no one does when the packet never leaves the machine.
//!
//! Everything here is a function of the bytes it is given: no memory is
//! allocated, and a packet from the network is never trusted to be as long
//! as it says.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod gather;
mod headers;
mod merge;
mod note;
pub mod sum;
mod work;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_gather;

pub use gather::{BATCHES, Batch, Fifo, Gather};
pub use headers::{Headers, IP_MOST, Transport, is_sound};
pub use merge::Merge;
pub use note::{LARGE, Note, Offloads, Taken, ip_at};
pub use work::{Cutter, HEADERS_MOST, Head, Work};
