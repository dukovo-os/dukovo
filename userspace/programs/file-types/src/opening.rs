// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a double press on a file does (ADR 1228).

use crate::{Acts, Kind};

/// What a double press on a file does, or `open`(1) with it.
///
/// No answer is that something runs or is installed: that is a press of
/// its own on what is shown first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// The app that opens its type gets it (`Kinds::opened_as`), or who
    /// opens text, for what starts something on another system only.
    App,
    /// What it is is shown, with a line to run it in Terminal.
    Run,
    /// What it is is shown. Nothing here runs or opens it.
    Said,
    /// The install sheet shows what the bundle is and what it may do.
    Install,
    /// The address in it is opened as a link is, and never as a file.
    Link,
}

/// What a double press does on a file of the kind `kind`, if the list has
/// one for it. `may_run` is whether anybody may run the file, and
/// `asks_first` whether it is marked as come from elsewhere
/// ([`Origin::asks_first`](crate::marks::Origin::asks_first)).
///
/// A script that nobody may run is text like any other. On a drive that
/// keeps no rights every file may be run, so a script there is shown for
/// what it is, and a picture is still a picture.
#[must_use]
pub fn opening(kind: Option<&Kind>, may_run: bool, asks_first: bool) -> Opening {
    match kind.and_then(Kind::acts) {
        None | Some(Acts::Launcher) => Opening::App,
        Some(Acts::Script) if !may_run && !asks_first => Opening::App,
        Some(Acts::Script | Acts::Program) => Opening::Run,
        Some(Acts::ForeignProgram | Acts::Library) => Opening::Said,
        Some(Acts::Bundle) => Opening::Install,
        Some(Acts::Link) => Opening::Link,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system;

    #[test]
    fn nothing_that_acts_opens_as_a_document_does() {
        let on = |name: &str, head: &[u8], may_run, asks_first| {
            opening(system().of(name, head), may_run, asks_first)
        };
        let elf = b"\x7fELF\x02\x01\x01";
        // As a file from the web, as one of the person's own that may be
        // run, and as every file on a stick.
        for (may_run, asks_first) in [(false, true), (true, false), (true, true)] {
            assert_eq!(on("backup.sh", b"rm -r /", may_run, asks_first), Opening::Run);
            assert_eq!(on("backup", b"#!/bin/sh\n", may_run, asks_first), Opening::Run);
            assert_eq!(on("tool", elf, may_run, asks_first), Opening::Run);
            assert_eq!(on("sea.jpg", b"\xff\xd8\xff", may_run, asks_first), Opening::App);
            assert_eq!(on("sea.jpg", elf, may_run, asks_first), Opening::App);
            assert_eq!(on("setup.exe", b"MZ", may_run, asks_first), Opening::Said);
            assert_eq!(on("libz.so.1", elf, may_run, asks_first), Opening::Said);
            assert_eq!(on("photos.dkv", b"", may_run, asks_first), Opening::Install);
            assert_eq!(on("site.url", b"[InternetShortcut]", may_run, asks_first), Opening::Link);
            assert_eq!(on("app.desktop", b"[Desktop Entry]", may_run, asks_first), Opening::App);
            assert_eq!(on("nothing", b"\x01\x02", may_run, asks_first), Opening::App);
        }
        assert_eq!(on("notes.sh", b"echo", false, false), Opening::App);
        assert_eq!(on("tool", elf, false, false), Opening::Run, "it is still a program");
        assert_eq!(opening(None, true, true), Opening::App);
    }
}
