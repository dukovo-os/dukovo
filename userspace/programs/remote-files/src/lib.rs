// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/network`: the folders of other computers, as one person sees them.
//!
//! authd(8) starts one of these for each person, at the first use, with the
//! network and without the person's home. It serves `/network` of their
//! view, as FUSE, from what `smb`, `nfs` and `sftp` read.

#![forbid(unsafe_code)]

pub mod connect;
pub mod keys;
pub mod later;
pub mod link;
pub mod places;
pub mod secrets;
pub mod server;
pub mod ssh;
pub mod trouble;

#[cfg(test)]
mod tests;

/// syslog(3)'s priority of a daemon's warning: the facility, 3, times 8,
/// and the level, 4.
const WARNING: u8 = 3 * 8 + 4;

/// Says `why` something did not go as it should, as one line of the
/// system's log (log(1)) and at standard error, where authd(8) has nobody.
pub fn report(why: &str) {
    // Some of it can be another computer's words.
    let line = why.replace(char::is_control, " ");
    eprintln!("remote-files: {line}");
    // With no log there is nobody else to tell.
    let _ = sysapi::kernel::log(WARNING, &line);
}
