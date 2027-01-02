// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files and folders as they were, from the snapshots of the place they are
//! in (ADR 1233).
//!
//! The page "Previous versions" of a file lists its [`versions`], and a
//! window goes to a folder at one of its [`moments`]. Both wait for the
//! disk, so they go to `cx.spawn_blocking`.
//!
//! A folder as it was is a folder like others, which nobody can write to:
//! its rows are read by [`Folder`](crate::list::Folder) at [`Was::path`].
//! What of them is there no longer, [`names_now`] tells.

use std::collections::HashSet;
use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dukui::time::{Date, DateTime};
use dukui::{Text, format, t};
pub use file_versions::Back;
use file_versions::{Earlier, Often, Settings, Snapshot};
use file_work::ask::Saying;
use file_work::plan::Moment;
use file_work::{join, split};

use crate::names::{self, Name};
use crate::work::Docd;

/// Something in a place, as it was when a snapshot of the place was made.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Was {
    /// The place.
    place: Arc<str>,
    /// Where it is read as it was.
    path: String,
    /// How much of that leads to the folder that shows the whole place.
    top: usize,
    /// When that was, in seconds since 1970.
    made: i64,
}

impl Was {
    /// Where it is read as it was.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The path from the place; empty for the place itself.
    fn inner(&self) -> &str {
        self.path[self.top..].trim_start_matches('/')
    }

    /// Where it is now, if it still is.
    #[must_use]
    pub fn now(&self) -> String {
        match self.inner() {
            "" => self.place.to_string(),
            inner => join(&self.place, inner),
        }
    }

    /// What is called `name` in this folder, at the same moment.
    #[must_use]
    pub fn child(&self, name: &str) -> Was {
        Was { path: join(&self.path, name), ..self.clone() }
    }

    /// The folder it is in; none for the place itself, around which no
    /// snapshot has anything.
    #[must_use]
    pub fn parent(&self) -> Option<Was> {
        let (folder, _) = split(&self.path).filter(|_| !self.inner().is_empty())?;
        Some(Was { path: folder.to_owned(), ..self.clone() })
    }

    /// The moment.
    #[must_use]
    pub fn at(&self) -> DateTime {
        names::instant(Moment(self.made, 0))
    }

    /// The moment in words: "Today, 2:00 PM", "December 20, 2:00 PM".
    #[must_use]
    pub fn words(&self, now: DateTime) -> Text {
        let at = self.at();
        match at.date().days_until(now.date()) {
            0 | 1 => format::when(at, now),
            _ => {
                let date = names::day_alone(at.date(), now.date());
                t!("file-kit-when-in-full", date = date, time = format::time(at.time()))
            }
        }
    }

    /// The title of a window that shows this folder, which is called `name`:
    /// "Documents, December 20".
    #[must_use]
    pub fn title(&self, name: Text, now: DateTime) -> Text {
        t!("file-kit-earlier-title", name = name, when = names::since(self.at(), now))
    }

    /// What the address says of this folder, which is called `name`:
    /// "Documents as it was on December 20, 2:00 PM".
    #[must_use]
    pub fn address(&self, name: Text, now: DateTime) -> Text {
        let at = self.at();
        let time = format::time(at.time());
        match at.date().days_until(now.date()) {
            0 => t!("file-kit-earlier-address-today", name = name, time = time),
            1 => t!("file-kit-earlier-address-yesterday", name = name, time = time),
            _ => {
                let date = names::day_alone(at.date(), now.date());
                t!("file-kit-earlier-address", name = name, date = date, time = time)
            }
        }
    }
}

/// A file as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// Where and when.
    pub was: Was,
    /// Its size.
    pub size: u64,
    /// When it had been changed last.
    pub changed: DateTime,
}

/// What there is of something from before, the newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Past<T> {
    /// The versions of a file, or the moments of a folder.
    pub rows: Vec<T>,
    /// How many snapshots could not be read, which may have more.
    pub unread: usize,
    /// Whether there will be more.
    pub copies: Copies,
}

/// How often what is in a place is copied, as people call the snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copies {
    /// Each hour in which something in the place changed.
    Hourly,
    /// Each day.
    Daily,
    /// Never, but the drive could: the settings do not name the place.
    Off,
    /// Never: the drive has no snapshots.
    Cannot,
}

impl Copies {
    fn of(earlier: &Earlier, settings: Option<&Settings>) -> Copies {
        match settings.and_then(|settings| earlier.often(settings)) {
            Some(Often::Hourly) => Copies::Hourly,
            Some(Often::Daily) => Copies::Daily,
            None => Copies::Off,
        }
    }

    /// The line over the versions of a file, or that which stands there
    /// when `any` is not so and there are none.
    #[must_use]
    pub fn words(self, any: bool) -> Text {
        match (self, any) {
            (Copies::Hourly, true) => t!("file-kit-earlier-hourly"),
            (Copies::Daily, true) => t!("file-kit-earlier-daily"),
            (Copies::Off | Copies::Cannot, true) => t!("file-kit-earlier-no-more"),
            (Copies::Hourly, false) => t!("file-kit-earlier-none-hourly"),
            (Copies::Daily, false) => t!("file-kit-earlier-none-daily"),
            (Copies::Off, false) => t!("file-kit-earlier-none-off"),
            (Copies::Cannot, false) => t!("file-kit-earlier-none-cannot"),
        }
    }

    /// Whether Settings has something to say about it.
    #[must_use]
    pub fn may_be_set(self) -> bool {
        self == Copies::Off
    }
}

/// The versions of the file `path` that differ from what is there now, and
/// from each other. The file may be gone.
///
/// # Errors
///
/// What the system says when the place or its snapshots cannot be read, and
/// [`ErrorKind::InvalidFilename`] where a link leads to a name that is not
/// text.
pub fn versions(path: &str) -> io::Result<Past<Version>> {
    past(path, versions_of)
}

/// The moments at which the folder `path` was there and can be looked at.
///
/// # Errors
///
/// As [`versions`].
pub fn moments(path: &str) -> io::Result<Past<Was>> {
    past(path, moments_of)
}

/// What `read` finds of `path`, with the settings of the snapshots.
fn past<T>(
    path: &str,
    read: impl Fn(&Earlier, Option<&Settings>) -> io::Result<Past<T>>,
) -> io::Result<Past<T>> {
    match Earlier::of(Path::new(path))? {
        // With settings that make no sense none are made.
        Some(earlier) => read(&earlier, Settings::read().ok().as_ref()),
        None => Ok(Past { rows: Vec::new(), unread: 0, copies: Copies::Cannot }),
    }
}

fn versions_of(earlier: &Earlier, settings: Option<&Settings>) -> io::Result<Past<Version>> {
    let was = whereabouts(earlier)?;
    let found = earlier.versions();
    let rows = found.rows.into_iter().map(|version| {
        let changed = names::instant(version.modified);
        Ok(Version { was: was(&version.snapshot)?, size: version.size, changed })
    });
    let rows = rows.collect::<io::Result<_>>()?;
    Ok(Past { rows, unread: found.unread, copies: Copies::of(earlier, settings) })
}

fn moments_of(earlier: &Earlier, settings: Option<&Settings>) -> io::Result<Past<Was>> {
    let was = whereabouts(earlier)?;
    let found = earlier.folders();
    let rows = found.rows.iter().map(|folder| was(&folder.snapshot)).collect::<io::Result<_>>()?;
    Ok(Past { rows, unread: found.unread, copies: Copies::of(earlier, settings) })
}

/// Gives what `earlier` is about as it was in each snapshot.
fn whereabouts(earlier: &Earlier) -> io::Result<impl Fn(&Snapshot) -> io::Result<Was>> {
    let (place, inner) = (Arc::from(text(earlier.top())?), text(earlier.inner())?.to_owned());
    Ok(move |snapshot: &Snapshot| {
        let folder = text(&snapshot.folder)?;
        let path = if inner.is_empty() { folder.to_owned() } else { join(folder, &inner) };
        Ok(Was { place: Arc::clone(&place), path, top: folder.len(), made: snapshot.made })
    })
}

fn text(path: &Path) -> io::Result<&str> {
    path.to_str().ok_or_else(|| ErrorKind::InvalidFilename.into())
}

/// The names that are in the folder `path` now; none if it is gone. What a
/// folder had and has no longer is marked by them.
///
/// # Errors
///
/// What the system says when the folder cannot be read.
pub fn names_now(path: &str) -> io::Result<HashSet<Name>> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(HashSet::new());
        }
        Err(err) => return Err(err),
    };
    // A name that is not text is in no list, so nothing asks for it.
    let name = |entry: io::Result<DirEntry>| {
        entry.map(|entry| entry.file_name().to_str().map(Name::from)).transpose()
    };
    entries.filter_map(name).collect()
}

/// The work for docd(8) that puts each of `things` back where it was. What
/// is there now is to go to the Trash ([`file_versions::answer`]).
///
/// # Errors
///
/// What the system says when it cannot be told which folders are gone.
pub fn put_back(things: &[Was]) -> io::Result<Back> {
    let pair = |was: &Was| (PathBuf::from(was.path()), PathBuf::from(was.now()));
    file_versions::put_back(&things.iter().map(pair).collect::<Vec<_>>())
}

/// Answers docd, whose job `job` puts versions back and waits to hear what
/// becomes of what is there under their names: it goes to the Trash. False
/// where the person is to say, since something would be gone for good.
pub async fn make_room(docd: Docd, job: u64) -> bool {
    let Ok(clashes) = docd.clashes(job).await else { return false };
    match file_versions::answer(&clashes) {
        Some(answer) => docd.say(job, Saying::Answer(answer)).await.is_ok(),
        None => false,
    }
}

/// The months under a line of the moments `rows`, which begins with the
/// oldest at the left: how many moments are before the first of each, and
/// its name.
#[must_use]
pub fn months(rows: &[Was], today: Date) -> Vec<(usize, Text)> {
    let mut months = Vec::new();
    let mut last = None;
    for (at, was) in rows.iter().rev().enumerate() {
        let day = was.at().date();
        if last.replace((day.year(), day.month())) != Some((day.year(), day.month())) {
            let is_plain = day.year() == today.year();
            let words = if is_plain { format::month(day) } else { format::month_year(day) };
            months.push((at, words));
        }
    }
    months
}

/// What the file that is there now is called among its versions, by when it
/// was changed last: "Now, today 6:20 PM".
#[must_use]
pub fn now_words(changed: DateTime, now: DateTime) -> Text {
    let time = format::time(changed.time());
    match changed.date().days_until(now.date()) {
        0 => t!("file-kit-earlier-now-today", time = time),
        1 => t!("file-kit-earlier-now-yesterday", time = time),
        _ => t!("file-kit-earlier-now", date = names::day_alone(changed.date(), now.date())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::{Scratch, said};

    /// December 23, 2026, 9:41 PM.
    fn now() -> DateTime {
        Date::new(2026, 12, 23).unwrap().at(dukui::time::Time::new(21, 41))
    }

    /// The seconds of a time on a day of December 2026, or of November from
    /// zero down.
    fn at(day: i64, hour: u8) -> i64 {
        let day = Date::new(2026, 12, 1).unwrap().plus_days(day - 1);
        names::moment(day.at(dukui::time::Time::new(hour, 0))).0
    }

    /// What `inner` of the place `now` in `scratch` was in the snapshots
    /// that were made at `times`.
    fn earlier(scratch: &Scratch, inner: &str, times: &[i64]) -> Earlier {
        let snapshot = |made: &i64| Snapshot {
            name: made.to_string(),
            made: *made,
            folder: scratch.path(&format!("was-{made}")).into(),
        };
        let snapshots = times.iter().map(snapshot).collect();
        Earlier::new(scratch.path("now").into(), inner.into(), snapshots)
    }

    fn was(inner: &str, made: i64) -> Was {
        let top = "/snapshots/users/x";
        Was { place: "/users".into(), path: join(top, inner), top: top.len(), made }
    }

    #[test]
    fn a_file_has_the_versions_that_differ() {
        let scratch = Scratch::new();
        let (old, new) = (at(18, 11), at(23, 14));
        for (folder, content) in [
            ("now".to_owned(), "it is long"),
            (format!("was-{old}"), "short"),
            (format!("was-{new}"), "longer"),
        ] {
            scratch.folder(&format!("{folder}/papers"));
            scratch.write(&format!("{folder}/papers/letter.odt"), content);
        }
        let earlier = earlier(&scratch, "papers/letter.odt", &[old, new]);
        let past = versions_of(&earlier, None).unwrap();
        let rows: Vec<(String, u64)> =
            past.rows.iter().map(|row| (said(&row.was.words(now())), row.size)).collect();
        let first = ("Today, 14:00".into(), 6);
        assert_eq!(rows, [first, ("December 18, 11:00".into(), 5)]);
        assert_eq!((past.unread, past.copies), (0, Copies::Off));
        let was = &past.rows[1].was;
        assert_eq!(was.path(), scratch.path(&format!("was-{old}/papers/letter.odt")));
        assert_eq!(was.now(), scratch.path("now/papers/letter.odt"));
        // It goes back to where it was.
        let back = put_back(std::slice::from_ref(was)).unwrap();
        assert_eq!(back.copies.len(), 1);
        assert!(back.folders.is_empty());
    }

    #[test]
    fn a_folder_is_looked_at_where_it_was_there() {
        let scratch = Scratch::new();
        let (first, last) = (at(-3, 9), at(20, 14));
        scratch.folder("now");
        scratch.folder(&format!("was-{first}"));
        scratch.folder(&format!("was-{last}/documents/taxes"));
        scratch.write(&format!("was-{last}/documents/old plan.odt"), "");
        let earlier = earlier(&scratch, "documents", &[first, last]);
        let past = moments_of(&earlier, None).unwrap();
        assert_eq!(past.rows.iter().map(|was| was.made).collect::<Vec<_>>(), [last]);
        // The folder is gone, and so is all that was in it.
        assert!(names_now(&past.rows[0].now()).unwrap().is_empty());
        scratch.folder("now/documents/taxes");
        let names = names_now(&past.rows[0].now()).unwrap();
        assert!(names.contains("taxes") && !names.contains("old plan.odt"));
    }

    #[test]
    fn one_goes_down_and_up_within_a_moment() {
        let home = was("dana", at(20, 14));
        let taxes = home.child("documents").child("taxes");
        assert_eq!(taxes.path(), "/snapshots/users/x/dana/documents/taxes");
        assert_eq!(taxes.now(), "/users/dana/documents/taxes");
        assert_eq!(taxes.parent().and_then(|was| was.parent()), Some(home.clone()));
        let users = home.parent().unwrap();
        let paths = (users.path(), users.now());
        assert_eq!(paths, ("/snapshots/users/x", "/users".into()));
        assert_eq!((users.child("dana"), users.parent()), (home, None));
    }

    #[test]
    fn a_moment_is_said_beside_today() {
        let documents = || Text::from("Documents".to_owned());
        let of = |made| {
            let was = was("dana/documents", made);
            let (title, address) = (was.title(documents(), now()), was.address(documents(), now()));
            [said(&title), said(&address)]
        };
        assert_eq!(of(at(23, 14)), ["Documents, 14:00", "Documents as it was today, 14:00"]);
        let yesterday = "Documents as it was yesterday, 21:00";
        assert_eq!(of(at(22, 21)), ["Documents, December 22", yesterday]);
        let day = "Documents as it was on December 20, 14:00";
        assert_eq!(of(at(20, 14)), ["Documents, December 20", day]);
        let present = |changed: i64| said(&now_words(names::instant(Moment(changed, 0)), now()));
        assert_eq!(present(at(23, 18)), "Now, today 18:00");
        assert_eq!(present(at(22, 18)), "Now, yesterday 18:00");
        assert_eq!(present(at(2, 18)), "Now, December 2");
    }

    #[test]
    fn the_line_of_moments_has_each_month_where_it_begins() {
        let year = 365 * 24 * 60 * 60;
        let rows = [at(23, 14), at(2, 9), at(0, 9), at(-3, 9), at(1, 9) - year];
        let rows = rows.map(|made| was("dana", made));
        let months = months(&rows, now().date());
        let months: Vec<(usize, String)> =
            months.iter().map(|(at, words)| (*at, said(words))).collect();
        let expected = [(0, "December 2025"), (1, "November"), (3, "December")];
        assert_eq!(months, expected.map(|(at, words)| (at, words.to_owned())));
    }

    #[test]
    fn it_says_how_often_copies_are_made() {
        let of = |settings: &str| {
            let earlier = Earlier::new("/users".into(), "dana".into(), Vec::new());
            Copies::of(&earlier, Settings::parse(settings).ok().as_ref())
        };
        assert_eq!(of(""), Copies::Hourly);
        assert_eq!(of("hourly = 0"), Copies::Daily);
        assert_eq!(of("places = []"), Copies::Off);
        assert_eq!(of("no sense"), Copies::Off);
        assert_eq!(
            said(&Copies::Hourly.words(false)),
            "No earlier versions yet. Copies are made every hour."
        );
        let all = [Copies::Hourly, Copies::Daily, Copies::Off, Copies::Cannot];
        assert!(all.iter().all(|copies| !said(&copies.words(true)).is_empty()));
        assert!(Copies::Off.may_be_set() && !Copies::Cannot.may_be_set());
    }
}
