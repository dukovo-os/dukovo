// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app's tests saw its commands do: the records they leave in
//! `commands/.tests` (dukui-commands(5), TEST RECORDS) and the bundle
//! build reads.
//!
//! A record names the commands folder it was made with by a digest, so one
//! made before the commands changed counts for nothing. The digest and the
//! record's type are here so that DukUI, which writes them, and the build
//! have one of each; neither hashes nor reads a file here.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::Deserialize;

/// The version of a record's format.
pub const RECORD_FORMAT: u32 = 1;

/// The folder of the records, in the commands folder. A repository leaves
/// it out, since any run of the tests makes it again.
pub const RECORDS: &str = ".tests";

/// What one chain of commands did in a test: the command that began it, and
/// everything it set going.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Record {
    /// The version of the format, [`RECORD_FORMAT`].
    pub format: u32,
    /// The digest of the commands folder, in hex ([`feed_digest`]).
    pub folder: String,
    /// The ID of the command that began the chain, or `start`.
    pub first: String,
    /// The commands it ran, in order from the first, each once.
    #[serde(default)]
    pub ran: Vec<String>,
    /// The identifiers of `uses` that its whole work used.
    #[serde(default)]
    pub uses: Vec<String>,
    /// The commands whose own work used an identifier.
    #[serde(default)]
    pub own: Vec<OwnUses>,
    /// The commands for which the app's `acts_on` added something to the
    /// card, from a DukUI that has it; none from one that does not say.
    #[serde(default, rename = "acts-on")]
    pub acts_on: Option<Vec<String>>,
}

/// What one command's own work used.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OwnUses {
    /// The command's ID.
    pub command: String,
    /// The identifiers its work used.
    pub uses: Vec<String>,
}

impl Record {
    /// Reads a record.
    ///
    /// # Errors
    ///
    /// Why it is no record, or that a later DukUI wrote it.
    pub fn read(text: &str) -> Result<Record, String> {
        let record: Record = toml::from_str(text).map_err(|err| err.message().to_string())?;
        if record.format != RECORD_FORMAT {
            return Err(format!(
                "it is format {}, and this build reads format {RECORD_FORMAT}",
                record.format
            ));
        }
        Ok(record)
    }
}

/// Hands `update`, a SHA-256's, what the digest of a commands folder is of:
/// for each of `files`, its `*.toml` files by name, in the order of the
/// names' bytes, the name, a zero byte, the length in decimal, a zero byte
/// and the bytes.
pub fn feed_digest(files: &[(&str, &[u8])], mut update: impl FnMut(&[u8])) {
    let mut files: Vec<_> = files.to_vec();
    files.sort_unstable_by_key(|(name, _)| name.as_bytes());
    for (name, bytes) in files {
        update(name.as_bytes());
        update(&[0]);
        update(bytes.len().to_string().as_bytes());
        update(&[0]);
        update(bytes);
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    const RECORD: &str = "format = 1\nfolder = \"ab\"\nfirst = \"mail.send\"\n\
                          ran = [\"mail.send\", \"draft.sent\"]\nuses = [\"network.outbound\"]\n\
                          later = true\n\n[[own]]\ncommand = \"draft.sent\"\n\
                          uses = [\"network.outbound\"]\n";

    #[test]
    fn a_record_reads_and_a_key_it_does_not_know_is_passed_over() {
        let record = Record::read(RECORD).unwrap();
        assert_eq!(record.first, "mail.send");
        assert_eq!(record.ran, ["mail.send", "draft.sent"]);
        assert_eq!(record.own[0].command, "draft.sent");
        assert_eq!(record.acts_on, None);
        let said = Record::read(&format!("acts-on = [\"mail.send\"]\n{RECORD}")).unwrap();
        assert_eq!(said.acts_on, Some(vec!["mail.send".to_string()]));
    }

    #[test]
    fn a_text_that_is_no_record_or_is_of_a_later_format_is_refused() {
        assert!(Record::read("first = ").is_err());
        assert!(Record::read("format = 1\nfolder = \"ab\"\n").unwrap_err().contains("first"));
        let later = Record::read(&RECORD.replace("format = 1", "format = 2")).unwrap_err();
        assert_eq!(later, "it is format 2, and this build reads format 1");
    }

    #[test]
    fn the_digest_takes_each_name_length_and_text_in_the_names_order() {
        let mut fed = Vec::new();
        feed_digest(&[("b.toml", b"two"), ("a.toml", b"")], |bytes| fed.extend_from_slice(bytes));
        assert_eq!(fed, b"a.toml\x000\0b.toml\x003\0two");
    }
}
