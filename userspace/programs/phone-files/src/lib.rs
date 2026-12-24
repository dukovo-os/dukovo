// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of the phones and cameras on USB, as folders in `/phones` of
//! the person they are given to (phone-files(8), ADR 1232).
//!
//! The kernel passes packets and knows nothing of what they say
//! (radix-image(4)); everything else is here. [`pipe`] is the way to a
//! device; [`session`] has it do one operation after the other, in the
//! containers of PTP, the protocol of cameras ([`ptp`]), which MTP adds to
//! for phones ([`mtp`]); and [`phone`] makes folders and files of what it
//! says.
//!
//! A device is not trusted, as it can be anything with a USB plug. Nothing
//! it sends is believed further than it can be checked, and this program
//! runs with no more than the devices and the folder it serves.

#![forbid(unsafe_code)]

pub mod dates;
pub mod mtp;
pub mod names;
pub mod phone;
pub mod photos;
pub mod pipe;
pub mod ptp;
pub mod served;
pub mod server;
pub mod session;
pub mod turns;
pub mod wire;

#[cfg(any(test, feature = "fake"))]
pub mod fake;

/// syslog(3)'s priority of a daemon's warning: the facility, 3, times 8,
/// and the level, 4.
const WARNING: u8 = 3 * 8 + 4;

/// Says `why` something did not go as it should, as one line of the
/// system's log (log(1)) and at standard error, where authd(8) has nobody.
pub fn report(why: &str) {
    // Some of it can be a phone's words.
    let line = why.replace(char::is_control, " ");
    eprintln!("phone-files: {line}");
    // With no log there is nobody else to tell.
    let _ = sysapi::kernel::log(WARNING, &line);
}
