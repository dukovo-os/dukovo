// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Bring in photos": which photos of a phone or camera are new, which are
//! chosen, and the work that brings them in.
//!
//! What came in once is remembered in a [ledger](file_work::ledger), a
//! [`Came`] a line, by its name, its size and its day, whichever phone it
//! came from: a new phone that holds the photos of the old one shows none of
//! them as new. The job that brings a photo in adds its line once it is
//! whole here, so that a job that was stopped halfway leaves the others new.
//!
//! The photos come from phone-files(8) a folder at a time
//! ([`file_work::phones::Ask::Photos`]), and [`Photos::add`] puts them where
//! they belong while the window already shows the first.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use dukui::time::Date;
use dukui::{DateTime, Keys, Selection, SelectionChange};
use file_work::ask::{Items, Work};
use file_work::phones::Photo;
use file_work::plan::{Act, Item, Moment};
use file_work::{join, ledger, split};
use serde::{Deserialize, Serialize};

use crate::names::{self, Name};

/// The name of the ledger.
pub const LEDGER: &str = "photos";

/// How far apart the times of a photo can be that is the same one: a phone
/// says them by its own clock, and it or this computer may be in another
/// zone now.
const SAME_DAY: u64 = 24 * 60 * 60;

/// What the ledger says of a photo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Came {
    /// Its name on the phone.
    pub name: String,
    /// Its bytes.
    pub size: u64,
    /// When it was taken, in seconds from 1970, if the phone said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<i64>,
    /// What the phone is known by.
    pub from: String,
    /// When it was brought in, in seconds from 1970.
    pub on: i64,
}

/// What came in before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Before {
    /// When the photos of a name and size were taken.
    photos: HashMap<String, Vec<(u64, Option<i64>)>>,
    /// When something came from each phone last.
    last: HashMap<String, i64>,
}

impl Before {
    /// What the `text` of the ledger says. A line that says nothing was cut
    /// short.
    #[must_use]
    pub fn of(text: &str) -> Before {
        let mut before = Before::default();
        for came in text.lines().filter_map(|line| serde_json::from_str::<Came>(line).ok()) {
            let last = before.last.entry(came.from).or_insert(came.on);
            *last = came.on.max(*last);
            let same = before.photos.entry(came.name).or_default();
            if !same.contains(&(came.size, came.taken)) {
                same.push((came.size, came.taken));
            }
        }
        before
    }

    /// What the ledger of the person whose home folder is `home` says. One
    /// that is not there, or cannot be read, says that nothing came.
    #[must_use]
    pub fn read(home: &Path) -> Before {
        let path = home.to_str().map(|home| ledger::path(home, LEDGER));
        // What was cut short may end within a character.
        let text = path.and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
        Before::of(&String::from_utf8_lossy(&text))
    }

    /// Whether `photo` came in, from this phone or another.
    #[must_use]
    pub fn has(&self, photo: &Photo) -> bool {
        let same = |&(size, taken): &(u64, Option<i64>)| {
            let is_near = match (taken, photo.taken) {
                (Some(one), Some(other)) => one.abs_diff(other) <= SAME_DAY,
                (one, other) => one == other,
            };
            size == photo.size && is_near
        };
        let photos = self.photos.get(name(&photo.path));
        photos.is_some_and(|photos| photos.iter().any(same))
    }

    /// The day on which photos of the phone that is known by this came in
    /// last.
    #[must_use]
    pub fn last_from(&self, known_by: &str) -> Option<Date> {
        self.last.get(known_by).map(|&seconds| instant(seconds).date())
    }
}

/// The last part of a path.
fn name(path: &str) -> &str {
    split(path).map_or(path, |(_, name)| name)
}

fn instant(seconds: i64) -> DateTime {
    names::instant(Moment(seconds, 0))
}

/// A photo or a video on the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    /// What the phone says of it.
    pub photo: Photo,
    /// Its path, by which a list knows it.
    pub key: Name,
    /// Whether it did not come in before.
    pub is_new: bool,
}

impl Shot {
    /// The day it was taken.
    #[must_use]
    pub fn day(&self) -> Option<Date> {
        self.photo.taken.map(|seconds| instant(seconds).date())
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        name(&self.photo.path)
    }
}

/// How many photos, and how many bytes they have together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    /// How many.
    pub photos: usize,
    /// The bytes.
    pub bytes: u64,
}

/// What a folder in the goal is made for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Folders {
    /// None: all go into the goal itself.
    None,
    /// One for each month, `2026-12`.
    #[default]
    Month,
    /// One for each day, `2026-12-20`.
    Day,
}

impl Folders {
    /// The name of the folder for photos of `day`, the same in every
    /// language, so that a list by name is one by time.
    fn name(self, day: Date) -> Option<String> {
        let (year, month) = (day.year(), day.month());
        match self {
            Folders::None => None,
            Folders::Month => Some(format!("{year:04}-{month:02}")),
            Folders::Day => Some(format!("{year:04}-{month:02}-{:02}", day.day())),
        }
    }
}

/// How the photos are to be brought in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    /// The folder they go to.
    pub folder: String,
    /// The folders in it.
    pub folders: Folders,
    /// Whether each goes from the phone once it is here, was read back and
    /// is the same.
    pub delete_after: bool,
    /// Whether each is read back and compared though it stays on the phone.
    pub check: bool,
}

/// The work that brings photos in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BringIn {
    /// The folder that they go to.
    pub folder: String,
    /// The folders in it that are to be made before if they are not there.
    pub folders: BTreeSet<String>,
    /// What docd(8) is asked for.
    pub work: Work,
}

/// The photos on a phone, those of them that show, and those that are chosen.
/// What does not show is not chosen.
#[derive(Debug)]
pub struct Photos {
    /// What the phone is known by.
    known_by: String,
    before: Before,
    /// The newest first, and those without a date at the end.
    shots: Vec<Shot>,
    /// Where each is among them.
    at: HashMap<Name, usize>,
    /// Whether those that came in before do not show.
    only_new: bool,
    /// Whether new ones that are found from now on are chosen.
    takes: bool,
    chosen: Selection<Name>,
    /// Those that show.
    keys: Keys<Name>,
    /// The days of those, each with how many of them it has.
    days: Vec<(Option<Date>, usize)>,
}

impl Photos {
    /// The photos of the phone that is known by `known_by`, none of which
    /// was found yet. New ones show, and are chosen.
    #[must_use]
    pub fn new(known_by: impl Into<String>, before: Before) -> Photos {
        Photos {
            known_by: known_by.into(),
            before,
            shots: Vec::new(),
            at: HashMap::new(),
            only_new: true,
            takes: true,
            chosen: Selection::default(),
            keys: Keys::new(),
            days: Vec::new(),
        }
    }

    /// Adds photos that were found.
    pub fn add(&mut self, photos: Vec<Photo>) {
        let mut chosen = self.chosen.keys().to_vec();
        for photo in photos {
            let (key, is_new) = (Name::from(&*photo.path), !self.before.has(&photo));
            if is_new && self.takes {
                chosen.push(Arc::clone(&key));
            }
            self.shots.push(Shot { photo, key, is_new });
        }
        // Nearly all are in order already.
        self.shots.sort_by(|one, other| {
            let taken = |shot: &Shot| shot.photo.taken;
            taken(other).cmp(&taken(one)).then_with(|| one.key.cmp(&other.key))
        });
        let places = self.shots.iter().enumerate();
        self.at = places.map(|(at, shot)| (Arc::clone(&shot.key), at)).collect();
        self.chosen.select_keys(chosen);
        self.lay_out();
    }

    /// Takes what the ledger says now. What came in since is no longer
    /// chosen.
    pub fn came(&mut self, before: Before) {
        let mut came = HashSet::new();
        for shot in &mut self.shots {
            let is_new = !before.has(&shot.photo);
            if shot.is_new && !is_new {
                came.insert(Arc::clone(&shot.key));
            }
            shot.is_new = is_new;
        }
        self.before = before;
        self.chosen.retain(|key| !came.contains(key));
        self.lay_out();
    }

    /// Shows those that came in before too, or no longer.
    pub fn show_all(&mut self, all: bool) {
        self.only_new = !all;
        self.lay_out();
    }

    /// Whether those that came in before show too.
    #[must_use]
    pub fn shows_all(&self) -> bool {
        !self.only_new
    }

    fn lay_out(&mut self) {
        let shown = || self.shots.iter().filter(|shot| shot.is_new || !self.only_new);
        let mut days: Vec<(Option<Date>, usize)> = Vec::new();
        for day in shown().map(Shot::day) {
            match days.last_mut() {
                Some((last, count)) if *last == day => *count += 1,
                _ => days.push((day, 1)),
            }
        }
        let keys = shown().map(|shot| Arc::clone(&shot.key)).collect();
        (self.keys, self.days) = (keys, days);
        if self.only_new {
            let (shots, at) = (&self.shots, &self.at);
            self.chosen.retain(|key| at.get(key).is_some_and(|&at| shots[at].is_new));
        }
    }

    /// The keys of those that show, the newest first.
    #[must_use]
    pub fn keys(&self) -> Keys<Name> {
        self.keys.clone()
    }

    /// The days, the last first, each with how many photos show under it,
    /// and at the end those that say no day.
    #[must_use]
    pub fn days(&self) -> &[(Option<Date>, usize)] {
        &self.days
    }

    /// The photo with the key `key`.
    #[must_use]
    pub fn get(&self, key: &Name) -> Option<&Shot> {
        self.shots.get(*self.at.get(key)?)
    }

    /// Those that are chosen.
    #[must_use]
    pub fn selection(&self) -> &Selection<Name> {
        &self.chosen
    }

    /// The person chose others.
    pub fn select(&mut self, change: SelectionChange<Name>) {
        self.chosen.apply(change);
    }

    /// Chooses all that show, or none, and those that are still found the
    /// same.
    pub fn choose_all(&mut self, all: bool) {
        self.takes = all;
        self.chosen.select_keys(if all { self.keys.to_vec() } else { Vec::new() });
    }

    fn count(&self, of: impl Fn(&Shot) -> bool) -> Count {
        self.shots.iter().filter(|shot| of(shot)).fold(Count::default(), |count, shot| Count {
            photos: count.photos + 1,
            bytes: count.bytes.saturating_add(shot.photo.size),
        })
    }

    /// How many are chosen.
    #[must_use]
    pub fn chosen(&self) -> Count {
        self.count(|shot| self.chosen.contains(&shot.key))
    }

    /// How many are new.
    #[must_use]
    pub fn new_ones(&self) -> Count {
        self.count(|shot| shot.is_new)
    }

    /// How many came in before.
    #[must_use]
    pub fn came_before(&self) -> Count {
        self.count(|shot| !shot.is_new)
    }

    /// How many videos show under the day `day`.
    #[must_use]
    pub fn videos_on(&self, day: Option<Date>) -> usize {
        let mut before = 0;
        for (other, count) in &self.days {
            if *other == day {
                let keys = self.keys.iter().skip(before).take(*count);
                let shots = keys.filter_map(|key| self.get(key));
                return shots.filter(|shot| shot.photo.video).count();
            }
            before += count;
        }
        0
    }

    /// The day on which photos of this phone came in last.
    #[must_use]
    pub fn since(&self) -> Option<Date> {
        self.before.last_from(&self.known_by)
    }

    /// The work that brings the chosen ones in, asked for at `now`, in
    /// seconds from 1970; none if nothing is chosen. The oldest come first,
    /// so that a name that two of them have stays with the older one.
    #[must_use]
    pub fn bring_in(&self, goal: &Goal, now: i64) -> Option<BringIn> {
        let mut folders = BTreeSet::new();
        let chosen = self.shots.iter().rev().filter(|shot| self.chosen.contains(&shot.key));
        let items: Vec<Item> = chosen
            .map(|shot| {
                let folder = shot.day().and_then(|day| goal.folders.name(day));
                let folder = folder.map(|name| join(&goal.folder, &name));
                let photo = &shot.photo;
                let name = shot.name();
                let to = join(folder.as_deref().unwrap_or(&goal.folder), name);
                folders.extend(folder);
                let came = Came {
                    name: name.to_owned(),
                    size: photo.size,
                    taken: photo.taken,
                    from: self.known_by.clone(),
                    on: now,
                };
                let entry = serde_json::to_string(&came).ok();
                Item { free: true, entry, ..Item::going(&*photo.path, to) }
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        let work = Work {
            act: if goal.delete_after { Act::Move } else { Act::Copy },
            items: Items { items, more: false },
            check: goal.check || goal.delete_after,
            ledger: Some(LEDGER.to_owned()),
            client: None,
        };
        Some(BringIn { folder: goal.folder.clone(), folders, work })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    /// Noon of a day in December 2026, wherever this runs.
    fn noon(day: u8) -> i64 {
        let day = Date::new(2026, 12, day).unwrap();
        let noon = SystemTime::from(day.at(dukui::time::Time::new(12, 0)));
        noon.duration_since(UNIX_EPOCH).unwrap().as_secs().cast_signed()
    }

    fn photo(name: &str, size: u64, taken: Option<i64>) -> Photo {
        let path = format!("/phones/Pixel 9/Internal shared storage/DCIM/{name}");
        Photo { path, size, taken, video: false }
    }

    fn goal() -> Goal {
        Goal {
            folder: "/users/dana/Pictures/Camera".into(),
            folders: Folders::Month,
            delete_after: false,
            check: false,
        }
    }

    impl Photos {
        fn unchoose(&mut self, name: &str) {
            self.chosen.retain(|key| !key.ends_with(name));
        }
    }

    fn entries(work: &Work) -> String {
        let entries = work.items.items.iter().map(|item| item.entry.as_deref().unwrap());
        entries.flat_map(|entry| [entry, "\n"]).collect()
    }

    #[test]
    fn what_came_in_is_not_new_again_from_any_phone() {
        let mut photos = Photos::new("one", Before::default());
        assert_eq!((photos.since(), photos.bring_in(&goal(), noon(21))), (None, None));
        photos.add(vec![
            photo("a.jpg", 10, Some(noon(20))),
            photo("b.jpg", 20, None),
            photo("c.jpg", 30, Some(noon(19))),
        ]);
        photos.unchoose("c.jpg");
        let work = photos.bring_in(&goal(), noon(21)).unwrap().work;
        assert_eq!((&work.act, work.check), (&Act::Copy, false));
        // One twice, as a job that was cut off writes it, and one cut short.
        let entries = entries(&work);
        assert!(entries.lines().all(ledger::is_entry));
        let text = format!("{entries}{entries}{}", &entries[..20]);
        let before = Before::of(&text);
        assert_eq!(before.last_from("one"), Date::new(2026, 12, 21));

        let mut other = Photos::new("two", before.clone());
        other.add(vec![
            photo("a.jpg", 10, Some(noon(20) + 7 * 3600)),
            photo("1/a.jpg", 10, Some(noon(24))),
            photo("2/a.jpg", 11, Some(noon(20))),
            photo("b.jpg", 20, None),
            photo("c.jpg", 30, Some(noon(19))),
        ]);
        let new: Vec<_> = other.shots.iter().map(|shot| shot.is_new).collect();
        assert_eq!(new, [true, false, true, true, false]);
        assert_eq!(other.since(), None);
        assert_eq!(other.new_ones(), Count { photos: 3, bytes: 51 });
        assert_eq!(other.came_before(), Count { photos: 2, bytes: 30 });
        assert_eq!(other.chosen(), other.new_ones());

        // What the job brought in meanwhile is no longer new, nor chosen, and
        // what the person then chooses once more stays so.
        photos.choose_all(true);
        photos.came(before);
        assert_eq!(photos.chosen(), Count { photos: 1, bytes: 30 });
        assert_eq!((photos.keys().len(), photos.shows_all()), (1, false));
        photos.show_all(true);
        assert_eq!((photos.keys().len(), photos.chosen().photos), (3, 1));
        photos.choose_all(true);
        photos.came(photos.before.clone());
        assert_eq!(photos.chosen().photos, 3);
        photos.show_all(false);
        assert_eq!(photos.chosen().photos, 1, "what does not show is not chosen");
    }

    #[test]
    fn they_are_by_day_the_newest_first() {
        let before = Came {
            name: "old.jpg".into(),
            size: 1,
            taken: Some(noon(3)),
            from: "one".into(),
            on: noon(4),
        };
        let before = Before::of(&serde_json::to_string(&before).unwrap());
        let mut photos = Photos::new("one", before);
        photos.add(vec![photo("x.jpg", 1, None), photo("old.jpg", 1, Some(noon(3)))]);
        photos.add(vec![
            photo("b.jpg", 1, Some(noon(20))),
            photo("a.jpg", 1, Some(noon(20) + 60)),
            photo("c.jpg", 1, Some(noon(5))),
        ]);
        let day = |day| Date::new(2026, 12, day);
        assert_eq!(photos.days(), [(day(20), 2), (day(5), 1), (None, 1)]);
        photos.show_all(true);
        assert_eq!(photos.days(), [(day(20), 2), (day(5), 1), (day(3), 1), (None, 1)]);
        let names =
            photos.keys().into_iter().map(|key| photos.get(&key).unwrap().name().to_owned());
        assert_eq!(names.collect::<Vec<_>>(), ["a.jpg", "b.jpg", "c.jpg", "old.jpg", "x.jpg"]);
        assert_eq!(photos.chosen().photos, 4);

        // Videos are counted by day.
        photos.add(vec![Photo { video: true, ..photo("d.mp4", 1, Some(noon(5) + 1)) }]);
        assert_eq!((photos.videos_on(day(5)), photos.videos_on(day(20))), (1, 0));
        // Whoever chose none is not given those that are found later.
        photos.choose_all(false);
        photos.add(vec![photo("late.jpg", 1, Some(noon(6)))]);
        assert_eq!(photos.chosen(), Count::default());
        assert_eq!(photos.bring_in(&goal(), 0), None);
    }

    #[test]
    fn each_goes_to_the_folder_of_its_month_or_day() {
        let mut photos = Photos::new("one", Before::default());
        photos.add(vec![photo("a.jpg", 1, Some(noon(20))), photo("b.jpg", 1, None)]);
        let goals = |folders, delete_after| {
            let work = photos.bring_in(&Goal { folders, delete_after, ..goal() }, 0).unwrap();
            let to = work.work.items.items.iter().map(|item| item.to.clone().unwrap());
            let to: Vec<String> = to.map(|to| to.replace("/users/dana/Pictures/", "")).collect();
            (to, work.folders.len(), work.work.act, work.work.check)
        };
        let to = |a: &str| vec!["Camera/b.jpg".to_owned(), a.to_owned()];
        assert_eq!(goals(Folders::None, false), (to("Camera/a.jpg"), 0, Act::Copy, false));
        assert_eq!(goals(Folders::Month, true), (to("Camera/2026-12/a.jpg"), 1, Act::Move, true));
        assert_eq!(
            goals(Folders::Day, false),
            (to("Camera/2026-12-20/a.jpg"), 1, Act::Copy, false)
        );
    }
}
