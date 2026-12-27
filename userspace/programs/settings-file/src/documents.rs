// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What documents.json(5) holds: how the apps that have documents save
//! them, how many earlier versions docd keeps, and the paper they print on.
//!
//! Two files hold it, as desktop.json(5) is held: the system's, [`SYSTEM`],
//! for everyone, and the person's own, [`PERSONAL`] in their home folder,
//! which is laid over it key by key. DukUI, docd and the Settings program
//! read it here, so that all of them take it for the same.
//!
//! [`KEYS`] is the one table of the keys. A key more is a field with its
//! default, and a line there.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::laid::{self, Laid, Lay, Whose, put};

/// The system's file, for everyone.
pub const SYSTEM: &str = "/system/settings/documents.json";

/// The person's own file, in their home folder.
pub const PERSONAL: &str = ".config/documents.json";

/// How much of a drive the versions of one app may take, in percent.
pub const PERCENT: std::ops::RangeInclusive<u32> = 1..=20;

/// When a document is saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    /// As the person works, with nothing for them to do.
    #[default]
    ByItself,
    /// When they say so.
    WhenAsked,
}

impl How {
    /// The words of `saving.how`.
    pub const WORDS: [(&str, How); 2] =
        [("by-itself", How::ByItself), ("when-asked", How::WhenAsked)];
}

/// How documents are saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saving {
    /// `saving.how`.
    pub how: How,
    /// `saving.when_leaving`: whether one that is saved when asked is also
    /// saved as the person goes to another window.
    pub when_leaving: bool,
}

/// What docd(8) keeps of a document's past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Versions {
    /// `versions.keep`: whether it keeps versions.
    pub keep: bool,
    /// `versions.percent`: how much of a drive those of one app may take,
    /// in percent ([`PERCENT`]).
    pub percent: u32,
}

/// A size of paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    /// 8.5 by 11 inches.
    Letter,
    /// 210 by 297 millimeters.
    A4,
}

impl Paper {
    /// The words of `paper`.
    pub const WORDS: [(&str, Paper); 2] = [("letter", Paper::Letter), ("a4", Paper::A4)];
}

/// The settings of documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Documents {
    /// `saving`.
    pub saving: Saving,
    /// `versions`.
    pub versions: Versions,
    /// `paper`; none for that of the person's country, which the
    /// program that prints knows.
    pub paper: Option<Paper>,
    /// The keys that the person's file does not change, such as
    /// `versions.keep`.
    pub fixed: BTreeSet<String>,
}

impl Default for Documents {
    fn default() -> Documents {
        Documents {
            saving: Saving::default(),
            versions: Versions { keep: true, percent: 5 },
            paper: None,
            fixed: BTreeSet::new(),
        }
    }
}

/// Every key but `fixed`.
const KEYS: &[(&str, Lay<Documents>)] = &[
    ("saving.how", |set, file, key, value| {
        put(&mut set.saving.how, file.word(key, value, &How::WORDS));
    }),
    ("saving.when_leaving", |set, file, key, value| {
        put(&mut set.saving.when_leaving, file.flag(key, value));
    }),
    ("versions.keep", |set, file, key, value| put(&mut set.versions.keep, file.flag(key, value))),
    ("versions.percent", |set, file, key, value| {
        put(&mut set.versions.percent, file.whole(key, value, &PERCENT));
    }),
    ("paper", |set, file, key, value| {
        put(&mut set.paper, file.word(key, value, &Paper::WORDS).map(Some));
    }),
];

impl Laid for Documents {
    const SYSTEM: &'static str = SYSTEM;
    const KEYS: &'static [(&'static str, Lay<Documents>)] = KEYS;
    const KNOWN_BY: &'static str = "DukUI";
    const EXAMPLE: &'static str = "versions.keep";

    fn fixed(&mut self) -> &mut BTreeSet<String> {
        &mut self.fixed
    }
}

impl Documents {
    /// Lays the settings of `text`, the JSON of the file `file`, over
    /// these: `whose` says if it is the system's file or the person's.
    /// Returns what is wrong in the text, a line for each thing; a key
    /// that is wrong stays as it was, and so does one that is fixed.
    pub fn lay(&mut self, file: &str, text: &str, whose: Whose) -> Vec<String> {
        laid::lay(self, file, text, whose)
    }

    /// The names of the keys, such as `versions.keep`, but `fixed`.
    pub fn keys() -> impl Iterator<Item = &'static str> {
        KEYS.iter().map(|(name, _)| *name)
    }

    /// The setting `key` as the file would have it. Nothing for no key of
    /// the file's, and for `paper` while neither file has it.
    #[must_use]
    pub fn value(&self, key: &str) -> Option<Value> {
        Some(match key {
            "saving.how" => laid::word(&How::WORDS, &self.saving.how),
            "saving.when_leaving" => json!(self.saving.when_leaving),
            "versions.keep" => json!(self.versions.keep),
            "versions.percent" => json!(self.versions.percent),
            "paper" => laid::word(&Paper::WORDS, &self.paper?),
            _ => return None,
        })
    }

    /// Whether the system's file fixes the key `key`, such as
    /// `versions.keep`: the person's file does not change it, so a program
    /// offers no change of it.
    #[must_use]
    pub fn is_fixed(&self, key: &str) -> bool {
        self.fixed.contains(key)
    }

    /// The settings of the system's file `system` with the person's
    /// `personal` laid over them, and what is wrong in the two. A file
    /// that is not there is not wrong.
    #[must_use]
    pub fn read(system: &Path, personal: Option<&Path>) -> (Documents, Vec<String>) {
        laid::read_both(system, personal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid(system: &Value, person: &Value) -> (Documents, Vec<String>) {
        let mut documents = Documents::default();
        let mut wrong = documents.lay("system", &system.to_string(), Whose::System);
        wrong.extend(documents.lay("person", &person.to_string(), Whose::Person));
        (documents, wrong)
    }

    #[test]
    fn with_no_key_documents_save_by_themselves_and_versions_are_kept() {
        let (documents, wrong) = laid(&json!({}), &json!({}));
        assert_eq!((documents.saving.how, documents.saving.when_leaving), (How::ByItself, false));
        assert_eq!(documents.versions, Versions { keep: true, percent: 5 });
        assert_eq!((documents.paper, wrong), (None, vec![]));
    }

    #[test]
    fn every_key_is_read() {
        let system = json!({"versions": {"percent": 10}, "paper": "a4"});
        let person = json!({
            "saving": {"how": "when-asked", "when_leaving": true},
            "versions": {"keep": false},
            "paper": "letter",
        });
        let read = Documents {
            saving: Saving { how: How::WhenAsked, when_leaving: true },
            versions: Versions { keep: false, percent: 10 },
            paper: Some(Paper::Letter),
            fixed: BTreeSet::new(),
        };
        assert_eq!(laid(&system, &person), (read, vec![]));
    }

    #[test]
    fn a_mistake_costs_its_own_key_alone_and_is_said() {
        let person = json!({
            "saving": {"how": "never", "when_leaving": "yes"},
            "versions": {"keep": false, "percent": 21},
            "paper": "a5",
        });
        let (documents, wrong) = laid(&json!({}), &person);
        let versions = Versions { keep: false, percent: 5 };
        assert_eq!(documents, Documents { versions, ..Documents::default() });
        assert_eq!(wrong.len(), 4, "{wrong:?}");
    }

    #[test]
    fn what_the_system_fixes_stays() {
        let system = json!({"versions": {"keep": false}, "fixed": ["versions.keep"]});
        let (documents, wrong) = laid(&system, &json!({"versions": {"keep": true}}));
        assert_eq!((documents.versions.keep, documents.is_fixed("versions.keep")), (false, true));
        assert_eq!(wrong.len(), 1, "{wrong:?}");
    }

    #[test]
    fn what_a_key_is_said_to_be_reads_as_the_same_setting() {
        let other = Documents {
            saving: Saving { how: How::WhenAsked, when_leaving: true },
            versions: Versions { keep: false, percent: 12 },
            paper: Some(Paper::A4),
            fixed: BTreeSet::new(),
        };
        let mut read = Documents::default();
        for key in Documents::keys() {
            let value = other.value(key).unwrap();
            assert_ne!(Documents::default().value(key).as_ref(), Some(&value), "{key}");
            let file = match key.split_once('.') {
                Some((group, within)) => json!({ group: { within: value } }),
                None => json!({ key: value }),
            };
            assert_eq!(read.lay("said", &file.to_string(), Whose::Person), [""; 0], "{key}");
        }
        assert_eq!(read, other);
        // The country's paper is no value of the file's.
        assert_eq!(Documents::default().value("paper"), None);
        assert_eq!(Documents::default().value("versions.count"), None);
    }
}
