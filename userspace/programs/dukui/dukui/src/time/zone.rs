// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Time zones, by their IANA names.

use std::cmp::Ordering;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{LazyLock, PoisonError, RwLock};

use super::ParseError;

/// Where the time zone files are on Dukovo.
const ZONEINFO: &str = "/system/resources/zoneinfo";

/// Where a machine that is not Dukovo keeps them, which is where the
/// tests find them.
const HOST_ZONEINFO: &str = "/usr/share/zoneinfo";

/// The zones loaded so far, each held for the life of the process, which
/// is what lets a [`TimeZone`] be a number.
static LOADED: LazyLock<RwLock<Vec<Loaded>>> =
    LazyLock::new(|| RwLock::new(vec![Loaded { name: "UTC", zone: jiff::tz::TimeZone::UTC }]));

struct Loaded {
    /// The name, kept as long as the zone is, so that reading and comparing
    /// it copies and allocates nothing.
    name: &'static str,
    zone: jiff::tz::TimeZone,
}

/// Names a time zone: the rules that say what a clock shows at an instant, and
/// when its clocks change. It is a small number that names an entry in the
/// time zone data, so it is copied and compared as one.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeZone(u32);

impl TimeZone {
    /// Coordinated Universal Time, whose clocks never change.
    pub const UTC: TimeZone = TimeZone(0);

    /// The zone the IANA name `name` gives (`America/Denver`), or `None`
    /// for a name the time zone data does not know.
    #[must_use]
    pub fn named(name: &str) -> Option<TimeZone> {
        if let Some(found) = TimeZone::loaded(name) {
            return Some(found);
        }
        // The file is read with no lock held, so a thread that names or
        // prints another zone does not wait for the disk.
        let zone = read(name)?;
        let mut loaded = LOADED.write().unwrap_or_else(PoisonError::into_inner);
        // Another thread may have loaded the same zone meanwhile.
        if let Some(position) = loaded.iter().position(|loaded| loaded.name == name) {
            return Some(TimeZone(u32::try_from(position).ok()?));
        }
        // A zone is held for the life of the process, and so is its name.
        loaded.push(Loaded { name: Box::leak(name.into()), zone });
        Some(TimeZone(u32::try_from(loaded.len() - 1).ok()?))
    }

    /// The zone of `name` if it has been loaded.
    fn loaded(name: &str) -> Option<TimeZone> {
        let loaded = LOADED.read().unwrap_or_else(PoisonError::into_inner);
        let position = loaded.iter().position(|loaded| loaded.name == name)?;
        Some(TimeZone(u32::try_from(position).ok()?))
    }

    /// The zone's IANA name.
    #[must_use]
    pub fn name(self) -> String {
        self.name_ref().to_owned()
    }

    fn name_ref(self) -> &'static str {
        self.with(|loaded| loaded.name)
    }

    pub(crate) fn to_jiff(self) -> jiff::tz::TimeZone {
        self.with(|loaded| loaded.zone.clone())
    }

    fn with<R>(self, f: impl FnOnce(&Loaded) -> R) -> R {
        let loaded = LOADED.read().unwrap_or_else(PoisonError::into_inner);
        let index = usize::try_from(self.0).expect("a zone's number is an index of the list");
        f(&loaded[index])
    }
}

/// The zone `name` names in the time zone files, if there is one. A name
/// is a path of plain parts below the folder, so `../../etc/passwd` is no
/// zone.
fn read(name: &str) -> Option<jiff::tz::TimeZone> {
    let plain = !name.is_empty()
        && name.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    if !plain {
        return None;
    }
    // A preview shows the same on every developer's computer and a test
    // finds the same, so the SDK's files come before that computer's own.
    #[cfg(feature = "testing")]
    let given = crate::sdk_files::resources().map(|folder| folder.join("zoneinfo"));
    #[cfg(not(feature = "testing"))]
    let given = None;
    let folders = given.into_iter().chain([ZONEINFO, HOST_ZONEINFO].map(PathBuf::from));
    first_in(folders, name)
}

/// The zone of the first of `folders` that has a file for `name`.
fn first_in(mut folders: impl Iterator<Item = PathBuf>, name: &str) -> Option<jiff::tz::TimeZone> {
    folders.find_map(|folder| {
        let data = std::fs::read(folder.join(name)).ok()?;
        jiff::tz::TimeZone::tzif(name, &data).ok()
    })
}

impl fmt::Debug for TimeZone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TimeZone({})", self.name())
    }
}

impl fmt::Display for TimeZone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Zones order by name, so a list of them sorts the way a person reads
/// it, not in the order the process loaded them.
impl PartialOrd for TimeZone {
    fn partial_cmp(&self, other: &TimeZone) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for TimeZone {
    fn cmp(&self, other: &TimeZone) -> Ordering {
        self.name_ref().cmp(other.name_ref())
    }
}

impl FromStr for TimeZone {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<TimeZone, ParseError> {
        TimeZone::named(text)
            .ok_or_else(|| ParseError::new("a time zone the system knows (America/Denver)", text))
    }
}

as_text!(TimeZone, "the IANA name of a time zone (America/Denver)");

/// Its name.
impl crate::recording::kept::Own for TimeZone {
    fn keep(&self) -> Result<serde_json::Value, crate::recording::kept::Unkept> {
        Ok(self.name().into())
    }

    fn back(from: &serde_json::Value) -> Option<TimeZone> {
        TimeZone::named(from.as_str()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_is_of_the_first_folder_that_has_it() {
        let folder = std::env::temp_dir().join(format!("dukui-zones-{}", std::process::id()));
        let [given, own] = ["given", "own"].map(|name| folder.join(name));
        // A file of the zone data with no change in it: its offset is that
        // of the text at its end.
        let fixed = |rule: &str| {
            let header = [b"TZif2".as_slice(), &[0; 15], &counts()].concat();
            let times = [0, 0, 0, 0, 0, 0, b'A', b'B', b'C', 0];
            [&header, &times[..], &header, &times[..], b"\n", rule.as_bytes(), b"\n"].concat()
        };
        for (folder, rule) in [(&given, "ABC-1"), (&own, "ABC-2")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("One"), fixed(rule)).unwrap();
        }
        std::fs::write(own.join("Two"), fixed("ABC-2")).unwrap();
        let offset = |name| {
            let zone = first_in([given.clone(), own.clone()].into_iter(), name)?;
            Some(zone.to_offset(jiff::Timestamp::UNIX_EPOCH).seconds() / 3600)
        };
        let found = ["One", "Two", "Three"].map(offset);
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(found, [Some(1), Some(2), None]);
    }

    /// The counts of a file with one kind of time, whose name has four
    /// bytes, and nothing else.
    fn counts() -> [u8; 24] {
        let mut counts = [0; 24];
        (counts[19], counts[23]) = (1, 4);
        counts
    }
}
