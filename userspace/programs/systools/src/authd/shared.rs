// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders that the people of this computer share with each other
//! ([`file_work::shared`]).
//!
//! What a folder's access list says is the kernel's to go by, and authd
//! gives nobody a right to anything here. It keeps, for each person, what
//! their docd says of their own folders, in [`KEPT`]; writes for each who is
//! signed in what they share and what others share with them; and tells
//! somebody of a folder that is new to them. docd is the one program that
//! says so, and only of the person that it runs as, so nobody can put a
//! folder in another's name. authd opens none of the folders: one may be on
//! a drive that never answers.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, fchown};
use std::time::{Duration, Instant};

use accounts::request::Answer;
use accounts::{Table, User};
use file_work::allow::Refused;
use file_work::shared::{self, FOLDERS_MAX, List, Mine, News, Off, Theirs};
use file_work::split;
use notifications::{Action, Does, Send};

use super::file_service::words::quoted;
use super::managing;
use super::{Authd, Files, family, read_text, replace};
use crate::util;

/// What each person shares, by their number: root's alone, since it says
/// what folders people have.
const KEPT: &str = "/system/state/authd/shared.json";

/// How many times one person's folders make themselves known to another
/// within [`TELL_WITHIN`]: the list says the rest.
const TELL_MAX: usize = 10;

/// See [`TELL_MAX`].
const TELL_WITHIN: Duration = Duration::from_hours(1);

/// What the notifications are from.
const APP: &str = "Atlas";

/// What all people share.
#[derive(Default)]
pub(super) struct Shares {
    /// By the number of whoever shares it; none before it was read.
    of: Option<BTreeMap<u32, Vec<Mine>>>,
    /// When somebody was told of another's folders, by both their numbers.
    told: BTreeMap<(u32, u32), VecDeque<Instant>>,
}

/// What a change of the list is to somebody.
#[derive(Debug, Default, PartialEq, Eq)]
struct Changed {
    /// Those whose list is another now.
    lists: BTreeSet<u32>,
    /// Those for whom the folder is new.
    new_to: Vec<u32>,
}

/// Those who the folder that `news` is about is new to, of `owner`'s.
fn new_to(of: &BTreeMap<u32, Vec<Mine>>, owner: u32, news: &News) -> Vec<u32> {
    let mine = of.get(&owner).into_iter().flatten();
    let had: Vec<u32> =
        mine.filter(|one| news.is_of(one)).flat_map(|one| one.with.iter().copied()).collect();
    let with = news.with.iter().copied();
    with.filter(|uid| *uid != owner && !had.contains(uid)).collect()
}

/// Takes `news` of a folder of `owner`'s into what everyone shares.
fn take(of: &mut BTreeMap<u32, Vec<Mine>>, owner: u32, news: News) -> Result<Changed, String> {
    let new_to = new_to(of, owner, &news);
    let mine = of.entry(owner).or_default();
    let (is, others): (Vec<&Mine>, Vec<&Mine>) = mine.iter().partition(|one| news.is_of(one));
    let had: BTreeSet<u32> = is.iter().flat_map(|one| one.with.iter().copied()).collect();
    let stay = others.len();
    let with: BTreeSet<u32> = news.with.iter().copied().filter(|&uid| uid != owner).collect();
    if !with.is_empty() && stay >= FOLDERS_MAX {
        return Err(format!("somebody shares {FOLDERS_MAX} folders at most"));
    }
    mine.retain(|one| !news.is_of(one));
    if !with.is_empty() {
        let at = mine.partition_point(|one| one.path < news.path);
        mine.insert(at, Mine { path: news.path, with: with.iter().copied().collect() });
    }
    if mine.is_empty() {
        of.remove(&owner);
    }
    Ok(Changed { lists: had.into_iter().chain(with).chain([owner]).collect(), new_to })
}

/// Has nothing left of the account `uid`, and gives those whose list is
/// another without it.
fn forget(of: &mut BTreeMap<u32, Vec<Mine>>, uid: u32) -> BTreeSet<u32> {
    let own = of.remove(&uid).into_iter().flatten().flat_map(|one| one.with);
    let mut changed: BTreeSet<u32> = own.collect();
    for (&owner, folders) in &mut *of {
        for folder in &mut *folders {
            let had = folder.with.len();
            folder.with.retain(|&with| with != uid);
            changed.extend((folder.with.len() < had).then_some(owner));
        }
        folders.retain(|folder| !folder.with.is_empty());
    }
    of.retain(|_, folders| !folders.is_empty());
    changed
}

/// What the list says to the account `uid`, whose managers keep it from
/// `off`.
fn list(of: &BTreeMap<u32, Vec<Mine>>, uid: u32, off: Vec<Off>) -> List {
    let theirs = |(&owner, folders): (&u32, &Vec<Mine>)| {
        let with_me = folders.iter().filter(|folder| folder.with.contains(&uid));
        with_me.map(|folder| Theirs { owner, path: folder.path.clone() }).collect::<Vec<_>>()
    };
    List {
        by_me: of.get(&uid).cloned().unwrap_or_default(),
        with_me: of.iter().flat_map(theirs).collect(),
        off,
    }
}

/// What tells `to` that the person `by` shares the folder at `path` with
/// them.
fn notice(by: &User, path: &str, to: u32) -> Send {
    let name = split(path).map_or(path, |(_, name)| name);
    let open = Action {
        id: "open".into(),
        label: "Open".into(),
        does: Some(Does::OpenFolder(path.to_owned())),
    };
    Send {
        title: format!("{} shares {} with you", accounts::shown(&by.name), quoted(name)),
        body: "You find it in Atlas, under Shared with me.".into(),
        app: Some(APP.into()),
        to: vec![to],
        actions: vec![open],
        ..Send::default()
    }
}

impl Shares {
    /// What everyone shares.
    fn of(&mut self) -> &mut BTreeMap<u32, Vec<Mine>> {
        self.of.get_or_insert_with(|| {
            let text = match read_text(KEPT) {
                Ok(text) if text.is_empty() => return BTreeMap::new(),
                text => text.map_err(|err| util::strip_os_error(&err)),
            };
            let read =
                text.and_then(|text| serde_json::from_str(&text).map_err(|err| err.to_string()));
            read.unwrap_or_else(|why| {
                // Each docd says anew what its person shares.
                eprintln!("authd: {KEPT}: {why}");
                BTreeMap::new()
            })
        })
    }

    /// Whether `to` may be told of one more folder of `owner`'s now.
    fn may_tell(&mut self, owner: u32, to: u32, now: Instant) -> bool {
        let is_late = |at: &Instant| now.saturating_duration_since(*at) >= TELL_WITHIN;
        self.told.retain(|_, times| times.back().is_some_and(|at| !is_late(at)));
        let times = self.told.entry((owner, to)).or_default();
        while times.front().is_some_and(is_late) {
            times.pop_front();
        }
        let may = times.len() < TELL_MAX;
        if may {
            times.push_back(now);
        }
        may
    }

    fn write(&mut self) {
        let text = serde_json::to_string(self.of()).map_err(|err| err.to_string());
        if let Err(why) = text.and_then(|text| replace(KEPT, &text, 0o600)) {
            eprintln!("authd: {why}");
        }
    }
}

/// Writes `list` for `user`, who is signed in.
fn write_for(user: &User, list: &List) -> io::Result<()> {
    let path = shared::file(user.uid);
    let new = format!("{path}.new");
    let mut file =
        fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o400).open(&new)?;
    file.write_all(&serde_json::to_vec(list)?)?;
    fchown(&file, Some(user.uid), Some(user.gid))?;
    fs::rename(&new, &path)
}

impl Authd {
    /// The file service of the account `owner` says `news` of a folder.
    pub(super) fn shares(
        &mut self,
        files: &Files,
        owner: u32,
        mut news: News,
        now: Instant,
    ) -> Answer {
        let refused = |why: String| Answer::Refused(Refused::Failed(why).write());
        // The guest's number goes to the next guest, so it is in no list.
        let is_person = |user: &&User| user.is_person() && !files.is_guest(user);
        let people = || files.users.entries().filter(is_person);
        let Some(by) = people().find(|user| user.uid == owner) else {
            return Answer::Done(String::new());
        };
        if let Err(why) = news.check() {
            return Answer::Refused(Refused::Unclear(why).write());
        }
        news.with.retain(|&uid| people().any(|user| user.uid == uid));
        // What they shared before the rule goes on, also under another name.
        let is_new = !new_to(self.shares.of(), owner, &news).is_empty();
        if is_new && managing::off_for(owner).contains(&Off::Sharing) {
            return refused("this account's managers keep it from sharing folders".into());
        }
        let path = news.path.clone();
        let changed = match take(self.shares.of(), owner, news) {
            Ok(changed) => changed,
            Err(why) => return refused(why),
        };
        self.shares.write();
        for user in people().filter(|user| changed.lists.contains(&user.uid)) {
            self.write_shared_for(user);
        }
        for to in changed.new_to {
            if self.shares.may_tell(owner, to, now) {
                family::send(notice(by, &path, to));
            }
        }
        Answer::Done(String::new())
    }

    /// Writes what `user` shares and what is shared with them, if they are
    /// signed in.
    pub(super) fn write_shared_for(&mut self, user: &User) {
        if !self.file_services.has(user.uid) {
            return;
        }
        let off = managing::off_for(user.uid);
        if let Err(err) = write_for(user, &list(self.shares.of(), user.uid, off)) {
            let path = shared::file(user.uid);
            eprintln!("authd: cannot write {path}: {}", util::strip_os_error(&err));
        }
    }

    /// Has nothing left of the account `uid`, whose number may come back to
    /// another person.
    pub(super) fn forget_shared(&mut self, users: &Table<User>, uid: u32) {
        let of = self.shares.of();
        let is_in = of.contains_key(&uid) || !list(of, uid, Vec::new()).with_me.is_empty();
        if !is_in {
            return;
        }
        let changed = forget(of, uid);
        self.shares.write();
        for user in users.entries().filter(|user| changed.contains(&user.uid)) {
            self.write_shared_for(user);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::managed::Managed;
    use super::*;

    const DANA: u32 = 1000;
    const ERIN: u32 = 1001;
    const FINN: u32 = 1002;

    fn news(path: &str, was: Option<&str>, with: &[u32]) -> News {
        News { path: path.into(), was: was.map(String::from), with: with.to_vec() }
    }

    fn user(name: &str, uid: u32) -> User {
        User {
            name: name.into(),
            uid,
            gid: uid,
            full_name: String::new(),
            home: format!("/users/{name}"),
            shell: String::new(),
        }
    }

    #[test]
    fn whoever_is_new_to_a_folder_is_told_of_it_once() {
        let mut of = BTreeMap::new();
        let say = |of: &mut _, news| take(of, DANA, news).unwrap();
        // Nobody shares a folder with themselves.
        let first = say(&mut of, news("/a", None, &[ERIN, DANA]));
        assert_eq!(first, Changed { lists: [DANA, ERIN].into(), new_to: vec![ERIN] });
        assert_eq!(say(&mut of, news("/a", None, &[ERIN, FINN])).new_to, [FINN]);
        assert_eq!(new_to(&of, DANA, &news("/a", None, &[ERIN, DANA])), [0; 0]);
        assert_eq!(new_to(&of, DANA, &news("/b", None, &[ERIN])), [ERIN]);
        assert_eq!(new_to(&of, DANA, &news("/b", Some("/a"), &[ERIN])), [0; 0]);
        // It has another name, and the same people.
        let moved = say(&mut of, news("/b", Some("/a"), &[ERIN, FINN]));
        assert_eq!(moved, Changed { lists: [DANA, ERIN, FINN].into(), new_to: Vec::new() });
        let mine = vec![Mine { path: "/b".into(), with: vec![ERIN, FINN] }];
        assert_eq!(list(&of, DANA, Vec::new()), List { by_me: mine, ..List::default() });
        let theirs = vec![Theirs { owner: DANA, path: "/b".into() }];
        assert_eq!(list(&of, ERIN, Vec::new()), List { with_me: theirs, ..List::default() });
    }

    #[test]
    fn a_list_says_what_managers_keep_its_person_from() {
        let file = "1000 manager 1001\n1000 connecting never\n1000 sharing never\n\
                    1002 manager 1001\n";
        let managed = Managed::parse(file);
        let off = |uid| managing::off(managed.rules(uid).as_ref());
        assert_eq!(off(DANA), [Off::Connecting, Off::Sharing]);
        assert_eq!(off(ERIN), []);
        assert_eq!(off(FINN), []);
        assert_eq!(list(&BTreeMap::new(), DANA, off(DANA)).off, off(DANA));
    }

    #[test]
    fn what_is_shared_no_more_is_in_nobodys_list() {
        let mut of = BTreeMap::new();
        take(&mut of, DANA, news("/a", None, &[ERIN])).unwrap();
        let over = take(&mut of, DANA, news("/a", None, &[])).unwrap();
        assert_eq!(over, Changed { lists: [DANA, ERIN].into(), new_to: Vec::new() });
        assert_eq!(of, BTreeMap::new());
    }

    #[test]
    fn an_account_that_is_gone_shares_nothing_and_is_shared_nothing() {
        let mut of = BTreeMap::new();
        take(&mut of, DANA, news("/a", None, &[ERIN, FINN])).unwrap();
        take(&mut of, DANA, news("/b", None, &[ERIN])).unwrap();
        take(&mut of, ERIN, news("/c", None, &[FINN])).unwrap();
        assert_eq!(forget(&mut of, ERIN), [DANA, FINN].into());
        let left = vec![Mine { path: "/a".into(), with: vec![FINN] }];
        assert_eq!(of, [(DANA, left)].into());
    }

    #[test]
    fn a_list_that_is_full_takes_no_more_but_changes_what_it_has() {
        let mut of = BTreeMap::new();
        for folder in 0..FOLDERS_MAX {
            take(&mut of, DANA, news(&format!("/{folder}"), None, &[ERIN])).unwrap();
        }
        assert!(take(&mut of, DANA, news("/more", None, &[ERIN])).is_err());
        assert!(take(&mut of, DANA, news("/7", None, &[FINN])).is_ok());
        assert!(take(&mut of, DANA, news("/moved", Some("/8"), &[ERIN])).is_ok());
        assert!(take(&mut of, DANA, news("/9", None, &[])).is_ok());
        assert!(take(&mut of, DANA, news("/more", None, &[ERIN])).is_ok());
        assert_eq!(of[&DANA].len(), FOLDERS_MAX);
        assert!(of[&DANA].is_sorted_by(|one, next| one.path < next.path));
    }

    #[test]
    fn nobody_is_told_of_all_folders_of_somebody_who_shares_many() {
        let mut shares = Shares::default();
        let start = Instant::now();
        let told = (0..20).filter(|_| shares.may_tell(DANA, ERIN, start)).count();
        assert_eq!(told, TELL_MAX);
        assert!(shares.may_tell(FINN, ERIN, start), "somebody else is heard");
        assert!(shares.may_tell(DANA, ERIN, start + TELL_WITHIN));
        shares.may_tell(FINN, ERIN, start + TELL_WITHIN * 3);
        assert_eq!(shares.told.len(), 1, "nothing is kept of what is long ago");
    }

    #[test]
    fn a_notice_names_the_folder_with_nothing_in_it_that_hides() {
        let send = notice(&user("dana", DANA), "/users/dana/At the\u{202e}lake", ERIN);
        assert_eq!(send.title, "dana shares “At the\\u{202e}lake” with you");
        assert_eq!(send.to, [ERIN]);
        assert_eq!(send.check(), Ok(()));
    }
}
