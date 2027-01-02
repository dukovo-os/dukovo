// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The last copy as desktopd(8) may know it (ADR 1206): that there is one,
//! and which app made it. desktopd keeps the last copy when its program
//! ends and has the person's history of copies, so what it is never to have
//! is held back here, and not left to it.
//!
//! Three kinds of copies are hidden from it, down to what they could be read
//! as: an elevated program's, one that its program marked as a secret, as
//! password managers do ([`SECRET_HINT`]), and a text that an AI client put
//! there, which would lose the mark that says so.
//!
//! Of the other copies it is told the kinds of data that any program is
//! told ([`super::kinds`]): it offers what it keeps in its own name, so what
//! an app may tell nobody would else go on by it.
//!
//! What desktopd itself holds for the person is no news to it, and is not
//! told. A picture of the screen, which windowd copies itself, is told as
//! any program's copy is, of no app.

use std::os::fd::OwnedFd;

use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use window_protocols::shell::copied;

use super::kinds::told;
use super::{Clipboard, Copied, Source};

/// The kind that a program offers with a copy that no history is to keep,
/// as password managers do and DukUI for a secret. That it is offered
/// is enough: what it holds is its program's to write, and the program may
/// be slow to.
pub const SECRET_HINT: &str = "x-kde-passwordManagerHint";

/// What a copy is read as for desktopd, and the kinds of data that are
/// that, the ones it is best read from first.
const READS: [(u32, &[&str]); 4] = [
    (copied::TEXT, &["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"]),
    (copied::RICH, &["text/html"]),
    (copied::PICTURE, &["image/png"]),
    (copied::FILES, &["text/uri-list"]),
];

/// Whether two kinds of data are one: case and spaces say nothing in a MIME
/// type of these.
fn same_kind(one: &str, other: &str) -> bool {
    let plain = |kind: &str| kind.replace(' ', "").to_ascii_lowercase();
    plain(one) == plain(other)
}

/// Whether `kind` marks a copy as a secret.
pub(super) fn marks_secret(kind: &str) -> bool {
    same_kind(kind, SECRET_HINT)
}

/// The one of `kinds` that is read for the bit `what` of [`copied`].
fn read_as(kinds: &[String], what: u32) -> Option<&String> {
    let (_, reads) = READS.iter().find(|(bit, _)| *bit == what)?;
    reads.iter().find_map(|read| kinds.iter().find(|kind| same_kind(kind, read)))
}

/// How the last copy is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Last {
    /// There is none.
    Cleared,
    /// Its program holds it, or windowd does.
    Held {
        /// The copy's number.
        number: u32,
        /// The ID of the launcher of the app that made it, or empty.
        app: String,
        /// What it can be read as, the bits of [`copied`].
        kinds: u32,
    },
    /// Its program holds it, and desktopd learns no more of it.
    Hidden,
    /// The program of the copy of this number ended, and nothing was copied
    /// since.
    Ended(u32),
}

impl Copied {
    /// Whether desktopd is told no more of it than that it is there.
    fn hidden(&self) -> bool {
        let of_client = matches!(self.source, Source::OfClient { .. });
        self.by.elevated() || self.source.secret() || of_client
    }

    /// The kinds of data it has that desktopd is told of.
    fn kinds(&self) -> Vec<String> {
        let mut kinds = self.source.kinds();
        kinds.retain(|kind| told(kind, &self.by));
        kinds
    }
}

impl Clipboard {
    /// How the last copy is, as desktopd may know it: nothing to say while
    /// that is desktopd's own, or of a program that is on its way out.
    pub fn last(&self) -> Option<Last> {
        let Some(copied) = &self.copied else {
            return Some(self.ended.map_or(Last::Cleared, Last::Ended));
        };
        let number = copied.number?;
        copied.source.by()?;
        if copied.hidden() {
            return Some(Last::Hidden);
        }
        let has = copied.kinds();
        let kinds = READS.iter().filter(|(bit, _)| read_as(&has, *bit).is_some());
        let kinds = kinds.fold(0, |all, (bit, _)| all | bit);
        Some(Last::Held { number, app: copied.app.clone(), kinds })
    }

    /// Has the copy `number` written into `pipe` as what the bit `what` of
    /// [`copied`] stands for, for desktopd. Unless it is the last copy still
    /// and none that is hidden, the pipe is closed with nothing in it.
    pub fn read_last(&self, number: u32, what: u32, pipe: &OwnedFd) {
        let its = |copied: &&Copied| copied.number == Some(number) && !copied.hidden();
        let Some(copied) = self.copied.as_ref().filter(its) else { return };
        if let Some(kind) = read_as(&copied.kinds(), what) {
            copied.source.write(kind.clone(), pipe);
        }
    }

    /// desktopd holds what it made `source` for from now on.
    pub fn hold(&mut self, source: WlDataSource) {
        self.replace(Some(Source::Device(source)), |_| None);
    }

    /// `source`, which was the last copy, is gone: its program let go of it,
    /// or ended with it. A copy that desktopd was not to have, or its own,
    /// leaves nothing to put back.
    pub(super) fn ends(&mut self, copied: &Copied) {
        let ended = copied.source.by().is_none();
        self.ended = copied.number.filter(|_| ended && !copied.hidden());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(kinds: &[&str]) -> Vec<String> {
        kinds.iter().map(|kind| (*kind).to_owned()).collect()
    }

    #[test]
    fn a_copy_is_read_from_the_kind_that_fits_best_however_it_is_spelled() {
        let has = kinds(&["TEXT", "text/plain", "text/plain; charset=UTF-8", "image/bmp"]);
        assert_eq!(read_as(&has, copied::TEXT).unwrap(), "text/plain; charset=UTF-8");
        assert_eq!(read_as(&has[..2], copied::TEXT).unwrap(), "text/plain");
        for none in [copied::RICH, copied::PICTURE, copied::FILES, 0, 16, u32::MAX] {
            assert_eq!(read_as(&has, none), None, "{none}");
        }
    }

    #[test]
    fn a_secret_is_known_by_its_mark_however_it_is_spelled() {
        assert!(marks_secret(SECRET_HINT));
        assert!(marks_secret("X-KDE-PasswordManagerHint"));
        assert!(!marks_secret("text/plain"));
    }
}
