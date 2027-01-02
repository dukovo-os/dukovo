// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How often the system itself went to the internet, and what for: the record
//! behind "Nothing about you is sent" in Settings' Overview, which a person
//! can go through line by line.
//!
//! Three services go out without being asked, and each writes files of its own:
//! timed(8) for the time, in [`TIME`], updated(8) for updates, in
//! [`UPDATES`], and bundled(8) for the apps, in [`APPS`]. What bundled asks for
//! an app that one person installed for themself is in a file that only they
//! read ([`apps_of`]): the name of a maker's server says which app it is.
//!
//! A line has the last time of a day in seconds since 1970, what for, how often
//! that day, and the server: never what was said. What nobody answered is not
//! in the first two files, as most often there was no network then; bundled
//! notes each server as it asks it.
//! `cat /system/state/timed/went-out` shows all that Settings has to go by.

use std::fmt::Write as _;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, fchown};
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::file::read_within;

/// timed(8)'s file.
pub const TIME: &str = "/system/state/timed/went-out";

/// updated(8)'s file.
pub const UPDATES: &str = "/system/state/sysupdate/went-out";

/// bundled(8)'s file: the servers of the catalogs, and those of the makers whose
/// apps are installed for everyone.
pub const APPS: &str = "/system/state/went-out/apps";

/// bundled(8)'s file of the makers' servers that it asks for the apps which the
/// person `uid` alone has.
#[must_use]
pub fn apps_of(uid: u32) -> PathBuf {
    PathBuf::from(format!("{APPS}-{uid}"))
}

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
    /// Whether apps have updates or known flaws, and their updates.
    Apps,
}

impl What {
    const WORDS: [(What, &str); 3] =
        [(What::Time, "time"), (What::Updates, "updates"), (What::Apps, "apps")];

    fn word(self) -> &'static str {
        match self {
            What::Time => "time",
            What::Updates => "updates",
            What::Apps => "apps",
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

/// The time of a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// In seconds since 1970.
    pub now: u64,
    /// Whether a server gave the time since the computer started. By a clock
    /// that may be years ahead, every line would be too old to be kept.
    pub is_set: bool,
}

/// Notes in `file`, which one program alone writes, that the system went to
/// the server `to` for `what` at `clock`, and lets go of what is older than
/// [`KEPT`] if that is sure. Everybody on the computer can read the file.
///
/// # Errors
///
/// Why it was not written. The old file is whole.
pub fn note(file: &Path, what: What, to: &str, clock: Clock) -> io::Result<()> {
    put(file, &noted(file, what, to, clock)?, None)
}

/// As [`note`], in a file that the person `uid` alone can read.
///
/// # Errors
///
/// As [`note`].
pub fn note_for(uid: u32, file: &Path, what: What, to: &str, clock: Clock) -> io::Result<()> {
    put(file, &noted(file, what, to, clock)?, Some(uid))
}

/// The text of `file` with the note in it.
fn noted(file: &Path, what: What, to: &str, clock: Clock) -> io::Result<String> {
    let now = clock.now;
    // A server's name comes from a settings file, and is one word there.
    let to: String = to.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
    if to.is_empty() || to.len() > NAME_MOST {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    // One that cannot be read is begun anew, or nothing were noted again.
    let mut all = read(file).unwrap_or_default();
    all.retain(|went| !clock.is_set || went.is_kept(now));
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
    Ok(text)
}

/// Writes `text` to `file`, whole or not at all, for everybody to read, or for
/// the person `owner` alone.
fn put(file: &Path, text: &str, owner: Option<u32>) -> io::Result<()> {
    let new = file.with_extension("new");
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    // One left behind would keep its mode.
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mode = if owner.is_some() { 0o600 } else { 0o644 };
    let mut written = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&new)?;
    if owner.is_some() {
        fchown(&written, owner, None)?;
    }
    written.write_all(text.as_bytes())?;
    fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn at(now: u64) -> Clock {
        Clock { now, is_set: true }
    }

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
        for (after, to) in
            [(0, "a.example"), (60, "a.example"), (90, "b.example"), (DAY, "a.example")]
        {
            note(&file, What::Time, to, at(NOON + after)).unwrap();
        }
        note(&file, What::Updates, "a.example", at(NOON + DAY)).unwrap();
        note(&file, What::Apps, "c.example", at(NOON + DAY)).unwrap();
        let went = |last, what, times, to: &str| Went { last, what, times, to: to.into() };
        let expected = [
            went(NOON + 60, What::Time, 2, "a.example"),
            went(NOON + 90, What::Time, 1, "b.example"),
            went(NOON + DAY, What::Time, 1, "a.example"),
            went(NOON + DAY, What::Updates, 1, "a.example"),
            went(NOON + DAY, What::Apps, 1, "c.example"),
        ];
        assert_eq!(read(&file).unwrap(), expected);
        let first = fs::read_to_string(&file).unwrap();
        assert_eq!(first.lines().next(), Some("1797163260 time 2 a.example"));
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_line_goes_after_90_days_and_with_a_clock_that_was_wrong() {
        let file = file("old");
        for now in [NOON, NOON + 400 * DAY, NOON + DAY] {
            note(&file, What::Time, "a.example", at(now)).unwrap();
        }
        let days = |file: &Path| -> Vec<u64> {
            read(file).unwrap().iter().map(|went| (went.last - NOON) / DAY).collect()
        };
        assert_eq!(days(&file), [1], "the clock was a year ahead, and older than that is old");
        note(&file, What::Time, "a.example", at(NOON + 90 * DAY)).unwrap();
        assert_eq!(days(&file), [1, 90]);
        note(&file, What::Time, "a.example", at(NOON + 91 * DAY)).unwrap();
        assert_eq!(days(&file), [90, 91]);
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn by_a_clock_that_nobody_set_no_line_is_too_old() {
        let file = file("unset");
        note(&file, What::Updates, "a.example", at(NOON)).unwrap();
        for now in [NOON + 400 * DAY, DAY] {
            note(&file, What::Updates, "a.example", Clock { now, is_set: false }).unwrap();
        }
        assert_eq!(read(&file).unwrap().len(), 3);
        note(&file, What::Updates, "a.example", at(NOON + DAY)).unwrap();
        let days: Vec<u64> = read(&file).unwrap().iter().map(|went| went.last).collect();
        assert_eq!(days, [NOON, NOON + DAY], "the clock is right again");
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_person_s_file_is_for_them_alone_and_everybody_s_for_everybody() {
        use std::os::unix::fs::MetadataExt;
        let file = file("own");
        let theirs = file.with_file_name("apps-of-one");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(theirs.with_extension("new"), "left behind").unwrap();
        let uid = fs::metadata(file.parent().unwrap()).unwrap().uid();
        note_for(uid, &theirs, What::Apps, "a.example", at(NOON)).unwrap();
        note(&file, What::Apps, "b.example", at(NOON)).unwrap();
        let mode = |file: &Path| fs::metadata(file).unwrap().mode() & 0o777;
        assert_eq!(mode(&theirs), 0o600);
        assert_eq!(mode(&file) & 0o644, 0o644);
        assert_eq!(read(&theirs).unwrap()[0].to, "a.example");
        assert_eq!(apps_of(1000), Path::new("/system/state/went-out/apps-1000"));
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
            note(&file, What::Time, &format!("{number}.example"), at(NOON)).unwrap();
        }
        let all = read(&file).unwrap();
        assert_eq!((all.len(), all[0].to.as_str()), (LINES_MOST, "1.example"));
        assert!(note(&file, What::Time, " \n", at(NOON)).is_err());
        note(&file, What::Time, "a b\nc", at(NOON)).unwrap();
        assert_eq!(read(&file).unwrap().last().unwrap().to, "abc", "a name is one word");
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
    /// Where what a service sends without being asked is seen.
    #[derive(Debug, PartialEq)]
    enum Seen {
        /// In this file.
        Noted(&'static str),
        /// In no file, as Settings and dukovo-privacy(7) say, for this reason.
        NotNoted(&'static str),
    }

    /// Every service of the system that may reach the network, and where what it
    /// sends by itself is seen. A service that joins them is noted, or named
    /// here and in dukovo-privacy(7) with why it is not, and then the words
    /// under "See each" are looked at again (`promise-each-not`).
    const SERVICES: [(&str, Seen); 21] = {
        const HERE: Seen = Seen::NotNoted("it stays in the person's own network");
        const SET_UP: Seen = Seen::NotNoted("an administrator set it up to go there");
        const ASKED: Seen = Seen::NotNoted("a person or their program asks for it");
        [
            ("alertd", SET_UP),
            ("authd", ASKED),
            ("backup", SET_UP),
            ("bundled", Seen::Noted(APPS)),
            ("certd", SET_UP),
            ("cloud-setup", HERE),
            ("consoled", ASKED),
            ("discoverd", HERE),
            ("dukovo-canary-report", SET_UP),
            ("encryption", SET_UP),
            ("logforward", SET_UP),
            ("netd", HERE),
            ("netlog", SET_UP),
            ("reportd", ASKED),
            ("resolved", ASKED),
            ("serial-console", ASKED),
            ("sysupdate-stage", ASKED),
            ("timed", Seen::Noted(TIME)),
            ("timerd", ASKED),
            ("updated", Seen::Noted(UPDATES)),
            ("wgd", SET_UP),
        ]
    };

    #[test]
    fn every_service_that_reaches_the_network_is_noted_or_named_as_not_noted() {
        let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut reach = Vec::new();
        for entry in fs::read_dir(tree.join("userspace/defaults/spark/services")).unwrap() {
            let path = entry.unwrap().path();
            let text = fs::read_to_string(&path).unwrap();
            // What only listens answers, and sends nothing by itself.
            let goes = |line: &str| {
                let key = line.split('=').next().unwrap_or_default().trim();
                key.starts_with("network.") && key != "network.listen"
            };
            if text.lines().any(goes) {
                reach.push(path.file_stem().unwrap().to_str().unwrap().to_owned());
            }
        }
        reach.sort();
        assert_eq!(reach, SERVICES.map(|(name, _)| name));
        let privacy = fs::read_to_string(tree.join("docs/man/dukovo-privacy.7.scd")).unwrap();
        let sent = privacy.split("# SENT ON ITS OWN").nth(1).unwrap();
        for (name, seen) in SERVICES {
            assert!(sent.contains(&format!("*{name}*")), "dukovo-privacy(7) has no {name}");
            if let Seen::Noted(file) = seen {
                assert!(privacy.contains(&format!("_{file}_")), "it does not name {file}");
            }
        }
    }
}
