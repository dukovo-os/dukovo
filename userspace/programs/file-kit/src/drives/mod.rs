// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The drives of this computer as a person sees them: what each is called
//! and looks like, how much room it has, why it cannot be used or changed,
//! and what may be done with it.
//!
//! A program keeps one [`Drives`]. It is there at once, without the room,
//! since asking a drive for that can take a while; [`Drives::news`] brings
//! the room, and tells whenever a drive comes or goes. Nothing tells when a
//! drive fills or empties: whoever hears of work on files, shows another
//! folder or the drives, or sees the person come back from another program,
//! has the room asked for again ([`Drives::ask_room`]).
//! [`ask`] has one ejected, unlocked or renamed by authd(8).
//!
//! What is known of the drives is what volumed(8) wrote
//! ([`file_work::drives`]): a drive that is missing here is missing in
//! `/system/live/disk/drives.json`, and `log volumed` says why. Which folder
//! is on which drive for the thread that reads folders is asked of the
//! kernel, in `mounts`.

mod asking;
mod follow;
mod mounts;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::format;
use dukui::{Commands, Subscription, Text, t};
use file_work::drives::{Drive as Said, Kind, List, State, Whose};

pub use asking::{ask, ask_at, refused};
pub use mounts::Mounts;
pub(crate) use mounts::is_attached_at;

use crate::following::{Caller, Following};
use crate::menus::Goal;
use crate::places::{NETWORK, PHONES, Place, USERS};

/// How much room a drive has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// The bytes that can still be written to it.
    pub free: u64,
    /// The bytes it holds in all.
    pub total: u64,
}

impl Room {
    /// The room that is nearly used up: under 5 percent, and under 5 GB, so
    /// that a large drive does not warn with a hundred to go.
    #[must_use]
    pub fn is_nearly_full(self) -> bool {
        self.free < 5_000_000_000 && self.free < self.total / 20
    }

    /// How much of it is used, from 0 to 1, for a bar.
    #[must_use]
    pub fn used(self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.total.saturating_sub(self.free) as f32 / self.total as f32
    }

    /// What it is in words: "71 GB free of 119 GB".
    #[must_use]
    pub fn words(self) -> Text {
        let size = |bytes| format::file_size(bytes);
        t!("file-kit-drive-room", free = size(self.free), total = size(self.total))
    }

    /// The room on the drive that has the folder `path`; none if that does
    /// not say. For `/` it is the main disk's: where Dukovo is installed the
    /// folder itself is in memory, and the parts of the disk are mounted in
    /// it.
    #[must_use]
    pub fn at(path: &Path) -> Option<Room> {
        let room = |path: &Path| sysapi::fs::statvfs(path).ok().map(|stats| Room::of(&stats));
        let homes = if path == Path::new("/") { room(Path::new(USERS)) } else { None };
        homes.or_else(|| room(path))
    }

    /// What statvfs(3) says.
    pub(crate) fn of(stats: &libc::statvfs) -> Room {
        let bytes = |blocks: u64| blocks.saturating_mul(stats.f_frsize);
        Room { free: bytes(stats.f_bavail), total: bytes(stats.f_blocks) }
    }
}

/// A drive.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// What volumed says of it.
    pub said: Said,
    /// Its room; none while it is not known, and for a drive that cannot be
    /// opened.
    pub room: Option<Room>,
    /// The name of the account whose drive it is, if that is not the
    /// person's own: nobody else can open it.
    pub other: Option<Arc<str>>,
}

impl Drive {
    /// What it is called: the main disk, its label, or for one without a
    /// label what it is and the name its folder has: "USB drive (sdb1)".
    #[must_use]
    pub fn words(&self) -> Text {
        match &self.said.name {
            _ if self.said.kind == Kind::System => Place::MainDisk.words(),
            Some(name) if *name != self.said.device => {
                Text::from(format::file_name(name).into_owned())
            }
            _ => {
                let device = format::file_name(&self.said.device).into_owned();
                t!("file-kit-drive-no-label", kind = self.kind(), device = device)
            }
        }
    }

    /// What it is: "USB drive".
    #[must_use]
    pub fn kind(&self) -> Text {
        match self.said.kind {
            Kind::System => t!("file-kit-drive-system"),
            Kind::Inside => t!("file-kit-drive-inside"),
            Kind::Usb => t!("file-kit-drive-usb"),
            Kind::Card => t!("file-kit-drive-card"),
            Kind::Disc => t!("file-kit-drive-disc"),
        }
    }

    /// Its icon, by its name in the system's set.
    #[must_use]
    pub fn icon(&self) -> &'static str {
        match self.said.kind {
            Kind::System => Place::MainDisk.icon(),
            Kind::Inside => "drive-harddisk",
            Kind::Usb => "drive-removable-media-usb",
            Kind::Card => "media-flash-sd",
            Kind::Disc => "media-optical",
        }
    }

    /// The folder it is opened at, if the person may open it.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        self.said.place.as_deref().filter(|_| self.other.is_none())
    }

    /// Whether its password is asked for first.
    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.said.state == State::Locked && self.other.is_none()
    }

    /// Whether files on it can be read and nothing more.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        matches!(self.said.state, State::ReadOnly | State::Asleep)
    }

    /// Whether the person can have it ejected.
    #[must_use]
    pub fn can_be_ejected(&self) -> bool {
        self.said.can_be_ejected() && self.other.is_none()
    }

    /// Whether it is one that can be called something else, though perhaps
    /// not now: [`Drive::is_read_only`]. A disk inside the computer keeps
    /// its name.
    #[must_use]
    pub fn can_be_renamed(&self) -> bool {
        self.said.can_be_ejected() && self.path().is_some()
    }

    /// Whether everyone here may use it or only the person, for a drive
    /// where an administrator can change that.
    #[must_use]
    pub fn is_everyones(&self) -> Option<bool> {
        let everyone = match self.said.whose {
            Whose::Everyone => true,
            Whose::Person(_) => false,
            Whose::Files => return None,
        };
        (self.other.is_none() && self.said.number.is_some()).then_some(everyone)
    }

    /// Whether the room on it is nearly used up, for its amber bar.
    #[must_use]
    pub fn is_nearly_full(&self) -> bool {
        !self.is_read_only() && self.room.is_some_and(Room::is_nearly_full)
    }

    /// The line under its name: "120 GB free of 500 GB", or in a word or two
    /// why there is no such number.
    #[must_use]
    pub fn line(&self) -> Text {
        let size = |bytes| format::file_size(bytes);
        if let Some(other) = &self.other {
            return t!("file-kit-drive-in-use", name = format::file_name(other).into_owned());
        }
        match (self.said.state, self.room) {
            (State::Locked, _) => {
                let lock = self.said.format.clone().unwrap_or_default();
                t!("file-kit-drive-locked", size = size(self.said.size), lock = lock)
            }
            (State::Unreadable, _) => t!("file-kit-drive-unreadable"),
            (State::ReadOnly | State::Asleep, _) => {
                t!("file-kit-drive-read-only", size = size(self.said.size))
            }
            (State::Open, Some(room)) => room.words(),
            (State::Open, None) => size(self.said.size),
        }
    }

    /// What a person has to know of it, in a sentence: why they cannot open
    /// it or change what is on it, or that it is nearly full.
    #[must_use]
    pub fn note(&self) -> Option<Text> {
        if let Some(other) = &self.other {
            return Some(t!(
                "file-kit-drive-of-other",
                name = format::file_name(other).into_owned()
            ));
        }
        Some(match self.said.state {
            State::Locked => {
                let lock = self.said.format.clone().unwrap_or_default();
                t!("file-kit-drive-is-locked", lock = lock)
            }
            State::Unreadable => t!("file-kit-drive-is-unreadable"),
            State::Asleep => t!("file-kit-drive-is-asleep"),
            State::ReadOnly if self.said.kind == Kind::Disc => t!("file-kit-drive-is-disc"),
            State::ReadOnly => t!("file-kit-drive-is-read-only"),
            State::Open if self.is_nearly_full() => t!("file-kit-drive-nearly-full"),
            State::Open => return None,
        })
    }
}

/// How many were made, by which the subscription of each is known.
static MADE: AtomicU64 = AtomicU64::new(0);

/// What changed with the drives, for [`Drives::hear`].
#[derive(Clone, Debug, PartialEq)]
pub struct News(Arc<[Drive]>);

/// Where what is known of the drives comes from.
#[derive(Clone, Debug)]
pub struct Source {
    /// The file with the list that volumed writes.
    pub list: PathBuf,
    /// The number of the person who sees them, whom the program runs as.
    pub me: u32,
    /// What says how much room the drive has that a folder is on.
    pub room: fn(&Path) -> Option<Room>,
}

impl Source {
    /// The computer's drives, for the person with the number `me`.
    #[must_use]
    pub fn of_the_system(me: u32) -> Source {
        Source { list: file_work::drives::PATH.into(), me, room: Room::at }
    }
}

/// The drives, the main disk first.
#[derive(Clone, Debug)]
pub struct Drives {
    number: u64,
    source: Source,
    all: Arc<[Drive]>,
    caller: Caller,
}

impl Drives {
    /// The drives as the person with the number `me` sees them, whom the
    /// program runs as.
    #[must_use]
    pub fn new(me: u32) -> Drives {
        Drives::from_source(Source::of_the_system(me))
    }

    /// The drives as `source` has them.
    #[must_use]
    pub fn from_source(source: Source) -> Drives {
        let all = follow::read(&source).into();
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        Drives { number, source, all, caller: Caller::default() }
    }

    /// Tells the drives with their room, at first and whenever something
    /// about them changed, for [`Drives::hear`].
    #[must_use]
    pub fn news<C: Commands>(&self, make: impl Fn(News) -> C + 'static) -> Subscription<C> {
        let drives = self.clone();
        dukui::subscription::stream(("file-kit.drives", self.number), move || drives.follow())
            .map(make)
    }

    fn follow(&self) -> Following<News> {
        let following = follow::start(self.source.clone());
        self.caller.takes(&following);
        following
    }

    /// Has the drives asked for their room again, about once a second
    /// however often this is called.
    pub fn ask_room(&self) {
        self.caller.call();
    }

    /// Takes what the thread told, and says whether something is to be drawn
    /// again.
    pub fn hear(&mut self, News(all): News) -> bool {
        let is_new = self.all != all;
        self.all = all;
        is_new
    }

    /// All of them, the main disk first.
    #[must_use]
    pub fn all(&self) -> &[Drive] {
        &self.all
    }

    /// The disk Dukovo is on.
    #[must_use]
    pub fn main_disk(&self) -> Option<&Drive> {
        self.all.iter().find(|drive| drive.said.kind == Kind::System)
    }

    /// The one that volumed calls `name`, which is its name in every
    /// [`Ask`](file_work::drives::Ask).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Drive> {
        self.all.iter().find(|drive| drive.said.name.as_deref() == Some(name))
    }

    /// The one that `path` is on. None for what is on another computer or on
    /// a phone, though both are beneath the folder of the main disk.
    #[must_use]
    pub fn of(&self, path: &str) -> Option<&Drive> {
        if [NETWORK, PHONES].iter().any(|top| file_work::is_in(path, top)) {
            return None;
        }
        let on = self.all.iter().filter_map(|drive| Some((drive.said.place.as_deref()?, drive)));
        let on = on.filter(|(place, _)| file_work::is_in(path, place));
        on.max_by_key(|(place, _)| place.len()).map(|(_, drive)| drive)
    }

    /// Where Copy to and Move to can go: the drives that were plugged in
    /// and that the person can write to.
    #[must_use]
    pub fn goals(&self) -> Vec<Goal> {
        let writable = self
            .all
            .iter()
            .filter(|drive| drive.said.kind != Kind::System && drive.said.state == State::Open);
        let goal =
            |drive: &Drive| Some(Goal { path: drive.path()?.to_owned(), words: drive.words() });
        writable.filter_map(goal).collect()
    }
}

/// The drives in `list` as the account `me` sees them, whose room `room`
/// says by their folders. `called` names an account.
fn seen(
    list: List,
    me: u32,
    room: impl Fn(&str) -> Option<Room>,
    called: impl Fn(u32) -> Arc<str>,
) -> Vec<Drive> {
    let drives = list.drives.into_iter().map(|said| {
        let other = match said.whose {
            Whose::Person(uid) if uid != me => Some(called(uid)),
            Whose::Person(_) | Whose::Everyone | Whose::Files => None,
        };
        let mut drive = Drive { said, room: None, other };
        drive.room = drive.path().and_then(&room);
        drive
    });
    drives.collect()
}

/// The list where volumed wrote none: the main disk alone, which is there
/// or nothing would run.
fn main_disk_alone() -> List {
    let main = Said {
        name: None,
        device: String::new(),
        place: Some("/".into()),
        kind: Kind::System,
        state: State::Open,
        format: None,
        size: 0,
        maker: None,
        number: None,
        whose: Whose::Files,
    };
    List { drives: vec![main] }
}

#[cfg(test)]
mod tests {
    use file_work::drives::Kind;

    use super::*;
    use crate::scratch;

    fn said(name: &str, kind: Kind, state: State, whose: Whose) -> Said {
        let is_open = !matches!(state, State::Locked | State::Unreadable);
        Said {
            name: Some(name.into()),
            device: "sdb1".into(),
            place: is_open.then(|| format!("/volumes/{name}")),
            kind,
            state,
            format: (state == State::Locked).then(|| "BitLocker".into()),
            size: 32_000_000_000,
            maker: None,
            number: Some("0700".into()),
            whose,
        }
    }

    fn drives(more: Vec<Said>) -> Drives {
        let mut list = main_disk_alone();
        list.drives.extend(more);
        let room = |path: &str| {
            let free = if path == "/" { 4_200_000_000 } else { 12_000_000_000 };
            Some(Room { free, total: 500_000_000_000 })
        };
        let all = seen(list, 1000, room, |uid| format!("dana{uid}").into()).into();
        Drives { number: 0, source: Source::of_the_system(1000), all, caller: Caller::default() }
    }

    fn english(text: Option<&Text>) -> String {
        text.map_or_else(String::new, scratch::said)
    }

    #[test]
    fn a_drive_of_another_person_is_shown_and_not_opened() {
        let drives = drives(vec![
            said("MINE", Kind::Usb, State::Open, Whose::Person(1000)),
            said("THEIRS", Kind::Usb, State::Open, Whose::Person(1001)),
            said("SHUT", Kind::Usb, State::Locked, Whose::Person(1001)),
        ]);
        let mine = drives.get("MINE").unwrap();
        assert_eq!(mine.path(), Some("/volumes/MINE"));
        assert!(mine.can_be_ejected() && mine.can_be_renamed());
        assert_eq!(english(mine.note().as_ref()), "");
        let theirs = drives.get("THEIRS").unwrap();
        assert_eq!((theirs.path(), theirs.room), (None, None), "it is not even asked for its room");
        assert!(!theirs.can_be_ejected() && !theirs.can_be_renamed());
        assert_eq!(scratch::said(&theirs.line()), "In use by dana1001");
        assert!(!drives.get("SHUT").unwrap().is_locked(), "their password is not asked for here");
        let goals: Vec<String> = drives.goals().into_iter().map(|goal| goal.path).collect();
        assert_eq!(goals, ["/volumes/MINE"]);
    }

    #[test]
    fn a_drive_says_why_it_cannot_be_changed_or_opened() {
        let drives = drives(vec![
            said("SHUT", Kind::Usb, State::Locked, Whose::Files),
            said("NEW", Kind::Inside, State::Unreadable, Whose::Files),
            said("WINDOWS", Kind::Inside, State::Asleep, Whose::Files),
            said("FILM", Kind::Disc, State::ReadOnly, Whose::Files),
            said("CARD", Kind::Card, State::ReadOnly, Whose::Files),
        ]);
        let line = |name| scratch::said(&drives.get(name).unwrap().line());
        let note = |name| english(drives.get(name).unwrap().note().as_ref());
        assert_eq!(line("SHUT"), "32 GB, locked with BitLocker");
        assert_eq!(line("FILM"), "32 GB, can only be read");
        assert!(note("WINDOWS").starts_with("Windows left this drive asleep"));
        assert!(note("NEW").starts_with("Dukovo cannot read this drive"));
        let notes = ["SHUT", "NEW", "WINDOWS", "FILM", "CARD"].map(note);
        for (at, note) in notes.iter().enumerate() {
            assert!(!note.is_empty() && !notes[..at].contains(note), "{note}");
        }
        assert!(drives.goals().is_empty());
        assert!(!drives.get("WINDOWS").unwrap().can_be_ejected(), "it is inside");
    }

    #[test]
    fn the_main_disk_is_there_without_a_word_of_volumed_and_warns_when_nearly_full() {
        let drives = drives(vec![said("A", Kind::Usb, State::Open, Whose::Everyone)]);
        let main = drives.main_disk().unwrap();
        assert_eq!(scratch::said(&main.words()), "Main disk");
        assert_eq!(scratch::said(&main.line()), "4.2 GB free of 500 GB");
        assert_eq!(english(main.note().as_ref()), "Nearly full");
        assert!(!main.can_be_renamed() && !main.can_be_ejected());
        assert_eq!(main.is_everyones(), None);
        assert_eq!(drives.get("A").unwrap().is_everyones(), Some(true));
        let on = |path| drives.of(path).unwrap().path().unwrap().to_owned();
        assert_eq!(on("/volumes/A/b/c"), "/volumes/A");
        assert_eq!(on("/volumes/AB"), "/");
        assert!(drives.of("/network/nas/media").is_none());
        assert!(drives.of("/phones/Pixel 9/DCIM").is_none());
        assert_eq!(on("/networks"), "/");
    }

    #[test]
    fn a_drive_without_a_label_says_what_it_is() {
        let drives = drives(vec![
            said("sdb1", Kind::Usb, State::Open, Whose::Everyone),
            said("HOLIDAY", Kind::Card, State::Open, Whose::Everyone),
        ]);
        let words = |name| scratch::said(&drives.get(name).unwrap().words());
        assert_eq!(words("sdb1"), "USB drive (sdb1)");
        assert_eq!(words("HOLIDAY"), "HOLIDAY");
    }

    #[test]
    fn a_drive_is_nearly_full_by_its_share_and_by_its_bytes() {
        let room = |free, total| Room { free, total };
        assert!(room(4_000_000_000, 500_000_000_000).is_nearly_full());
        assert!(!room(20_000_000_000, 1_000_000_000_000).is_nearly_full(), "2 percent of 1 TB");
        assert!(!room(4_000_000_000, 8_000_000_000).is_nearly_full(), "half of a stick");
        assert!((room(1, 4).used() - 0.75).abs() < f32::EPSILON);
        assert!(room(0, 0).used().abs() < f32::EPSILON);
    }
}
