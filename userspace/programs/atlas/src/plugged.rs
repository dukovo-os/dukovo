// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The phones and cameras that are plugged in, and the room on each.
//!
//! A phone is asked for its room over the cable, and does one thing at a
//! time. So it is asked when it comes and when work on it has ended, and
//! never while files are copied.

use std::collections::{BTreeMap, BTreeSet};

use file_kit::drives::Room;
use file_kit::phones::{News, Phones};
use file_kit::places::phone_of;
use file_kit::work::Jobs;
use file_work::is_in;
use file_work::phones::Phone;

/// What is known of them.
pub struct Plugged {
    phones: Phones,
    /// Those that are there, once that is known.
    there: Option<News>,
    /// The room on each that said it, by its folder.
    rooms: BTreeMap<String, Room>,
    /// Those that files are being copied from or to, by their folders.
    at_work: BTreeSet<String>,
}

impl Plugged {
    /// Those of the person with the account `uid`, of which nothing is known
    /// yet.
    pub fn new(uid: u32) -> Plugged {
        let (rooms, at_work) = (BTreeMap::new(), BTreeSet::new());
        Plugged { phones: Phones::of(uid), there: None, rooms, at_work }
    }

    /// Who tells of them.
    pub fn phones(&self) -> &Phones {
        &self.phones
    }

    /// Those that are there, once that is known.
    pub fn there(&self) -> Option<&[Phone]> {
        self.there.as_ref().map(|news| &*news.0)
    }

    /// The one whose folder is `path`, while it is there.
    pub fn get(&self, path: &str) -> Option<&Phone> {
        self.there()?.iter().find(|phone| phone.path == path)
    }

    /// The room on the one whose folder is `path`, if it said that.
    pub fn room(&self, path: &str) -> Option<Room> {
        self.rooms.get(path).copied()
    }

    /// Takes in which there are. Those that come back are to be asked for
    /// their room: the ones that came, or were unlocked.
    pub fn hear(&mut self, news: News) -> Vec<String> {
        let was_open = |path: &str| self.get(path).is_some_and(|phone| phone.is_open);
        let open = news.0.iter().filter(|phone| phone.is_open);
        let new = open.filter(|phone| !was_open(&phone.path)).map(|phone| phone.path.clone());
        let new = new.collect();
        self.rooms.retain(|path, _| news.0.iter().any(|phone| phone.path == *path));
        self.there = Some(news);
        new
    }

    /// Takes in what work is under way. Those that come back are to be asked
    /// for their room, since the work on them has ended.
    pub fn follow(&mut self, jobs: &Jobs) -> Vec<String> {
        let now = paths_at_work(jobs).filter_map(phone_of).map(str::to_owned).collect();
        let before = std::mem::replace(&mut self.at_work, now);
        before.into_iter().filter(|path| !self.at_work.contains(path)).collect()
    }

    /// Takes in the room on the one whose folder is `path`.
    pub fn told(&mut self, path: String, room: Option<Room>) {
        // A camera without a card holds nothing, and a phone that went
        // meanwhile has nothing to say.
        match room.filter(|room| room.total > 0 && self.get(&path).is_some()) {
            Some(room) => drop(self.rooms.insert(path, room)),
            None => drop(self.rooms.remove(&path)),
        }
    }
}

/// Whether files are being copied from the folder `path` or to it.
pub fn is_worked_on(path: &str, jobs: &Jobs) -> bool {
    paths_at_work(jobs).any(|at| is_in(at, path))
}

/// Where the work that is under way takes files from, and where it puts them.
fn paths_at_work(jobs: &Jobs) -> impl Iterator<Item = &str> {
    jobs.under_way().flat_map(|row| [&row.doing.from, &row.doing.to]).filter_map(Option::as_deref)
}

#[cfg(test)]
mod tests {
    use file_work::phones::Kind;

    use super::*;

    #[test]
    fn a_phone_is_asked_for_its_room_when_it_opens() {
        let phone = |is_open| Phone {
            path: "/phones/Pixel 9".into(),
            name: "Pixel 9".into(),
            kind: Kind::Phone,
            known_by: "1".into(),
            is_open,
        };
        let path = "/phones/Pixel 9".to_owned();
        let news = |phones: &[Phone]| News(phones.into());
        let mut plugged = Plugged::new(1);
        assert_eq!(plugged.there(), None);
        assert!(plugged.hear(news(&[phone(false)])).is_empty(), "it is locked");
        assert_eq!(plugged.hear(news(&[phone(true)])), ["/phones/Pixel 9"]);
        assert!(plugged.hear(news(&[phone(true)])).is_empty(), "it was asked");
        let room = Room { free: 1, total: 2 };
        plugged.told(path.clone(), Some(room));
        assert_eq!(plugged.room(&path), Some(room));
        plugged.told(path.clone(), Some(Room::default()));
        assert_eq!(plugged.room(&path), None, "it has no card");
        plugged.told(path.clone(), Some(room));
        plugged.hear(news(&[]));
        assert_eq!(plugged.room(&path), None, "it is gone");
        plugged.told(path.clone(), Some(room));
        assert_eq!(plugged.room(&path), None, "it answered too late");
    }
}
