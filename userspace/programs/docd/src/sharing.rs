// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which folders of the person's name other people in their access lists,
//! for those people to find ([`file_work::shared`]).
//!
//! authd(8) keeps the list and docd says what goes in it: after each job
//! that gave rights, or moved or took away a folder that is in it, and once
//! at its start, since programs that know nothing of docd do the same.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::mpsc::Receiver;

use acl::Tag;
use file_work::allow::Asked;
use file_work::is_in;
use file_work::plan::{Act, Step};
use file_work::shared::{self, List, News, PEOPLE_MAX};

use crate::authd::Authd;
use crate::report::report;

/// The bit of the rights that lets somebody look into a folder.
const READ: u8 = 4;
/// Where the drives are that can be pulled out, each in a folder there.
const DRIVES: &str = "/volumes";
/// What is on other machines, and nobody here is named in.
const ELSEWHERE: [&str; 2] = ["/network", "/phones"];

/// What jobs did that can have changed which folders are shared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    /// The folders that were moved, from where and to where, in turn.
    moved: Vec<(String, String)>,
    /// The folders that got rights or came to a place, where they are now.
    folders: Vec<String>,
}

impl Touched {
    /// What a job that does `act` did by its `steps`; none if it only made
    /// files.
    #[must_use]
    pub fn of(act: &Act, steps: &[Step]) -> Option<Touched> {
        let makes =
            |step| matches!(step, &Step::Made { .. } | &Step::New { .. } | &Step::Pointed { .. });
        // What is deleted for good has no steps.
        let matters = *act == Act::Delete || !steps.iter().all(makes);
        matters.then(|| Touched::by(steps))
    }

    fn by(steps: &[Step]) -> Touched {
        let mut touched = Touched::default();
        for step in steps {
            match step {
                Step::Moved { from, to, seen } if seen.folder => {
                    touched.moves(from.clone(), to.clone());
                    touched.folders.push(to.clone());
                }
                Step::Rights { path, seen, .. } | Step::Back { path, seen } if seen.folder => {
                    touched.folders.push(path.clone());
                }
                _ => {}
            }
        }
        touched
    }

    /// Takes that the folder `from` is at `to` now.
    fn moves(&mut self, from: String, to: String) {
        for folder in &mut self.folders {
            if let Some(now) = moved(folder, &from, &to) {
                *folder = now;
            }
        }
        self.moved.push((from, to));
    }

    /// Takes in what a later job did.
    fn then(&mut self, later: Touched) {
        for (from, to) in later.moved {
            self.moves(from, to);
        }
        self.folders.extend(later.folders);
    }

    /// Where what was at `path` before all of it is now.
    fn now_at(&self, path: &str) -> String {
        self.moved
            .iter()
            .fold(path.to_owned(), |path, (from, to)| moved(&path, from, to).unwrap_or(path))
    }
}

/// Where `path` is once `from` is at `to`, if that has moved it.
fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    is_in(path, from).then(|| format!("{to}{}", &path[from.len()..]))
}

/// What a folder says of whom it is shared with.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Look {
    /// The numbers of the people its access list names, in order. Nobody, if
    /// it is not there or not the person's own.
    With(Vec<u32>),
    /// It cannot be asked now.
    Unknown,
}

/// Looks at the folder at `path`, for its owner `me`.
fn look(path: &str, me: u32) -> Look {
    let nobody = Look::With(Vec::new());
    if ELSEWHERE.iter().any(|elsewhere| is_in(path, elsewhere)) {
        return nobody;
    }
    let facts = match fs::symlink_metadata(path) {
        Err(why) if why.kind() == io::ErrorKind::NotFound && !is_away(path) => return nobody,
        Err(_) => return Look::Unknown,
        Ok(facts) => facts,
    };
    if !facts.is_dir() || facts.uid() != me {
        return nobody;
    }
    let Ok(list) = acl::access_list(Path::new(path), facts.mode(), true) else {
        return Look::Unknown;
    };
    let mask = list.mask().unwrap_or(7);
    let may_look = list.entries.iter().filter(|entry| entry.perm & mask & READ != 0);
    let people = may_look.filter(|entry| entry.tag == Tag::User && entry.id != me);
    Look::With(people.map(|entry| entry.id).take(PEOPLE_MAX).collect())
}

/// Whether `path` is on a drive that is not plugged in now.
fn is_away(path: &str) -> bool {
    let on_it = path.strip_prefix(DRIVES).and_then(|path| path.strip_prefix('/'));
    let drive = on_it.and_then(|path| path.split('/').next());
    drive.is_some_and(|drive| {
        let drive = file_work::join(DRIVES, drive);
        fs::symlink_metadata(drive).is_err_and(|why| why.kind() == io::ErrorKind::NotFound)
    })
}

/// What authd is to hear, which has `list` for the person, after what was
/// `touched`.
fn news(list: &List, touched: &Touched, look: impl Fn(&str) -> Look) -> Vec<News> {
    let mut news = Vec::new();
    let mut known: Vec<(String, Vec<u32>)> = Vec::new();
    for mine in &list.by_me {
        let path = touched.now_at(&mine.path);
        let with = match look(&path) {
            Look::With(with) => with,
            Look::Unknown => mine.with.clone(),
        };
        let was = (path != mine.path).then(|| mine.path.clone());
        if was.is_some() || with != mine.with {
            news.push(News { path: path.clone(), was, with: with.clone() });
        }
        known.push((path, with));
    }
    // The outer ones first.
    let mut folders = touched.folders.clone();
    folders.sort_unstable();
    folders.dedup();
    for path in folders {
        let is_known = known.iter().any(|(known, _)| *known == path);
        // What is in a folder that somebody shares is found by that one.
        if is_known || list.with_me.iter().any(|theirs| is_in(&path, &theirs.path)) {
            continue;
        }
        let Look::With(with) = look(&path) else { continue };
        let is_found = known.iter().any(|(outer, people)| {
            is_in(&path, outer) && with.iter().all(|person| people.contains(person))
        });
        if with.is_empty() || is_found {
            continue;
        }
        news.push(News { path: path.clone(), was: None, with: with.clone() });
        known.push((path, with));
    }
    news
}

/// Says to authd what is shared of the person `me`, now and after all that
/// comes by `touched`.
pub fn say(authd: &Authd, me: u32, touched: &Receiver<Touched>) {
    let mut next = Touched::default();
    loop {
        if let Err(why) = say_of(authd, me, &next) {
            report(&format!("nobody hears which folders are shared: {why}"));
        }
        next = match touched.recv() {
            Ok(next) => next,
            Err(_) => return,
        };
        while let Ok(later) = touched.try_recv() {
            next.then(later);
        }
    }
}

fn say_of(authd: &Authd, me: u32, touched: &Touched) -> io::Result<()> {
    let list = match fs::read(shared::file(me)) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => List::default(),
        bytes => List::parse(&bytes?).map_err(io::Error::other)?,
    };
    for news in news(&list, touched, |path| look(path, me)) {
        authd.connect()?.say(&Asked::Shared(news))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use file_work::plan::{Moment, Seen};
    use file_work::shared::{Mine, Theirs};

    use super::*;

    const ERIN: u32 = 1001;
    const FINN: u32 = 1002;

    fn seen(folder: bool) -> Seen {
        let none = Moment::default();
        Seen { dev: 1, ino: 1, folder, size: 0, modified: none, changed: none }
    }

    fn rights(path: &str) -> Step {
        Step::Rights {
            path: path.into(),
            seen: seen(true),
            owner: 1000,
            group: 1000,
            mode: 0o700,
            access: None,
            inherited: None,
        }
    }

    fn moved(from: &str, to: &str) -> Step {
        Step::Moved { from: from.into(), to: to.into(), seen: seen(true) }
    }

    fn by_me(folders: &[(&str, &[u32])]) -> List {
        let mine = |&(path, with): &(&str, &[u32])| Mine { path: path.into(), with: with.into() };
        List { by_me: folders.iter().map(mine).collect(), ..List::default() }
    }

    /// What is said after `steps`, where these folders are shared like this
    /// and no others.
    fn said(list: &List, steps: &[Step], there: &[(&str, &[u32])]) -> Vec<News> {
        let there: BTreeMap<&str, &[u32]> = there.iter().copied().collect();
        let look = |path: &str| Look::With(there.get(path).copied().unwrap_or_default().into());
        news(list, &Touched::by(steps), look)
    }

    fn one(path: &str, was: Option<&str>, with: &[u32]) -> News {
        News { path: path.into(), was: was.map(String::from), with: with.into() }
    }

    #[test]
    fn a_folder_that_was_shared_is_said_and_not_what_is_in_it() {
        let steps = [rights("/a/b/c"), rights("/a/b"), rights("/a"), rights("/d")];
        let there: [(&str, &[u32]); 3] =
            [("/a", &[ERIN]), ("/a/b", &[ERIN]), ("/a/b/c", &[ERIN, FINN])];
        let expected = [one("/a", None, &[ERIN]), one("/a/b/c", None, &[ERIN, FINN])];
        assert_eq!(said(&List::default(), &steps, &there), expected);
        // It is known now, and nothing is new.
        let list = by_me(&[("/a", &[ERIN]), ("/a/b/c", &[ERIN, FINN])]);
        assert_eq!(said(&list, &steps, &there), []);
    }

    #[test]
    fn a_shared_folder_is_followed_where_it_goes() {
        let list = by_me(&[("/a/lake", &[ERIN]), ("/b", &[ERIN]), ("/c", &[FINN])]);
        let steps = [moved("/a", "/x"), moved("/x/lake", "/x/sea"), moved("/b", "/bb")];
        let there: [(&str, &[u32]); 3] =
            [("/x/sea", &[ERIN]), ("/bb", &[ERIN, FINN]), ("/c", &[FINN])];
        let expected =
            [one("/x/sea", Some("/a/lake"), &[ERIN]), one("/bb", Some("/b"), &[ERIN, FINN])];
        assert_eq!(said(&list, &steps, &there), expected);
    }

    #[test]
    fn what_is_gone_or_closed_is_shared_no_more() {
        let list = by_me(&[("/a", &[ERIN, FINN]), ("/b", &[ERIN])]);
        let expected = [one("/a", None, &[ERIN]), one("/b", None, &[])];
        assert_eq!(said(&list, &[], &[("/a", &[ERIN])]), expected);
        // What cannot be asked stays as it was, wherever it is.
        let nothing = |_: &str| Look::Unknown;
        assert_eq!(news(&list, &Touched::default(), nothing), []);
        let moved = Touched::by(&[moved("/b", "/c")]);
        assert_eq!(news(&list, &moved, nothing), [one("/c", Some("/b"), &[ERIN])]);
    }

    #[test]
    fn what_a_person_puts_into_a_folder_shared_with_them_is_not_their_own_to_share() {
        let theirs = Theirs { owner: ERIN, path: "/users/erin/lake".into() };
        let list = List { with_me: vec![theirs], ..List::default() };
        let to = "/users/erin/lake/mine";
        assert_eq!(said(&list, &[moved("/users/dana/mine", to)], &[(to, &[ERIN])]), []);
    }

    #[test]
    fn what_waited_is_one_with_what_came_later() {
        let mut touched = Touched::by(&[rights("/a/b"), moved("/a", "/c")]);
        touched.then(Touched::by(&[moved("/c", "/d"), rights("/e")]));
        assert_eq!(touched.folders, ["/d/b", "/d", "/d", "/e"]);
        assert_eq!(touched.now_at("/a/b/x"), "/d/b/x");
        assert_eq!(touched.now_at("/ab"), "/ab");
    }

    #[test]
    fn a_folder_names_whoever_may_look_into_it() {
        let folder = std::env::temp_dir().join(format!("docd-sharing-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let path = folder.to_str().unwrap();
        let me = fs::metadata(&folder).unwrap().uid();
        assert_eq!(look(path, me), Look::With(Vec::new()));
        assert_eq!(look(path, me + 1), Look::With(Vec::new()), "it is somebody else's");
        assert_eq!(look(&format!("{path}/gone"), me), Look::With(Vec::new()));
        assert_eq!(look("/volumes/NOT-THERE/lake", me), Look::Unknown);
        fs::remove_dir(&folder).unwrap();
    }
}
