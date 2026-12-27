// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client side of SSH's file transfer protocol, SFTP, in version 3 as
//! OpenSSH speaks it (draft-ietf-secsh-filexfer-02 and OpenSSH's
//! `PROTOCOL` file), so that a folder of another computer is one that every
//! program reads and writes (ADR 1231).
//!
//! [`wire`] turns packets into what they say, [`Client`] asks a server over
//! a [`Stream`] it is given, and [`SftpFs`] serves a folder of a [`Server`]
//! as folder-server's `Files`. SSH, its keys and its passwords are the
//! business of whoever makes the stream, which remote-files(8) does.

#![forbid(unsafe_code)]

mod client;
mod fs;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod wire;

pub use client::{Client, Stream};
pub use fs::{Server, SftpFs};

#[cfg(test)]
mod tests;
