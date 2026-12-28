// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8) on a developer's computer with macOS or Windows (ADR 1246): it is
//! never there, so an app does without, as in the installer.

use std::fs::File;
use std::io;
use std::path::Path;

use file_work::apps::Ask;

use super::{NotDone, OpenLink};

/// The most files beside a question.
pub(super) const BESIDE_MAX: usize = 0;

/// `bytes` for docd, which nobody can give it.
pub(in crate::file) fn sealed(_: &[u8]) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The user this program runs as, whose docd would be asked.
pub(super) fn euid() -> Option<u32> {
    None
}

/// Whether the person may write to the file at `path`: here nobody says that
/// they may not.
pub(super) fn is_theirs(_path: &Path) -> bool {
    true
}

/// A question to docd, which nobody can ask.
pub(super) enum Asking {}

impl Asking {
    pub(super) fn begin(_: &Path, _: Ask, _: &[&File]) -> io::Result<Asking> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn closer(&self) -> io::Result<Closer> {
        Ok(Closer)
    }

    pub(super) fn answer<R>(&mut self) -> Result<(R, Vec<File>), NotDone> {
        match *self {}
    }
}

/// authd(8), which nobody can ask either.
pub(crate) fn asks_authd(_: &[u8], _: &OpenLink) -> io::Result<String> {
    Err(io::ErrorKind::Unsupported.into())
}

/// What lasts, which authd is not there to allow.
#[derive(Debug)]
pub(crate) enum Lasting {}

pub(crate) fn asks_lasting(_: &[u8], _: &OpenLink) -> io::Result<(String, Lasting)> {
    Err(io::ErrorKind::Unsupported.into())
}

impl Lasting {
    pub(crate) fn wait(self) {
        match self {}
    }
}

/// Closes the chooser of a question.
#[derive(Debug)]
pub(crate) struct Closer;
