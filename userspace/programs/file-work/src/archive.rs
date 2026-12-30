// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is said of packing files into an archive and of unpacking one, in
//! [`Act::Pack`](crate::plan::Act::Pack) and
//! [`Act::Unpack`](crate::plan::Act::Unpack).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::plan::Act;

/// The most members of a ZIP file that is read, and so of one that is
/// packed.
pub const ZIP_MEMBERS_MOST: u64 = 1_000_000;

/// The most bytes that the names of a ZIP file's members have together.
///
/// The reader of an archive holds every member at once, in the memory that
/// it has (`file_inside::words::MEMORY`, 384 MiB): for a million of them
/// about 130 MiB beside their names. An average name of 167 bytes, folders
/// and all, is within this.
pub const ZIP_NAMES_MOST: u64 = 160 << 20;

/// How things are packed: each item goes into the one archive that is the
/// first one's `to`, in which its name is all that is left of its path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    /// As what.
    pub format: Format,
    /// Whether the archive opens only with a password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// That password. docd keeps it to itself until the job asks for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Password>,
    /// Whether the items go to the Trash once the archive is whole.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub throw: bool,
}

/// How an archive, the item, is unpacked: into a folder that is its `to`,
/// or, where it holds a single thing, that thing beside `to`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unpack {
    /// The encoding of names that do not say theirs, by its label on the
    /// web, or `cp437`, that of the first PC, which old ZIP files have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub names: Option<String>,
    /// The password, likewise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<Password>,
}

/// The formats that things are packed as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    /// ZIP, which every system opens.
    Zip,
    /// A TAR file packed with Zstandard: small, fast, and with the rights
    /// of each file.
    TarZst,
    /// 7Z, the smallest, and the slowest.
    #[serde(rename = "7z")]
    SevenZ,
}

impl Format {
    /// Each of them.
    pub const ALL: [Format; 3] = [Format::Zip, Format::TarZst, Format::SevenZ];

    /// The ending of its files' names, with the full stop.
    #[must_use]
    pub fn ending(self) -> &'static str {
        match self {
            Format::Zip => ".zip",
            Format::TarZst => ".tar.zst",
            Format::SevenZ => ".7z",
        }
    }

    /// The format of a file called `name`, by its ending.
    #[must_use]
    pub fn of(name: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|format| {
            let at = name.len().checked_sub(format.ending().len());
            let ending = at.and_then(|at| name.get(at..));
            ending.is_some_and(|ending| ending.eq_ignore_ascii_case(format.ending()))
        })
    }

    /// Whether it can be locked with a password.
    #[must_use]
    pub fn locks(self) -> bool {
        self != Format::TarZst
    }
}

/// A password. No message shows it by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Password(pub String);

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(..)")
    }
}

/// Why something was not packed or unpacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Trouble {
    /// The archive is broken there, or cut short.
    Damaged,
    /// It opens with another password than the rest.
    Locked,
    /// It is packed in a way that is not read here.
    Method,
    /// It would have gone, or led, out of the folder it is unpacked into.
    Outside,
    /// It unpacks to more than a thousand times its size, or to more than a
    /// million things: the job asks whether it goes on.
    Swells,
    /// It has more files, or longer names, than one ZIP file is read with
    /// ([`ZIP_MEMBERS_MOST`], [`ZIP_NAMES_MOST`]).
    TooMany,
}

impl Act {
    /// Takes the password out: what is written down of a job has none, and
    /// the job asks for it.
    pub fn take_password(&mut self) -> Option<Password> {
        match self {
            Act::Pack(pack) => {
                let password = pack.password.take();
                pack.locked |= password.is_some();
                password
            }
            Act::Unpack(unpack) => unpack.password.take(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Format, Pack, Password, Unpack};
    use crate::plan::Act;

    #[test]
    fn a_password_leaves_no_trace_in_what_is_written_down() {
        let password = Password("s3cret".into());
        let pack = Pack {
            format: Format::SevenZ,
            locked: false,
            password: Some(password.clone()),
            throw: false,
        };
        let mut pack = Act::Pack(pack);
        let mut unpack = Act::Unpack(Unpack { names: None, password: Some(password.clone()) });
        for act in [&mut pack, &mut unpack] {
            assert!(serde_json::to_string(act).unwrap().contains("s3cret"));
            assert!(!format!("{act:?}").contains("s3cret"));
            assert_eq!(act.take_password(), Some(password.clone()));
            assert_eq!(act.take_password(), None);
        }
        let line = |act: &Act| serde_json::to_string(act).unwrap();
        assert_eq!(line(&pack), r#"{"pack":{"format":"7z","locked":true}}"#);
        assert_eq!(line(&unpack), r#"{"unpack":{}}"#);
    }
}
