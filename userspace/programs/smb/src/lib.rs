// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client of a Windows network's shares (SMB 2 and 3), which the
//! command smb(1) and remote-files(8) use (ADR 0227): a share connected
//! ([`Share`]), its files as a place of folder-server's ([`SmbFs`]), and
//! what names a share and its options ([`options`]).
//!
//! smb2 speaks the protocol; a failure's message carries what it says.

#![forbid(unsafe_code)]

pub mod fs;
pub mod options;
pub mod share;
#[cfg(test)]
mod tests;

pub use fs::{Shown, SmbFs};
pub use options::Target;
pub use share::{Account, Fault, Share, shares};
pub use smb2::{ErrorKind, ShareInfo};
