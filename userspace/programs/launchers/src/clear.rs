// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Clear…" for what an app keeps, as Settings asks bundled(8) for it.
//!
//! `clear-app-data` has bundled close the app and delete the files that it
//! keeps for the person who asks, with the copies that its earlier versions
//! left. bundled takes it from Settings alone, and only where the window server
//! saw the person press for it. It answers once the files are gone, with `ok`,
//! or with `error` and why ([`super::adds::read_set`]): so nothing is said to
//! be done before it is, and the answer may take as long as the deleting does.

use manifest::bundle::check_full_id;

/// The first word of a [`Clear`]'s request.
pub const CLEAR: &str = "clear-app-data";

/// An app whose files the person deletes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clear {
    /// The app's full ID.
    pub id: String,
    /// The serial of the event that Settings was told of the press by, 0 for
    /// an act that reaches a program as no event.
    pub serial: u32,
}

impl Clear {
    /// The request, with its newline.
    #[must_use]
    pub fn request(&self) -> String {
        format!("{CLEAR}\t{}\t{}\n", self.id, self.serial)
    }

    /// The words of a request after its first, as bundled reads them.
    ///
    /// # Errors
    ///
    /// What is wrong with one of them.
    pub fn read(words: &[&str]) -> Result<Clear, String> {
        let &[id, serial] = words else {
            return Err("what an app keeps is cleared with its app and serial".into());
        };
        check_full_id(id)?;
        let serial = serial.parse().map_err(|_| "the serial of a press is a number")?;
        Ok(Clear { id: id.to_owned(), serial })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_reads_as_it_was_written_and_nothing_else_does() {
        let clear = Clear { id: "org.lantern.notes".into(), serial: 7 };
        let line = clear.request();
        assert_eq!(line, "clear-app-data\torg.lantern.notes\t7\n");
        let words: Vec<&str> = line.trim_end().split('\t').collect();
        assert_eq!(Clear::read(&words[1..]), Ok(clear));
        for odd in [&["../notes", "7"][..], &["org.lantern.notes"], &["org.lantern.notes", "-1"]] {
            assert!(Clear::read(odd).is_err(), "{odd:?}");
        }
    }
}
