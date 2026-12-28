// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the folder of one document says of it: `index.json`.

use std::io;

use file_work::plan::Moment;
use file_work::versions::{Keeper, Kept, Version};
use serde::{Deserialize, Serialize};

/// The form of the file. One with a higher number is by a later docd, and is
/// left alone.
const FORM: u32 = 1;

/// Which file a document is on its drive, whatever its name. A number alone
/// is given to another file once the first is gone; with the moment at which
/// the file was made it is that file's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Identity {
    /// Its number on the drive.
    pub number: u64,
    /// When it was made.
    pub made: Moment,
}

/// A version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// Its number, which is the name of its file too. No number is given
    /// twice, and a higher one is a later version, whatever the clock said.
    pub number: u64,
    /// When it was kept, by the clock on the wall then.
    pub moment: Moment,
    /// From when its age counts, in seconds from 1970, by a clock that was
    /// set; none until such a clock saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// Its size.
    pub size: u64,
    /// At what moment of the person's work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Kept>,
    /// Who kept it.
    pub by: Keeper,
}

/// The highest number that a list can say was given last: there are as many
/// after it.
pub const LAST_MAX: u64 = u64::MAX / 2;

impl Row {
    /// Whether it counts for `app` ([`Keeper::app`]).
    #[must_use]
    pub fn is_of(&self, app: &str) -> bool {
        self.by.app() == Some(app)
    }

    /// As a program is told of it.
    #[must_use]
    pub fn version(&self) -> Version {
        Version {
            id: self.number.to_string(),
            moment: self.moment,
            size: self.size,
            why: self.why,
            by: self.by.clone(),
        }
    }
}

/// A document and its versions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// See [`FORM`].
    pub(super) form: u32,
    /// Where the document was last: a path from the top of its drive, or a
    /// whole one for what is on the drive of the home.
    pub path: String,
    /// Whether it was not there when docd looked: another file that is there
    /// now is another document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
    /// Which file it was last, if the drive says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<Identity>,
    /// When something of that file was changed last before its newest version
    /// was kept or found to be the same: it need not be read again as long as
    /// this is so. None if it was too short before that to tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Moment>,
    /// The number given last.
    pub last: u64,
    /// The versions, the first one first.
    pub rows: Vec<Row>,
}

impl Index {
    /// That of a document at `path` with no versions.
    #[must_use]
    pub fn new(path: String, identity: Option<Identity>) -> Index {
        let (away, changed, last, rows) = (false, None, 0, Vec::new());
        Index { form: FORM, path, away, identity, changed, last, rows }
    }

    /// The one that `text` holds.
    ///
    /// # Errors
    ///
    /// `InvalidData` when it is none, or one of a later docd.
    pub fn read(text: &[u8]) -> io::Result<Index> {
        let odd = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
        let index: Index = serde_json::from_slice(text).map_err(|why| odd(why.to_string()))?;
        if index.form > FORM {
            return Err(odd(format!("its form is {}, by a later docd", index.form)));
        }
        let rise = index.rows.is_sorted_by(|a, b| a.number < b.number);
        if !rise || index.rows.last().is_some_and(|row| row.number > index.last) {
            return Err(odd("its numbers do not rise".into()));
        }
        if index.last > LAST_MAX {
            return Err(odd("there are no numbers left".into()));
        }
        Ok(index)
    }

    /// That of the versions `rows` of a document of which nothing else is
    /// known: it is nobody's.
    #[must_use]
    pub fn found(rows: Vec<Row>) -> Index {
        let last = rows.last().map_or(0, |row| row.number);
        Index { away: true, last, rows, ..Index::new(String::new(), None) }
    }

    /// Whether nothing is known of the document but its versions.
    #[must_use]
    pub fn is_found(&self) -> bool {
        self.away && self.path.is_empty()
    }

    /// About how many bytes it takes in memory.
    #[must_use]
    pub fn weight(&self) -> u64 {
        let by = |by: &Keeper| if let Keeper::App(id) = by { id.len() } else { 0 };
        let rows: usize = self.rows.iter().map(|row| size_of::<Row>() + by(&row.by)).sum();
        (size_of::<Index>() + self.path.len() + rows) as u64
    }

    /// The version with the number `number`.
    #[must_use]
    pub fn row(&self, number: u64) -> Option<&Row> {
        self.rows.iter().find(|row| row.number == number)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use file_work::plan::Moment;
    use file_work::versions::{Keeper, Kept};

    use super::{Identity, Index, Row};

    /// Version `number`, of `size` bytes, kept at `at` by a clock that was
    /// set.
    pub(in crate::versions) fn row(number: u64, at: i64, size: u64) -> Row {
        let by = Keeper::App("org.one".into());
        Row { number, moment: Moment(at, 0), since: Some(at), size, why: Some(Kept::Saved), by }
    }

    #[test]
    fn it_is_read_as_it_was_written_and_nothing_odd_is() {
        let identity = Identity { number: 7, made: Moment(5, 9) };
        let mut index = Index::new("a/b.txt".into(), Some(identity));
        index.rows = vec![row(1, 5, 3), Row { since: None, why: None, ..row(4, 6, 3) }];
        index.last = 4;
        let text = serde_json::to_vec(&index).unwrap();
        assert_eq!(Index::read(&text).unwrap(), index);
        for odd in [
            Index { last: 3, ..index.clone() },
            Index { rows: vec![row(2, 5, 3), row(2, 6, 3)], ..index.clone() },
            Index { form: 2, ..index.clone() },
            // There is no number after it.
            Index { last: u64::MAX, ..index.clone() },
        ] {
            assert!(Index::read(&serde_json::to_vec(&odd).unwrap()).is_err(), "{odd:?}");
        }
        assert!(Index::read(&text[..text.len() / 2]).is_err());
    }
}
