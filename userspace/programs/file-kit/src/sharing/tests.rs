// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What sharing a folder changes, for a household of alex, Dana and Kim.

use std::collections::BTreeSet;
use std::path::PathBuf;

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::plan::Moment;

use super::*;
use crate::scratch::Scratch;

const ALEX: u32 = 1000;
const DANA: Whom = Whom::Person(1001);
const KIM: Whom = Whom::Person(1002);
/// alex and Dana.
const FAMILY: Whom = Whom::People(50);

const HOME: &str = "/users/alex";
const PICTURES: &str = "/users/alex/Pictures";
const LAKE: &str = "/users/alex/Pictures/At the lake";

fn people() -> People {
    let scratch = Scratch::new();
    scratch.write(
        "passwd",
        "alex:x:1000:1000::/users/alex:/s\ndana:x:1001:1001:Dana:/users/dana:/s\n\
         kim:x:1002:1002:Kim:/users/kim:/s\n",
    );
    scratch.write("group", "alex:x:1000:\ndana:x:1001:\nfamily:x:50:alex,dana\n");
    let at = |name: &str| PathBuf::from(scratch.path(name));
    People::read(&at("passwd"), &at("group"))
}

/// A folder of `uid` with the mode `mode` and these entries in its list.
fn folder(path: &str, uid: u32, mode: u32, named: &[(Whom, u8)]) -> Folder {
    let mut acl = Acl::from_mode(mode);
    for &(whom, perm) in named {
        let (tag, id) = match whom {
            Whom::Person(uid) => (Tag::User, uid),
            Whom::People(gid) => (Tag::Group, gid),
            _ => panic!("{whom:?} has no entry of their own"),
        };
        acl.set(Entry { tag, id, perm });
    }
    if acl.has_named() {
        acl.set(Entry { tag: Tag::Mask, id: NO_ID, perm: 7 });
    }
    let none = Moment::default();
    let seen = Seen { dev: 1, ino: 1, folder: true, size: 0, modified: none, changed: none };
    let rights = Owned { uid, gid: uid, mode, acl, folder: true };
    Folder { path: path.into(), rights, seen }
}

/// The pictures from the lake, in the closed home of alex, with these entries
/// in their list and in that of the home.
fn lake(own: &[(Whom, u8)], home: &[(Whom, u8)]) -> Found {
    Found {
        folder: folder(LAKE, ALEX, 0o755, own),
        above: vec![
            folder("/", 0, 0o755, &[]),
            folder("/users", 0, 0o755, &[]),
            folder(HOME, ALEX, 0o700, home),
            folder(PICTURES, ALEX, 0o755, &[]),
        ],
        me: ALEX,
        people: people(),
        mine: Vec::new(),
        shares: Shares::default(),
        open_here: None,
    }
}

fn with(found: &Found, people: &[(Whom, May)]) -> Wanted {
    Wanted { people: people.into(), ..found.as_it_is() }
}

/// The rights that each folder gets for it to be shared with `people`.
fn work(found: &Found, wanted: &Wanted) -> Vec<(String, Rights)> {
    let Some((Act::Share(each), items)) = found.work(wanted) else { return Vec::new() };
    assert_eq!(items.len(), each.len());
    items.into_iter().map(|item| (item.path.clone(), each[&item.path].clone())).collect()
}

fn rights(may: &[(Whom, May)], out: &[Whom], inside: bool) -> Rights {
    Rights { may: may.into(), out: out.into(), inside, ..Rights::default() }
}

/// Passage for `people` through a folder that nobody came through before.
fn first_passage(people: &[Whom]) -> Rights {
    let may = people.iter().map(|&whom| (whom, May::Pass)).collect();
    Rights { may, closes: true, ..Rights::default() }
}

#[test]
fn somebody_new_gets_the_folder_and_the_way_to_it() {
    let found = lake(&[], &[]);
    assert_eq!(found.as_it_is().people, []);
    let wanted = with(&found, &[(DANA, May::Read), (KIM, May::Change)]);
    let expected = [
        (LAKE.into(), rights(&[(DANA, May::Read), (KIM, May::Change)], &[], true)),
        (HOME.into(), first_passage(&[DANA, KIM])),
        // The home closes it, though everybody may look into it.
        (PICTURES.into(), first_passage(&[DANA, KIM])),
    ];
    assert_eq!(work(&found, &wanted), expected);
    let closed = found.closed(&wanted.people);
    assert_eq!(closed.0.iter().map(|folder| &*folder.path).collect::<Vec<_>>(), [HOME]);
    assert!(closed.1.is_empty());
    // Or without the way, if somebody wants that.
    let shut = Wanted { through: false, ..wanted };
    assert_eq!(work(&found, &shut), expected[..1]);
}

#[test]
fn what_is_shared_already_is_no_work() {
    let found = lake(&[(DANA, 5), (FAMILY, 7), (KIM, 1)], &[(DANA, 1), (FAMILY, 1)]);
    let now = found.as_it_is();
    assert_eq!(now.people, [(DANA, May::Read), (FAMILY, May::Change)], "Kim only comes through");
    assert_eq!(found.work(&now), None);
    // A way that was closed since is opened, and nothing else changes.
    let found = lake(&[(DANA, 5)], &[]);
    let expected = [
        (LAKE.into(), rights(&[(DANA, May::Read)], &[], false)),
        (HOME.into(), first_passage(&[DANA])),
        (PICTURES.into(), first_passage(&[DANA])),
    ];
    assert_eq!(work(&found, &found.as_it_is()), expected);
}

#[test]
fn what_others_see_on_the_way_already_is_not_taken_from_them() {
    // Kim comes through the home and sees the pictures as everybody may.
    let found = lake(&[], &[(KIM, 1)]);
    let expected = [
        (LAKE.into(), rights(&[(DANA, May::Read)], &[], true)),
        (HOME.into(), rights(&[(DANA, May::Pass)], &[], false)),
    ];
    assert_eq!(work(&found, &with(&found, &[(DANA, May::Read)])), expected);
}

#[test]
fn who_is_taken_away_loses_the_way_unless_something_else_is_there() {
    let mut found = lake(&[(DANA, 5), (KIM, 5)], &[(DANA, 1), (KIM, 1)]);
    let nobody = with(&found, &[]);
    let both = [DANA, KIM];
    let expected =
        [(LAKE.into(), rights(&[], &both, true)), (HOME.into(), rights(&[], &both, false))];
    assert_eq!(work(&found, &nobody), expected);
    found.mine = vec![
        Mine { path: LAKE.into(), with: vec![1001, 1002] },
        Mine { path: "/users/alex/Music".into(), with: vec![1002] },
    ];
    let expected =
        [(LAKE.into(), rights(&[], &both, true)), (HOME.into(), rights(&[], &[DANA], false))];
    assert_eq!(work(&found, &nobody), expected);
    // What they may do with the home by its own list is not for this sheet.
    let found = lake(&[(DANA, 5)], &[(DANA, 5)]);
    assert_eq!(work(&found, &with(&found, &[])), [(LAKE.into(), rights(&[], &[DANA], true))]);
}

#[test]
fn a_group_comes_through_where_each_of_its_people_does() {
    // Dana comes through by the family, which goes.
    let found = lake(&[(DANA, 5), (FAMILY, 5)], &[(FAMILY, 1)]);
    let dana = with(&found, &[(DANA, May::Read)]);
    let expected = [
        (LAKE.into(), rights(&[], &[FAMILY], true)),
        (HOME.into(), rights(&[(DANA, May::Pass)], &[FAMILY], false)),
    ];
    assert_eq!(work(&found, &dana), expected);
    // Whom the list names by themselves is not asked about for the group.
    let found = lake(&[], &[(DANA, 0)]);
    let family = with(&found, &[(FAMILY, May::Read)]);
    assert_eq!(work(&found, &family), [(LAKE.into(), rights(&[(FAMILY, May::Read)], &[], true))]);
}

#[test]
fn a_closed_folder_of_somebody_else_is_said_and_not_changed() {
    let mut found = lake(&[], &[]);
    found.above[2] = folder(HOME, 1002, 0o700, &[(Whom::Person(ALEX), 7)]);
    let wanted = with(&found, &[(DANA, May::Read)]);
    assert_eq!(work(&found, &wanted), [(LAKE.into(), rights(&wanted.people, &[], true))]);
    let (mine, others) = found.closed(&wanted.people);
    assert_eq!((mine.len(), others.len()), (0, 1));
    assert!(!Found { me: 1001, ..found }.is_mine());

    // Nor is who may use it, by one who ends that it is on the network.
    let mut theirs = Found { me: 1002, ..lake(&[(DANA, 5)], &[]) };
    theirs.shares.shares = vec![share("lake", LAKE)];
    let nobody = theirs.with_nobody();
    assert_eq!((theirs.command(&nobody), theirs.work(&nobody)), (Some(end("lake")), None));
}

fn share(name: &str, folder: &str) -> Share {
    Share {
        name: name.into(),
        folder: folder.into(),
        inode: None,
        comment: String::new(),
        read_only: true,
        smb: true,
        nfs: Vec::new(),
        nfs_sec: Vec::new(),
    }
}

fn command(found: &Found, change: impl FnOnce(&mut Wanted)) -> Option<Vec<String>> {
    let mut wanted = found.as_it_is();
    change(&mut wanted);
    found.command(&wanted)
}

#[test]
fn the_network_gets_what_share_is_told() {
    let mut found = lake(&[], &[]);
    let now = found.as_it_is();
    assert_eq!((now.on, &*now.network.name), (false, "At the lake"));
    assert_eq!(command(&found, |_| {}), None);
    let set = command(&found, |wanted| wanted.on = true).unwrap();
    assert_eq!(set, ["set", "--read-only", "--", "At the lake", LAKE]);
    let set = command(&found, |wanted| {
        wanted.on = true;
        wanted.network =
            OnNetwork { name: "-lake".into(), read_only: false, smb: false, nfs: true };
    });
    assert_eq!(set.unwrap(), ["set", "--no-smb", "--nfs", "here", "--", "-lake", LAKE]);

    // Shared already, with more than the sheet knows.
    let nfs = vec!["10.0.0.0/8".to_owned()];
    let comment = "Summer".to_owned();
    let nfs_sec = vec!["krb5p".to_owned()];
    found.shares.shares = vec![Share { comment, nfs, nfs_sec, ..share("lake", LAKE) }];
    assert_eq!(command(&found, |_| {}), None);
    assert_eq!(command(&found, |wanted| wanted.on = false).unwrap(), ["remove", "--", "lake"]);
    let set = command(&found, |wanted| wanted.network.read_only = false).unwrap();
    let expected = [
        "set",
        "--nfs",
        "here",
        "--comment",
        "Summer",
        "--nfs",
        "10.0.0.0/8",
        "--nfs-sec",
        "krb5p",
        "--",
        "lake",
        LAKE,
    ];
    assert_eq!(set, expected);
}

#[test]
fn a_name_on_the_network_is_one_that_windows_takes_and_nobody_has() {
    let mut found = lake(&[], &[]);
    found.shares.shares = vec![share("at the LAKE", "/users/alex/Lakes")];
    assert_eq!(found.as_it_is().network.name, "At the lake 2");
    assert_eq!(found.trouble("At the lake"), Some(BadName::Taken));
    assert_eq!(found.trouble("a:b"), Some(BadName::Unfit));
    assert_eq!(found.trouble("lake"), None);
    found.folder.path = format!("/users/alex/{}", "a".repeat(200));
    assert_eq!(found.as_it_is().network.name.len(), shares::NAME_MAX - 5);
    found.folder.path = "/users/alex/9:41 <PM>".into();
    assert_eq!(found.as_it_is().network.name, "9 41  PM");
}

#[test]
fn a_folder_is_looked_at_with_all_that_it_is_in() {
    let home = Scratch::new();
    home.folder("Pictures/At the lake");
    std::os::unix::fs::symlink(home.path("Pictures"), home.path("link")).unwrap();
    home.write("notes.txt", "");
    let look = |path: &str| {
        let shares = PathBuf::from(home.path("shares.toml"));
        Found::look(&home.path(path), ALEX, &Household::default(), &shares)
    };
    let found = look("link/At the lake").unwrap();
    assert_eq!(found.folder.path, home.path("Pictures/At the lake"));
    assert_eq!(found.above.first().unwrap().path, "/");
    assert_eq!(found.above.last().unwrap().path, home.path("Pictures"));
    assert_eq!(found.shares, Shares::default());
    assert!(look("notes.txt").is_none() && look("gone").is_none());
}

#[test]
fn a_list_has_what_is_shared_with_people_and_what_is_on_the_network() {
    let home = Scratch::new();
    home.folder("Lake");
    home.folder("Projects");
    let (lake, projects) = (home.path("Lake"), home.path("Projects"));
    let shares = PathBuf::from(home.path("shares.toml"));
    let by_me = [&projects, &home.path("gone")];
    let by_me = by_me.map(|path| Mine { path: path.clone(), with: vec![1001] });
    let mut household = Household::default();
    household.shares.by_me = by_me.into();
    assert_eq!(from_here(&household, &shares).len(), 1, "what is gone is not shared");
    let two = Shares { shares: vec![share("lake", &lake), share("work", &projects)] };
    home.write("shares.toml", &two.to_toml());
    let all = from_here(&household, &shares);
    let names = all.iter().map(|one| (&*one.path, one.share.as_ref().map(|share| &*share.name)));
    let expected = [(&*lake, Some("lake")), (&*projects, Some("work"))];
    assert_eq!(names.collect::<Vec<_>>(), expected);
}

#[test]
fn what_is_shared_at_another_network_opens_here_only_if_that_is_wanted() {
    let mut found = lake(&[], &[]);
    let films = Share { smb: false, ..share("films", "/shared/films") };
    found.shares.shares = vec![share("lake", LAKE), share("songs", "/shared/songs"), films];
    let is_shut = |found: &Found| (found.is_shut_here(), found.as_it_is().here);
    assert_eq!(is_shut(&found), (false, true), "nobody can say");
    found.open_here = Some(["lake", "songs"].map(String::from).into());
    assert_eq!(is_shut(&found), (false, true));
    assert!(found.open_with_it(&found.as_it_is()).is_empty());

    found.open_here = Some(BTreeSet::new());
    assert_eq!(is_shut(&found), (true, false));
    assert_eq!(command(&found, |_| {}), None);
    assert!(found.open_with_it(&found.as_it_is()).is_empty());
    let here = Wanted { here: true, ..found.as_it_is() };
    assert_eq!(found.command(&here).unwrap(), ["set", "--read-only", "--", "lake", LAKE]);
    assert_eq!(found.open_with_it(&here), [&found.shares.shares[1]]);
    // One that is new opens what was shared at the other network too.
    let new = Found { folder: folder("/users/alex/New", ALEX, 0o755, &[]), ..found.clone() };
    assert_eq!(new.open_with_it(&new.as_it_is()).len(), 0);
    let wanted = Wanted { on: true, ..new.as_it_is() };
    assert_eq!(new.open_with_it(&wanted), [&found.shares.shares[0], &found.shares.shares[1]]);
}

#[test]
fn an_end_takes_the_folder_from_everybody_at_once() {
    let mut found = lake(&[(DANA, 5)], &[(DANA, 1)]);
    found.shares.shares = vec![share("lake", LAKE)];
    let nobody = found.with_nobody();
    assert_eq!(found.command(&nobody), Some(end("lake")));
    let expected =
        [(LAKE.into(), rights(&[], &[DANA], true)), (HOME.into(), rights(&[], &[DANA], false))];
    assert_eq!(work(&found, &nobody), expected);
}

#[test]
fn another_folder_with_the_name_of_a_shared_one_is_not_shared() {
    let mut found = lake(&[], &[]);
    let noted = |inode| Share { inode: Some(inode), ..share("lake", LAKE) };
    found.shares.shares = vec![noted(found.folder.seen.ino)];
    assert!(found.share().is_some());
    found.shares.shares = vec![noted(found.folder.seen.ino + 1)];
    assert_eq!((found.share(), found.as_it_is().on), (None, false));
}

#[test]
fn what_is_renamed_or_moved_ends_the_shares_in_it() {
    let scratch = Scratch::new();
    let all = [share("lake", LAKE), share("pictures", PICTURES), share("music", "/shared/Music")];
    let all = Shares { shares: all.to_vec() };
    scratch.write("shares.toml", &all.to_toml());
    let file = PathBuf::from(scratch.path("shares.toml"));
    let ends = |paths: &[&str]| -> Vec<String> {
        ends_with(paths, &file).into_iter().map(|share| share.name).collect()
    };
    assert_eq!(ends(&[LAKE]), ["lake"]);
    assert_eq!(ends(&[PICTURES]), ["lake", "pictures"]);
    assert_eq!(ends(&[HOME, "/shared"]).len(), 3);
    // A name that only begins alike is another one.
    assert!(ends(&["/shared/Mus", "/shared/Music/new"]).is_empty());
    let none = scratch.path("none.toml");
    assert!(ends_with(&[LAKE], Path::new(&none)).is_empty());
}
