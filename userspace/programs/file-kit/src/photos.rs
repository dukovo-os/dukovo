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

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::Path;

use dukui::DateTime;
use dukui::time::Date;
use file_work::ask::{Items, Work};
use file_work::phones::Photo;
use file_work::plan::{Act, Item, Moment};
use file_work::{join, ledger, split};
use serde::{Deserialize, Serialize};

use crate::names;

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
#[derive(Clone, Debug, Default)]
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
    /// Whether it did not come in before.
    pub is_new: bool,
    /// Whether it is to be brought in.
    pub is_chosen: bool,
}

impl Shot {
    /// The day it was taken.
    #[must_use]
    pub fn day(&self) -> Option<Date> {
        self.photo.taken.map(|seconds| instant(seconds).date())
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
    /// The folders in the goal, which are to be made before if they are not
    /// there.
    pub folders: BTreeSet<String>,
    /// What docd(8) is asked for.
    pub work: Work,
}

/// The photos on a phone.
#[derive(Clone, Debug)]
pub struct Photos {
    /// What the phone is known by.
    known_by: String,
    before: Before,
    /// The newest first, and those without a date at the end.
    shots: Vec<Shot>,
}

impl Photos {
    /// The photos of the phone that is known by `known_by`, none of which
    /// was found yet.
    #[must_use]
    pub fn new(known_by: impl Into<String>, before: Before) -> Photos {
        Photos { known_by: known_by.into(), before, shots: Vec::new() }
    }

    /// Adds photos that were found. The new ones are chosen.
    pub fn add(&mut self, photos: Vec<Photo>) {
        let before = &self.before;
        self.shots.extend(photos.into_iter().map(|photo| {
            let is_new = !before.has(&photo);
            Shot { photo, is_new, is_chosen: is_new }
        }));
        // Nearly all are in order already.
        self.shots.sort_by(|one, other| {
            let key = |shot: &Shot| shot.photo.taken;
            key(other).cmp(&key(one)).then_with(|| one.photo.path.cmp(&other.photo.path))
        });
    }

    /// Takes what the ledger says now. What came in since is no longer
    /// chosen.
    pub fn came(&mut self, before: Before) {
        for shot in &mut self.shots {
            let is_new = !before.has(&shot.photo);
            shot.is_chosen &= is_new || !shot.is_new;
            shot.is_new = is_new;
        }
        self.before = before;
    }

    /// All of them, the newest first.
    #[must_use]
    pub fn shots(&self) -> &[Shot] {
        &self.shots
    }

    /// The days, the last first, each with where its photos are in
    /// [`Photos::shots`], and at the end those that say no day. With
    /// `only_new`, the days of new ones.
    #[must_use]
    pub fn days(&self, only_new: bool) -> Vec<(Option<Date>, Range<usize>)> {
        let mut days = Vec::new();
        let mut from = 0;
        for shots in self.shots.chunk_by(|one, other| one.day() == other.day()) {
            let range = from..from + shots.len();
            from = range.end;
            if !only_new || shots.iter().any(|shot| shot.is_new) {
                days.push((shots[0].day(), range));
            }
        }
        days
    }

    /// Chooses the photos at `range` or takes them out: one, a day or all.
    /// With `only_new`, of those only the new ones, as no others are shown.
    pub fn choose(&mut self, range: Range<usize>, is_chosen: bool, only_new: bool) {
        let shots = self.shots.get_mut(range).unwrap_or_default();
        for shot in shots.iter_mut().filter(|shot| shot.is_new || !only_new) {
            shot.is_chosen = is_chosen;
        }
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
        self.count(|shot| shot.is_chosen)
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
        let chosen = self.shots.iter().rev().filter(|shot| shot.is_chosen);
        let items: Vec<Item> = chosen
            .map(|shot| {
                let folder = shot.day().and_then(|day| goal.folders.name(day));
                let folder = folder.map(|name| join(&goal.folder, &name));
                let photo = &shot.photo;
                let name = name(&photo.path);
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
        };
        Some(BringIn { folders, work })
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
        // All but c.jpg, the second.
        photos.choose(1..2, false, false);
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
            photo("a.jpg", 10, Some(noon(24))),
            photo("a.jpg", 11, Some(noon(20))),
            photo("b.jpg", 20, None),
            photo("c.jpg", 30, Some(noon(19))),
        ]);
        let new: Vec<_> = other.shots().iter().map(|shot| shot.is_new).collect();
        assert_eq!(new, [true, false, true, true, false]);
        assert_eq!(other.since(), None);
        assert_eq!(other.new_ones(), Count { photos: 3, bytes: 51 });
        assert_eq!(other.came_before(), Count { photos: 2, bytes: 30 });
        assert_eq!(other.chosen(), other.new_ones());

        // What the job brought in meanwhile is no longer new, nor chosen, and
        // what the person then chooses once more stays so.
        photos.choose(0..3, true, false);
        photos.came(before);
        assert_eq!(photos.chosen(), Count { photos: 1, bytes: 30 });
        photos.choose(0..1, true, false);
        photos.came(photos.before.clone());
        assert_eq!(photos.chosen().photos, 2);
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
        let all = [(day(20), 0..2), (day(5), 2..3), (day(3), 3..4), (None, 4..5)];
        assert_eq!(photos.days(false), all);
        assert_eq!(photos.days(true), [all[0].clone(), all[1].clone(), all[3].clone()]);
        photos.choose(0..5, false, true);
        assert_eq!(photos.chosen(), Count::default());
        photos.choose(0..5, true, true);
        assert_eq!(photos.chosen().photos, 4);
        photos.choose(3..9, false, false);
        assert_eq!(photos.chosen().photos, 4);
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
