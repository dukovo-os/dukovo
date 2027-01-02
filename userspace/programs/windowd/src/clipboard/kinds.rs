// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which kinds of data of a copy or a drag another program is told of (ADR
//! 1227). A program always hears of all of its own.
//!
//! Files go from one program to another by a ticket of docd's
//! ([`FILES_KIND`]), which gives the one that brings it those files and no
//! others. A list of paths gives nothing: whoever reads it opens the files
//! with its own reach. The person's file manager can open far more than an
//! app in its sandbox, so a list of an app's own making is passed on to no
//! other program ([`names_files`]). Of a program that has the person's whole
//! reach it is: it names what that program can open too.
//!
//! That an AI client put a text there is windowd's to say, and passed on of no
//! program.
//!
//! Nor is any told of an app's marks that have files moved ([`MOVES`]). What
//! an app was handed stays where the person keeps it, unless they say
//! otherwise as they let go.

use smithay::reexports::wayland_server::{Client, Resource};
use window_protocols::drag::{CLIENT_KIND, CUT_KIND, FILES_KIND, MAIN_DISK_KIND, OWN_KIND};

use super::Said;
use crate::clients::{Kind, Peer};

/// The kinds of data that name files by their paths, as programs from
/// elsewhere copy and drag them.
const PATHS: [&str; 5] = [
    "text/uri-list",
    "x-special/gnome-copied-files",
    "x-special/mate-copied-files",
    "x-special/nautilus-clipboard",
    "application/x-kde4-urilist",
];

/// The marks beside files by which a paste or a drop moves them.
const MOVES: [&str; 2] = [CUT_KIND, MAIN_DISK_KIND];

/// `kind` without its parameters: what is before the first `;`.
fn bare(kind: &str) -> &str {
    kind.split(';').next().unwrap_or_default().trim()
}

/// Whether data of the kind `kind` names files by their paths.
fn names_files(kind: &str) -> bool {
    is_one_of(kind, &PATHS)
}

fn is_one_of(kind: &str, kinds: &[&str]) -> bool {
    kinds.iter().any(|one| bare(kind).eq_ignore_ascii_case(one))
}

/// The kinds of data the program of `source` has that `reader` is told of.
pub fn told_to(source: &impl Resource, reader: &Client) -> Vec<String> {
    let Some(by) = source.client() else { return Vec::new() };
    let mut kinds = source.data::<Said>().map_or_else(Vec::new, Said::kinds);
    if by.id() != reader.id() {
        let by = &Peer::of(&by).who.kind;
        kinds.retain(|kind| told(kind, by));
    }
    kinds
}

/// Whether a program is told that another one, of the kind `by`, has data of
/// the kind `kind`.
pub fn told(kind: &str, by: &Kind) -> bool {
    let named = bare(kind);
    if [OWN_KIND, CLIENT_KIND].iter().any(|own| named.eq_ignore_ascii_case(own)) {
        return false;
    }
    // A kind of files with a parameter is windowd's own to ask for.
    if named.eq_ignore_ascii_case(FILES_KIND) {
        return kind == FILES_KIND;
    }
    !(matches!(by, Kind::App(_)) && (names_files(kind) || is_one_of(kind, &MOVES)))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use window_protocols::drag::FILES_TO_CHANGE;

    use super::*;
    use crate::clients::App;

    /// An app in its sandbox.
    fn app() -> Kind {
        let app = App { id: "org.example.draw".into(), reads_clipboard: false, quiet: false };
        Kind::App(Arc::new(app))
    }

    #[test]
    fn a_program_s_own_kind_and_what_is_windowd_s_to_say_are_told_to_nobody() {
        for by in [Kind::Own, app(), Kind::Elevated] {
            for kind in [OWN_KIND, "Application/X-Dukovo-Drag; a=b", FILES_TO_CHANGE, CLIENT_KIND] {
                assert!(!told(kind, &by), "{kind} of {by:?}");
            }
            for kind in [FILES_KIND, "text/plain;charset=utf-8", "image/png"] {
                assert!(told(kind, &by), "{kind} of {by:?}");
            }
        }
    }

    #[test]
    fn a_confined_app_s_paths_and_marks_that_move_files_are_told_to_nobody() {
        let others = ["TEXT/URI-LIST", "text/uri-list ;charset=utf-8"];
        for kind in PATHS.into_iter().chain(MOVES).chain(others) {
            assert!(!told(kind, &app()), "{kind}");
            assert!(told(kind, &Kind::Own), "{kind}");
        }
    }
}
