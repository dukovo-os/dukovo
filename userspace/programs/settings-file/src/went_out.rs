// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How often the system itself went to the internet, and what for: the record
//! behind "Nothing about you is sent" in Settings' Overview, which a person
//! can go through line by line.
//!
//! Two services go out without being asked, and each writes a file of its own:
//! timed(8) for the time, in [`TIME`], and updated(8) for updates, in
//! [`UPDATES`]. A line has the last time of a day in seconds since 1970, what
//! for, how often that day, and the server: never what was said. What nobody
//! answered is not in it, as most often there was no network then.
//! `cat /system/state/timed/went-out` shows all that Settings has to go by.

use std::fmt::Write as _;
use std::path::Path;
use std::{fs, io};

use crate::file::read_within;

/// timed(8)'s file.
pub const TIME: &str = "/system/state/timed/went-out";

/// updated(8)'s file.
pub const UPDATES: &str = "/system/state/sysupdate/went-out";

/// How long a line is kept, in seconds.
pub const KEPT: u64 = 90 * DAY;

const DAY: u64 = 24 * 60 * 60;

/// The most lines of a file: five servers on each of the days that are kept.
/// The oldest go first.
const LINES_MOST: usize = 450;

/// The most characters of a server's name, as many as a name can have.
const NAME_MOST: usize = 253;

/// The most bytes of a file that are read, which its lines at their longest
/// fit in.
const FILE_MOST: u64 = 256 * 1024;

/// What the system goes out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The time, to keep the clock right.
    Time,
    /// Whether there are updates, and the updates.
    Updates,
}

impl What {
    const WORDS: [(What, &str); 2] = [(What::Time, "time"), (What::Updates, "updates")];

    fn word(self) -> &'static str {
        match self {
            What::Time => "time",
            What::Updates => "updates",
        }
    }
}

/// How often the system went to one server for one thing on one day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Went {
    /// The last time of that day, in seconds since 1970.
    pub last: u64,
    /// What for.
    pub what: What,
    /// How often. Days are those of the universal time.
    pub times: u32,
    /// The server's name.
    pub to: String,
}

impl Went {
    fn read(line: &str) -> Option<Went> {
        let mut words = line.split(' ');
        let last = words.next()?.parse().ok()?;
        let what = words.next()?;
        let what = What::WORDS.iter().find(|(_, word)| *word == what)?.0;
        let times = words.next()?.parse().ok()?;
        let to = words.next().filter(|to| !to.is_empty() && to.len() <= NAME_MOST)?;
        words.next().is_none().then(|| Went { last, what, times, to: to.to_owned() })
    }

    fn is_kept(&self, now: u64) -> bool {
        // A clock that was wrong wrote what lies after today.
        now.saturating_sub(self.last) < KEPT && self.last < now.saturating_add(DAY)
    }
}

/// The record in `file`, the oldest first; empty where nothing went out yet.
/// A line that does not read is passed over.
///
/// # Errors
///
/// Why the file cannot be read.
pub fn read(file: &Path) -> io::Result<Vec<Went>> {
    let text = read_within(file, FILE_MOST)?.unwrap_or_default();
    Ok(text.lines().filter_map(Went::read).take(LINES_MOST).collect())
}

/// Notes in `file`, which one program alone writes, that the system went to
/// the server `to` for `what` at `now`, in seconds since 1970, and lets go of
/// what is older than [`KEPT`]. Everybody on the computer can read the file.
///
/// # Errors
///
/// Why it was not written. The old file is whole.
pub fn note(file: &Path, what: What, to: &str, now: u64) -> io::Result<()> {
    // A server's name comes from a settings file, and is one word there.
    let to: String = to.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
    if to.is_empty() || to.len() > NAME_MOST {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    // One that cannot be read is begun anew, or nothing were noted again.
    let mut all = read(file).unwrap_or_default();
    all.retain(|went| went.is_kept(now));
    let same =
        |went: &&mut Went| went.last / DAY == now / DAY && went.what == what && went.to == to;
    if let Some(went) = all.iter_mut().find(same) {
        (went.last, went.times) = (now, went.times.saturating_add(1));
    } else {
        all.push(Went { last: now, what, times: 1, to });
    }
    let over = all.len().saturating_sub(LINES_MOST);
    let mut text = String::new();
    for Went { last, what, times, to } in &all[over..] {
        // Writing to a string does not fail.
        let _ = writeln!(text, "{last} {} {times} {to}", what.word());
    }
    let new = file.with_extension("new");
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(&new, text)?;
    fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Noon of a day.
    const NOON: u64 = 20_800 * DAY + DAY / 2;

    fn file(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("went-out-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder.join("went-out")
    }

    #[test]
    fn a_day_has_one_line_for_each_server_with_how_often_and_the_last_time() {
        let file = file("days");
        assert_eq!(read(&file).unwrap(), [], "nothing went out yet");
        for (at, to) in [(0, "a.example"), (60, "a.example"), (90, "b.example"), (DAY, "a.example")]
        {
            note(&file, What::Time, to, NOON + at).unwrap();
        }
        note(&file, What::Updates, "a.example", NOON + DAY).unwrap();
        let went = |last, what, times, to: &str| Went { last, what, times, to: to.into() };
        let expected = [
            went(NOON + 60, What::Time, 2, "a.example"),
            went(NOON + 90, What::Time, 1, "b.example"),
            went(NOON + DAY, What::Time, 1, "a.example"),
            went(NOON + DAY, What::Updates, 1, "a.example"),
        ];
        assert_eq!(read(&file).unwrap(), expected);
        let first = fs::read_to_string(&file).unwrap();
        assert_eq!(first.lines().next(), Some("1797163260 time 2 a.example"));
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_line_goes_after_90_days_and_with_a_clock_that_was_wrong() {
        let file = file("old");
        for at in [NOON, NOON + 400 * DAY, NOON + DAY] {
            note(&file, What::Time, "a.example", at).unwrap();
        }
        let days = |file: &Path| -> Vec<u64> {
            read(file).unwrap().iter().map(|went| (went.last - NOON) / DAY).collect()
        };
        assert_eq!(days(&file), [1], "the clock was a year ahead, and older than that is old");
        note(&file, What::Time, "a.example", NOON + 90 * DAY).unwrap();
        assert_eq!(days(&file), [1, 90]);
        note(&file, What::Time, "a.example", NOON + 91 * DAY).unwrap();
        assert_eq!(days(&file), [90, 91]);
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_record_stays_short_and_what_does_not_read_costs_its_line_alone() {
        let file = file("bounds");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let odd = "x time 1 a.example\n1 mail 1 a.example\n1 time 1\n1 time 1 a b\n\n";
        fs::write(&file, format!("{odd}{NOON} time 3 a.example\n")).unwrap();
        assert_eq!(read(&file).unwrap().len(), 1);
        for number in 0..=LINES_MOST {
            note(&file, What::Time, &format!("{number}.example"), NOON).unwrap();
        }
        let all = read(&file).unwrap();
        assert_eq!((all.len(), all[0].to.as_str()), (LINES_MOST, "1.example"));
        assert!(note(&file, What::Time, " \n", NOON).is_err());
        note(&file, What::Time, "a b\nc", NOON).unwrap();
        assert_eq!(read(&file).unwrap().last().unwrap().to, "abc", "a name is one word");
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
