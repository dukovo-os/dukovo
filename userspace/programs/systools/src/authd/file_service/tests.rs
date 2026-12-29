// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::RefCell;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use accounts::EVERYONE_GROUP;
use accounts::request::{FILE_WORK_FILES, FILE_WORK_LINES, FILE_WORK_MAX, FileWork};
use accounts::screens::ScreenEvent;
use acl::{Acl, Entry, Tag};
use file_job::files::Kind;
use file_job::start::{self, Asked};
use file_job::system::System;
use file_work::allow::{Doing, ITEMS_MAX, Refused, Running};
use file_work::archive::Unpack;
use file_work::places::Keeper;
use file_work::plan::{
    self, Act, Item, May, Moment, Plan, Rights, Seen, Step, VERSION, Whom, Word,
};
use file_work::said::{Report, Why};
use radix_abi::process::LoginKind;

use super::super::Peer;
use super::check::{self, Person};
use super::words::{Names, Thing, words};
use super::{Docd, FileServices, SOON, Service, Telling, sessions_among};
use crate::proc::Process;

const HOME: &str = "/users/ana";
const FONTS: &str = "/system/settings/fonts";

fn ana() -> Person {
    Person {
        uid: 1000,
        groups: vec![1000, 50],
        home: HOME.into(),
        homes: vec!["/users/ben".into()],
    }
}

fn names() -> Names {
    Names {
        home: HOME.into(),
        homes: vec![("/users/ben".into(), "ben".into())],
        people: [(1000, "ana".into()), (1001, "ben".into())].into(),
        groups: [(50, "editors".into())].into(),
    }
}

fn plan(act: Act) -> Plan {
    Plan::new(act, plan::Person { uid: 7, home: "/users/mallory".into() })
}

fn asked(act: Act, items: Vec<Item>) -> Asked {
    Asked { plan: plan(act), items, steps: Vec::new() }
}

fn undo(steps: Vec<Step>) -> Asked {
    Asked { plan: plan(Act::Undo), items: Vec::new(), steps }
}

fn written(plan: &Plan, words: &[Word]) -> Vec<u8> {
    let mut to = Vec::new();
    file_work::lines::write(&mut to, plan).unwrap();
    for word in words {
        file_work::lines::write(&mut to, word).unwrap();
    }
    to
}

const SEEN: Seen =
    Seen { dev: 1, ino: 2, folder: false, size: 3, modified: Moment(4, 5), changed: Moment(6, 7) };

// The words.

fn thing(act: &Act, path: &str, to: Option<&str>) -> Thing {
    Thing {
        act: Rc::new(act.clone()),
        path: path.into(),
        to: to.map(Into::into),
        kind: Some(Kind::File),
        size: 3000,
        closed: false,
        taken: false,
        group: None,
    }
}

/// The words for a new job that is about `things`.
fn words_of(things: &[Thing]) -> FileWork {
    words(things, &plan((*things[0].act).clone()), &names()).unwrap()
}

#[test]
fn the_prompt_says_what_goes_from_where_to_where() {
    let copied = |name: &str, size| {
        let (from, to) = (format!("{HOME}/downloads/{name}"), format!("{FONTS}/{name}"));
        Thing { size, ..thing(&Act::Copy, &from, Some(&to)) }
    };
    let both = [copied("fonts.conf", 3000), copied("local.conf", 1000)];
    assert_eq!(
        words_of(&both),
        FileWork {
            heading: "Copy 2 files into the system's settings?".into(),
            files: vec!["fonts.conf, 3 KB".into(), "local.conf, 1 KB".into()],
            places: vec!["from Downloads to /system/settings/fonts".into()],
            warnings: vec!["This changes how Dukovo works for everyone here.".into()],
        }
    );
    let heading = |thing: Thing| words_of(&[thing]).heading;
    let shared = "/shared/plans/a";
    for (act, to, says) in [
        (Act::Copy, Some("/users/ben/a"), "Copy “a” into ben's home?"),
        (Act::Copy, Some("/users/ben/music/a"), "Copy “a” into ben's folder “music”?"),
        (Act::Move, Some("/users/ana/a"), "Move “a” into your home?"),
        (Act::Move, Some("/users/ana/x/a"), "Move “a” into your folder “x”?"),
        (Act::Rename, Some("/shared/plans/b"), "Rename “a” to “b”?"),
        (Act::Link, Some("/shared/a"), "Make a link to “a” in the folder “shared”?"),
        (Act::Trash, None, "Move “a” to the Trash?"),
        (Act::PutBack, Some("/shared/a"), "Take “a” out of the Trash?"),
        (Act::Delete, None, "Delete “a” for good?"),
        (Act::Rights(Rights::default()), None, "Change who may use “a”?"),
        (Act::Point("/etc/b".into()), None, "Have the link “a” lead to “/etc/b”?"),
        (Act::Look, None, "Look into “a” as administrator?"),
    ] {
        assert_eq!(heading(thing(&act, shared, to)), says);
    }
    assert_eq!(
        heading(thing(&Act::MakeFolder, "", Some("/shared/new"))),
        "Make the folder “new” in the folder “shared”?"
    );
    assert_eq!(
        heading(thing(&Act::MakeFile, "/shared/letter", Some("/shared/plans/b"))),
        "Make the file “b” in the folder “plans”?"
    );
}

#[test]
fn what_matters_most_is_listed_first_and_the_rest_is_counted() {
    let mut things: Vec<Thing> = (0..20)
        .map(|n| thing(&Act::Move, &format!("/shared/{n}"), Some(&format!("/shared/x/{n}"))))
        .collect();
    things.push(thing(&Act::Move, "/shared/good", Some("/shared/x/bad")));
    things
        .push(Thing { closed: true, ..thing(&Act::Move, "/shared/k/key", Some("/shared/x/key")) });
    things.push(thing(&Act::Move, "/system/settings/hosts", Some("/shared/x/hosts")));
    let said = words_of(&things);
    assert_eq!(
        said.files,
        ["hosts, 3 KB", "key, 3 KB", "good as bad, 3 KB", "and 20 more"].map(str::to_owned)
    );
    assert_eq!(said.places, ["from /system/settings and 2 more folders to /shared/x"]);
    assert_eq!(
        said.warnings,
        [
            "This changes how Dukovo works for everyone here.",
            "Some of this is closed to you, and may be open to others where it goes.",
        ]
    );
    assert_eq!(said.heading, "Move 23 files into the folder “x”?");
}

#[test]
fn a_name_does_not_say_more_than_a_name_in_a_line() {
    let line =
        |act: &Act, path: &str, to: Option<&str>| words_of(&[thing(act, path, to)]).files.remove(0);
    for (name, listed) in [
        ("notes.txt", "notes.txt, 3 KB"),
        ("Old laptop", "Old laptop, 3 KB"),
        ("a, 1 KB", "“a, 1 KB”, 3 KB"),
        ("a as b", "“a as b”, 3 KB"),
        ("a to b", "“a to b”, 3 KB"),
        ("a ", "“a ”, 3 KB"),
    ] {
        assert_eq!(line(&Act::Delete, &format!("/shared/{name}"), None), listed);
    }
    let renamed = line(&Act::Rename, "/shared/a", Some("/shared/b, 3 KB"));
    assert_eq!(renamed, "a to “b, 3 KB”, 3 KB");
    // A new file with what another one holds says so.
    let made = Thing {
        kind: Some(Kind::File),
        ..thing(&Act::MakeFile, "/users/dana/key", Some("/shared/new.txt"))
    };
    assert_eq!(words_of(&[made]).files, ["new.txt, a copy of key, 3 KB"]);
}

#[test]
fn what_nobody_looked_into_is_said_to_be_unknown() {
    let folder = |name: &str| Thing {
        kind: Some(Kind::Folder),
        ..thing(&Act::Copy, &format!("/shared/{name}"), Some(&format!("/users/ben/{name}")))
    };
    let file = || thing(&Act::Copy, "/shared/f", Some("/users/ben/f"));
    let end = "may be closed to you, and open to others where it goes.";
    let warned = |things: &[Thing]| words_of(things).warnings;
    assert_eq!(warned(&[folder("a")]), [format!("What is in it {end}")]);
    assert_eq!(warned(&[folder("a"), file()]), [format!("What is in the folder {end}")]);
    assert_eq!(warned(&[folder("a"), folder("b")]), [format!("What is in the folders {end}")]);
    assert_eq!(warned(&[file()]), [""; 0]);
    let deleted = Thing { act: Rc::new(Act::Delete), to: None, ..folder("a") };
    assert_eq!(warned(&[deleted]), ["Nobody can bring it back."]);
}

#[test]
fn a_link_among_the_settings_is_said_to_leave_them_open() {
    let to = "/system/settings/app.toml";
    let link =
        |act: &Act, path: &str| Thing { kind: Some(Kind::Link), ..thing(act, path, Some(to)) };
    let leads = "It is a link: whoever can change what it leads to changes the settings.";
    let says = |things: &[Thing]| words_of(things).warnings.iter().any(|line| line == leads);
    assert!(says(&[link(&Act::Copy, "/users/dana/app.toml")]));
    assert!(says(&[link(&Act::Move, "/users/dana/app.toml")]));
    assert!(says(&[thing(&Act::Link, "/users/dana/app.toml", Some(to))]));
    assert!(!says(&[thing(&Act::Copy, "/users/dana/app.toml", Some(to))]));
    assert!(!says(&[link(&Act::Rename, "/system/settings/old.toml")]));
    let two = [link(&Act::Copy, "/users/dana/a"), thing(&Act::Copy, "/users/dana/b", Some(to))];
    let some =
        "Some of these are links: whoever can change what they lead to changes the settings.";
    assert!(words_of(&two).warnings.iter().any(|line| line == some));
}

#[test]
fn a_job_that_goes_on_is_told_as_such_without_what_is_done() {
    let moved =
        |name: &str| thing(&Act::Move, &format!("{HOME}/{name}"), Some(&format!("/shared/{name}")));
    let gone = Thing { kind: None, taken: true, ..moved("gone") };
    let things = [gone, Thing { taken: true, ..moved("a") }, moved("b")];
    let mut on = plan(Act::Move);
    on.going_on = true;
    let said = words(&things, &on, &names()).unwrap();
    assert!(said.heading.starts_with("Move 2 files "), "{said:?}");
    assert_eq!(said.files.len(), 2);
    assert_eq!(said.places[1], "to finish what was cut off before");
    let same = "One name is in use there. What has it stays if it is the same, and otherwise may \
                be replaced.";
    assert_eq!(said.warnings, [same]);
    // When all of it went, that is still what is asked about.
    let said = words(&things[..1], &on, &names()).unwrap();
    assert_eq!(said.files, ["gone, not there"]);
    let mut on = plan(Act::Undo);
    on.going_on = true;
    let said = words(&things, &on, &names()).unwrap();
    assert_eq!(said.places[1], "to finish an undo that was cut off");
    assert!(said.warnings.is_empty(), "{said:?}");
}

#[test]
fn no_name_passes_for_the_words_around_it() {
    let tricks = [
        "a” into your home? “b",
        "a\nThis is safe.",
        "a\u{202e}txt.exe",
        "a\u{200b}b",
        "\t!Nothing to think about",
    ];
    for name in tricks {
        let to = format!("/shared/x to {}/b", name.replace('/', "_"));
        let said = words_of(&[thing(&Act::Copy, &format!("/shared/{name}"), Some(&to))]);
        assert_eq!(said.heading.matches(['“', '”']).count(), 4, "{said:?}");
        let text = format!("{said:?}");
        assert!(!text.contains(['\u{202e}', '\u{200b}']), "{text}");
        assert!(said.places[0].starts_with("from /shared to “/shared/x to "), "{said:?}");
        let all = [&[said.heading.clone()][..], &said.files, &said.places].concat();
        assert!(all.iter().all(|line| !line.contains(char::is_control)), "{all:?}");
        assert_eq!(FileWork::decode(&said.encode()), Some(said));
    }
    let long = format!("/shared/{}.conf", "n".repeat(200));
    let said = words_of(&[thing(&Act::Delete, &long, None)]);
    assert!(said.heading.chars().count() < 60 && said.heading.ends_with("n.conf” for good?"));
}

#[test]
fn a_change_of_rights_says_who_gets_what() {
    let change = |rights: Rights| words_of(&[thing(&Act::Rights(rights), "/shared/a", None)]);
    let everyone = change(Rights {
        may: vec![(Whom::Person(1001), May::Read), (Whom::Others, May::Change)],
        out: vec![Whom::People(50)],
        ..Rights::default()
    });
    assert_eq!(
        everyone.places,
        [
            "in /shared",
            "Everyone else may change it. ben may open it. The group editors is no longer named.",
        ]
    );
    assert_eq!(everyone.warnings, ["Everyone here may change it from then on."]);
    let mode = change(Rights { owner: Some(1001), mode: Some(0o640), ..Rights::default() });
    assert_eq!(
        mode.places[1],
        "It belongs to ben. Its owner may change it. Its group may open it. Everyone else may \
         not open it."
    );
    assert_eq!(mode.warnings, Vec::<String>::new());
    // With many, those who may do the most are told first, and none is left
    // out.
    let many = |count: u32| {
        let mut may: Vec<_> = (0..count).map(|n| (Whom::Person(2000 + n), May::Read)).collect();
        may.push((Whom::Person(1001), May::Change));
        Rights { may, ..Rights::default() }
    };
    let said = change(many(10)).places[1..].join(" ");
    assert!(said.starts_with("ben may change it. number 2000, number 2001, "), "{said}");
    assert!((0..10).all(|n| said.contains(&format!("number {}", 2000 + n))), "{said}");
    let of = [thing(&Act::Rights(many(32)), "/shared/a", None)];
    let refused = words(&of, &plan((*of[0].act).clone()), &names());
    assert!(matches!(refused, Err(Refused::Unclear(_))), "{refused:?}");
}

#[test]
fn what_is_closed_is_listed_first_and_said_whatever_is_done_with_it() {
    let rights = Rights { may: vec![(Whom::Person(1000), May::Read)], ..Rights::default() };
    for act in [Act::Delete, Act::Rights(rights), Act::Point("/shared/x".into())] {
        let own = (0..40).map(|n| thing(&act, &format!("{HOME}/{n}"), None));
        let closed = Thing { closed: true, ..thing(&act, "/users/ben/work", None) };
        let mut things: Vec<Thing> = own.collect();
        things.push(closed.clone());
        let said = words_of(&things);
        assert_eq!((&*said.files[0], &*said.files[3]), ("work, 3 KB", "and 38 more"));
        assert!(said.places[0].starts_with("in /users/ben and "), "{said:?}");
        assert!(said.warnings.contains(&"Some of this is closed to you.".to_owned()), "{said:?}");
        let said = words_of(&[closed]);
        assert!(said.warnings.contains(&"This is closed to you.".to_owned()), "{said:?}");
    }
}

#[test]
fn a_look_says_that_the_folders_inside_are_seen_too() {
    let look =
        Thing { kind: Some(Kind::Folder), closed: true, ..thing(&Act::Look, "/users", None) };
    let said = words_of(&[look]);
    assert_eq!(
        said.places,
        ["in /", "for 5 minutes, and only names, sizes and dates, in it and the folders inside"]
    );
    assert!(said.warnings.is_empty(), "{said:?}");
}

#[test]
fn the_group_of_everyone_is_everyone() {
    let everyone = "Everyone here may change it from then on.";
    let says = |rights: Rights, group: u32| {
        let of = Thing { group: Some(group), ..thing(&Act::Rights(rights), "/shared/a", None) };
        words_of(&[of]).warnings.iter().any(|line| line == everyone)
    };
    let may = |whom, may| Rights { may: vec![(whom, may)], ..Rights::default() };
    let mode = |mode| Rights { mode: Some(mode), ..Rights::default() };
    assert!(says(may(Whom::People(EVERYONE_GROUP), May::Change), 50));
    assert!(!says(may(Whom::People(EVERYONE_GROUP), May::Read), 50));
    assert!(!says(may(Whom::People(50), May::Change), 50));
    // The file's own group can be that one, or become it.
    assert!(says(mode(0o660), EVERYONE_GROUP) && !says(mode(0o660), 50));
    assert!(says(may(Whom::Group, May::Change), EVERYONE_GROUP));
    let given = |mode| Rights { group: Some(EVERYONE_GROUP), mode, ..Rights::default() };
    assert!(says(given(Some(0o664)), 50) && !says(given(Some(0o644)), 50));
    // Whoever gives a file to that group leaves it as open to it as it was.
    assert!(says(given(None), 50));
}

#[test]
fn every_right_that_is_given_is_said() {
    let line = |rights: Rights, kind: Kind| {
        let of = Thing { kind: Some(kind), ..thing(&Act::Rights(rights), "/shared/a", None) };
        words_of(&[of]).places[1..].join(" ")
    };
    let mode = |mode| Rights { mode: Some(mode), ..Rights::default() };
    let runs = "It runs as its owner. It runs as its group.";
    assert!(line(mode(0o6755), Kind::File).starts_with(runs));
    let folder = line(mode(0o3775), Kind::Folder);
    assert!(folder.contains("What is made in it gets its group."), "{folder}");
    assert!(folder.contains("In it each takes away only their own."), "{folder}");
    for bits in [0o4000, 0o2000, 0o1000] {
        assert_ne!(line(mode(0o755), Kind::File), line(mode(0o755 | bits), Kind::File));
    }
    let closes =
        Rights { may: vec![(Whom::Person(1001), May::Pass)], closes: true, ..Rights::default() };
    assert!(line(closes, Kind::Folder).contains("What is in it is closed to all others."));
}

/// The step of an undo that gives the file at `path` these rights.
fn gives(path: &str, owner: u32, mode: u32, named: &[(Tag, u32, u8)]) -> Step {
    let access = (!named.is_empty()).then(|| {
        let mut list = Acl::from_mode(mode);
        for &(tag, id, perm) in named {
            list.set(Entry { tag, id, perm });
        }
        list.set(Entry { tag: Tag::Mask, id: acl::NO_ID, perm: list.calc_mask() });
        list.to_value()
    });
    let (seen, group, inherited) = (SEEN, owner, None);
    Step::Rights { path: path.into(), seen, owner, group, mode, access, inherited }
}

/// The words of an undo of `steps`, or why there is none.
fn undone(steps: Vec<Step>) -> Result<FileWork, Refused> {
    let mut asked = undo(steps);
    check::is_fit(&asked, &ana())?;
    let things = check::fill(&System, &mut asked, &ana(), soon());
    words(&things, &asked.plan, &names())
}

#[test]
fn an_undo_says_whom_each_of_its_files_is_given_to() {
    let one = |name: &str, mode| gives(&format!("{FONTS}/{name}"), 1000, mode, &[]);
    let said = undone(vec![one("a", 0o600), one("b", 0o644)]).unwrap();
    let rights = said.places.last().unwrap();
    assert_eq!(rights, "They belong to ana. Everyone else may open 1 of them.");
    assert!(!format!("{said:?}").contains("that it had"), "{said:?}");
    // What is given of the system's own is said before the rest.
    let named = [(Tag::User, 1001, 6), (Tag::Group, 50, 4)];
    let steps = vec![
        gives("/shared/a", 1000, 0o644, &[]),
        gives("/shared/b", 1000, 0o640, &named),
        gives(&format!("{FONTS}/c"), 1001, 0o666, &[]),
    ];
    let said = undone(steps).unwrap();
    assert_eq!(
        said.places[2..].join(" "),
        "1 of them belongs to ben. Everyone else may change 1 of them. 2 of them belong to ana. \
         ben may change 1 of them. Everyone else may open 1 of them. The group editors and the \
         group number 1000 may open 1 of them."
    );
    assert!(
        said.warnings.contains(&"Everyone here may change 1 of them from then on.".to_owned()),
        "{said:?}"
    );
}

#[test]
fn an_undo_that_gives_more_than_a_prompt_can_say_is_refused() {
    let some = |count: u32| {
        (0..count).map(|n| gives(&format!("/shared/{n}"), 2000 + n, 0o600, &[])).collect()
    };
    let said = undone(some(6)).unwrap();
    for n in 0..6 {
        let owner = format!("belongs to number {}.", 2000 + n);
        assert!(said.places.iter().any(|line| line.contains(&owner)), "{owner} {said:?}");
    }
    assert!(said.places.len() <= FILE_WORK_LINES);
    assert!(said.places.iter().all(|line| line.chars().count() <= FILE_WORK_MAX));
    assert!(matches!(undone(some(30)), Err(Refused::Unclear(_))));
}

#[test]
fn an_undo_of_links_says_where_each_leads() {
    let leads = |name: &str, to: &str| {
        let (path, to) = (format!("{FONTS}/{name}"), to.into());
        Step::Pointed { path, to, seen: SEEN }
    };
    let said = undone(vec![leads("a", "/shared/x"), leads("b", "/shared/y")]).unwrap();
    assert!(said.files[0].ends_with("leads to “/shared/x”"), "{said:?}");
    assert!(said.files[1].ends_with("leads to “/shared/y”"), "{said:?}");
}

#[test]
fn only_what_is_in_a_trash_comes_out_of_it() {
    let back = |path: &str| {
        check::is_fit(&asked(Act::PutBack, vec![Item::going(path, "/shared/a")]), &ana())
    };
    let step = |at: &str| {
        let (from, at) = ("/shared/a".into(), at.into());
        check::is_fit(&undo(vec![Step::Trashed { from, at, seen: SEEN }]), &ana())
    };
    for good in [
        "/users/ana/.local/share/Trash/files/a",
        "/users/ben/.local/share/Trash/files/a/b",
        "/volumes/STICK/.Trash-1000/files/a",
        "/shared/.Trash-1001/files/a",
    ] {
        assert_eq!((back(good), step(good)), (Ok(()), Ok(())), "{good}");
    }
    for bad in [
        "/users/ben/work",
        "/users/ben/.local/share/Trash/files",
        "/users/ben/.local/share/Trash/info/a",
        "/volumes/STICK/.Trash-1000/files",
        "/volumes/STICK/.Trash-x/files/a",
        "/volumes/STICK/Trash-1000/files/a",
        "/system/settings/hosts",
    ] {
        assert!(matches!(back(bad), Err(Refused::Unclear(_))), "{bad}");
        assert!(matches!(step(bad), Err(Refused::Unclear(_))), "{bad}");
    }
}

#[test]
fn what_comes_out_of_a_trash_says_whose() {
    let from = |path: &str| {
        let to = format!("{HOME}/a");
        words_of(&[thing(&Act::PutBack, path, Some(&to))]).places.remove(0)
    };
    for (path, says) in [
        ("/users/ana/.local/share/Trash/files/a", "from your Trash to your home"),
        ("/users/ben/.local/share/Trash/files/a", "from ben's Trash to your home"),
        ("/volumes/S/.Trash-1000/files/a", "from /volumes/S/.Trash-1000/files to your home"),
    ] {
        assert_eq!(from(path), says);
    }
}

/// The next of a row of numbers that is the same in each run.
fn next(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 16) as usize
}

#[test]
fn four_hundred_plans_each_get_whole_and_honest_words() {
    let folders =
        [HOME, "/users/ana/downloads", "/users/ben/music", "/shared", FONTS, "/volumes/a/b"];
    let mut seed = 0x5eed_u64;
    for round in 0..400 {
        let mut pick = |of: usize| next(&mut seed) % of;
        let act = [
            Act::Copy,
            Act::Move,
            Act::Rename,
            Act::Link,
            Act::Trash,
            Act::PutBack,
            Act::Delete,
            Act::MakeFolder,
            Act::MakeFile,
            Act::Rights(Rights { may: vec![(Whom::Others, May::Change)], ..Rights::default() }),
            Act::Point("/elsewhere".into()),
        ][pick(11)]
        .clone();
        let count = [1, 2, 3, 4, 5, 90][pick(6)];
        let into = folders[pick(folders.len())];
        let things: Vec<Thing> = (0..count)
            .map(|n| {
                let from = folders[pick(folders.len())];
                let made = matches!(act, Act::MakeFolder | Act::MakeFile);
                let stays =
                    matches!(act, Act::Trash | Act::Delete | Act::Rights(_) | Act::Point(_));
                let folder = if act == Act::Rename { from } else { into };
                let path = if made { String::new() } else { format!("{from}/n{n}") };
                let to = (!stays).then(|| format!("{folder}/{}{n}", ["n", "m"][pick(2)]));
                let kind = [Some(Kind::File), Some(Kind::Folder), Some(Kind::Link), None][pick(4)];
                Thing {
                    kind,
                    size: 1 << pick(50),
                    closed: pick(8) == 0,
                    taken: pick(8) == 0,
                    ..thing(&act, &path, to.as_deref())
                }
            })
            .collect();
        let said = words_of(&things);
        let why = format!("round {round}: {things:?}\n{said:?}");
        assert!(said.heading.ends_with('?'), "{why}");
        assert!(count == 1 || said.heading.contains(&format!(" {count} ")), "{why}");
        let named = said.files.iter().filter(|line| !line.starts_with("and ")).count();
        let more =
            said.files.last().and_then(|line| line.strip_prefix("and ")?.strip_suffix(" more"));
        assert_eq!(named + more.map_or(0, |more| more.parse().unwrap()), count, "{why}");
        assert!(said.files.len() <= FILE_WORK_FILES, "{why}");
        assert!(said.places.len().max(said.warnings.len()) <= FILE_WORK_LINES, "{why}");
        let lines =
            [&[said.heading.clone()][..], &said.files, &said.places, &said.warnings].concat();
        assert!(lines.iter().all(|line| line.chars().count() <= FILE_WORK_MAX), "{why}");
        // What is the system's, and what is closed, is never passed over.
        let touches = things.iter().any(|thing| {
            let stays = matches!(act, Act::Copy | Act::Link);
            thing.to.as_deref().is_some_and(|to| to.starts_with(FONTS))
                || !stays && thing.path.starts_with(FONTS)
        });
        let warned = |words: &str| said.warnings.iter().any(|line| line.contains(words));
        assert_eq!(warned("how Dukovo works"), touches, "{why}");
        let goes = matches!(act, Act::Copy | Act::Move | Act::Trash | Act::PutBack | Act::MakeFile);
        let closed = things.iter().any(|t| t.closed);
        assert_eq!(warned("is closed to you"), closed, "{why}");
        assert_eq!(warned("may be open to others"), goes && closed, "{why}");
        let folder = things.iter().any(|t| t.kind == Some(Kind::Folder));
        let opens = goes && act != Act::MakeFile && folder;
        assert_eq!(warned("may be closed to you"), opens && !closed, "{why}");
        assert_eq!(warned("in use there"), things.iter().any(|t| t.taken), "{why}");
        assert_eq!(warned("bring"), act == Act::Delete, "{why}");
        assert_eq!(warned("Everyone here"), matches!(act, Act::Rights(_)), "{why}");
        assert_eq!(FileWork::decode(&said.encode()).as_ref(), Some(&said), "{why}");
    }
}

// The plan.

#[test]
fn a_plan_is_read_to_its_end_within_its_limits() {
    let items = |count: usize| Word::Items(vec![Item::new("/a"); count]);
    let read = |words: &[Word]| check::read(Cursor::new(written(&plan(Act::Delete), words)));
    let whole = read(&[items(2), items(3), Word::Begin, Word::Stop]).unwrap();
    assert_eq!(whole.items.len(), 5);
    assert!(read(&[items(ITEMS_MAX), Word::Begin]).is_ok());
    assert_eq!(read(&[items(ITEMS_MAX), items(1), Word::Begin]), Err(Refused::TooLong));
    for bad in [vec![], vec![items(1)], vec![Word::Go, Word::Begin]] {
        assert!(matches!(read(&bad), Err(Refused::Unclear(_))), "{bad:?}");
    }
    // A plan of a few items that never ends.
    let long = Item::new(format!("/{}", "a".repeat(200_000)));
    let endless = vec![Word::Items(vec![long]); 100];
    assert_eq!(read(&endless), Err(Refused::TooLong));
    assert!(matches!(check::read(&b"nonsense\n"[..]), Err(Refused::Unclear(_))));
}

#[test]
fn a_plan_says_all_that_its_act_needs_and_nothing_more() {
    let fit = |asked: &Asked| check::is_fit(asked, &ana());
    let one = |act: Act, item: Item| asked(act, vec![item]);
    let made = || Item::going("", "/shared/new");
    let mut on = one(Act::Move, Item::going("/shared/a", "/shared/b/a"));
    on.plan.going_on = true;
    for good in [
        on,
        one(Act::Copy, Item::going("/shared/a", "/shared/b/a")),
        one(Act::Rename, Item::going("/shared/a", "/shared/b")),
        one(Act::MakeFolder, made()),
        one(Act::MakeFile, made()),
        one(Act::MakeFile, Item::going("/shared/a", "/shared/b")),
        one(Act::Look, Item::new("/")),
        one(Act::Delete, Item::new("/system/settings/fonts")),
        undo(vec![Step::New { path: "/shared/a".into(), seen: SEEN }]),
    ] {
        assert_eq!(fit(&good), Ok(()), "{good:?}");
    }
    let many = vec![(Whom::Others, May::Read); 40];
    let mut other = one(Act::Delete, Item::new("/shared/a"));
    other.plan.version = VERSION + 1;
    let mut clearing = one(Act::Delete, Item::new("/shared/a"));
    clearing.plan.clearing = true;
    let mut noted = one(Act::Copy, Item::going("/shared/a", "/shared/b/a"));
    noted.plan.ledger = Some("/shared/ledger".into());
    let mut both = undo(vec![Step::New { path: "/shared/a".into(), seen: SEEN }]);
    both.items.push(Item::new("/shared/a"));
    for bad in [
        other,
        clearing,
        noted,
        both,
        undo(Vec::new()),
        asked(Act::Delete, Vec::new()),
        asked(Act::Look, vec![Item::new("/shared"), Item::new("/root")]),
        one(Act::Empty, Item::new("/volumes/a")),
        one(Act::Unpack(Unpack::default()), Item::going("/shared/a.zip", "/shared/a")),
        one(Act::Copy, Item::new("/shared/a")),
        one(Act::PutBack, Item::new("/shared/.Trash-1000/files/a")),
        one(Act::Delete, Item::going("/shared/a", "/shared/b")),
        one(Act::Rename, Item::going("/shared/a", "/shared/b/a")),
        one(Act::MakeFolder, Item::going("/shared/a", "/shared/b")),
        one(Act::Copy, Item::going("", "/shared/b")),
        one(Act::Delete, Item::new("/")),
        one(Act::Delete, Item::new("/shared/../system/commands")),
        one(Act::Copy, Item::going("/shared/a", "/shared/./b")),
        one(Act::Copy, Item::going("/shared/a", "shared/b")),
        one(Act::Copy, Item::going("/shared/a\0b", "/shared/b")),
        one(Act::Copy, Item::going("/shared/a", format!("/shared/{}", "b".repeat(256)))),
        one(Act::Delete, Item::new("/abc".repeat(1025))),
        one(Act::Rights(Rights { may: many, ..Rights::default() }), Item::new("/shared/a")),
        one(Act::Point(String::new()), Item::new("/shared/a")),
        one(Act::Point("/b".into()), Item::going("/shared/a", "/shared/b")),
        one(
            Act::Rights(Rights { mode: Some(0o17777), ..Rights::default() }),
            Item::new("/shared/a"),
        ),
    ] {
        assert!(matches!(fit(&bad), Err(Refused::Unclear(_))), "{bad:?}");
    }
}

#[test]
fn an_administrator_is_asked_about_one_change_of_a_share() {
    let to =
        |may, inside| Rights { may: vec![(Whom::Person(1001), may)], inside, ..Rights::default() };
    let lake = format!("{HOME}/lake");
    let each = [(HOME.into(), to(May::Pass, false)), (lake.clone(), to(May::Read, true))];
    let share = |items: &[&str]| {
        asked(Act::Share(each.clone().into()), items.iter().copied().map(Item::new).collect())
    };
    let (one, two) = (format!("{lake}/a"), format!("{lake}/far/b"));
    let mut inside = share(&[&one, &two]);
    assert_eq!(check::is_fit(&inside, &ana()), Ok(()));
    // The prompt says what these get, as for any change of rights.
    let things = check::fill(&System, &mut inside, &ana(), soon());
    assert!(things.iter().all(|thing| *thing.act == Act::Rights(to(May::Read, true))));
    for other in [share(&[&one, HOME]), share(&["/users/ben"])] {
        assert!(matches!(check::is_fit(&other, &ana()), Err(Refused::Unclear(_))), "{other:?}");
    }
}

#[test]
fn nobody_gets_the_systems_places_or_an_apps_touched() {
    let kept = |asked: Asked| match check::is_fit(&asked, &ana()) {
        Err(Refused::Kept { path, keeper }) => (path, keeper),
        other => panic!("{asked:?}: {other:?}"),
    };
    let step = |step: Step| undo(vec![Step::New { path: "/shared/a".into(), seen: SEEN }, step]);
    let to = |act: Act, path: &str| asked(act, vec![Item::going("/shared/a", path)]);
    let at = |act: Act, path: &str| asked(act, vec![Item::new(path)]);
    for (plan, path, keeper) in [
        (at(Act::Delete, "/system/commands/ls"), "/system/commands/ls", Keeper::System),
        (at(Act::Trash, "/system/settings"), "/system/settings", Keeper::System),
        (at(Act::Delete, "/applications/meander/x"), "/applications/meander/x", Keeper::App),
        (
            at(Act::Delete, "/users/ana/applications/m/x"),
            "/users/ana/applications/m/x",
            Keeper::App,
        ),
        // In another person's home too.
        (
            at(Act::Delete, "/users/ben/applications/m/x"),
            "/users/ben/applications/m/x",
            Keeper::App,
        ),
        (at(Act::Delete, "/users/ben/documents"), "/users/ben/documents", Keeper::HomeFolder),
        (at(Act::Trash, "/users/ben"), "/users/ben", Keeper::System),
        // A drive that is attached.
        (at(Act::Delete, "/volumes/STICK"), "/volumes/STICK", Keeper::System),
        (to(Act::Copy, "/system/commands/ls"), "/system/commands/ls", Keeper::System),
        (to(Act::Link, "/devices/x"), "/devices/x", Keeper::System),
        (to(Act::Copy, "/users/ben/applications/m"), "/users/ben/applications/m", Keeper::App),
        (
            step(Step::Made { path: "/system/commands/ls".into(), seen: SEEN }),
            "/system/commands/ls",
            Keeper::System,
        ),
        (
            step(Step::Moved {
                from: "/applications/m/x".into(),
                to: "/shared/x".into(),
                seen: SEEN,
            }),
            "/applications/m/x",
            Keeper::App,
        ),
        (
            step(Step::Trashed {
                from: "/system/x".into(),
                at: "/volumes/STICK/.Trash-1000/files/x".into(),
                seen: SEEN,
            }),
            "/system/x",
            Keeper::System,
        ),
        (
            step(Step::Gone { path: "/system/services/x".into(), folder: false, mode: 0o755 }),
            "/system/services/x",
            Keeper::System,
        ),
    ] {
        assert_eq!(kept(plan), (path.to_owned(), keeper));
    }
    // A home elsewhere, and the folder it is in.
    let person = Person { homes: vec!["/volumes/BIG/homes/cy".into()], ..ana() };
    let fit = |path: &str| check::is_fit(&at(Act::Delete, path), &person);
    for path in ["/volumes/BIG/homes/cy", "/volumes/BIG/homes"] {
        let refused = Err(Refused::Kept { path: path.into(), keeper: Keeper::Home });
        assert_eq!(fit(path), refused);
    }
    assert_eq!(fit("/volumes/BIG/other"), Ok(()));
}

/// A folder of a test's own, gone after it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        // Where no part of the path is a link.
        let path = std::env::temp_dir().canonicalize().unwrap();
        let path = path.join(format!("authd-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Scratch(path)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }

    fn put(&self, name: &str, text: &str) -> String {
        fs::write(self.0.join(name), text).unwrap();
        self.path(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Later than each change made so far.
fn soon() -> Moment {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    Moment(i64::try_from(now.as_secs()).unwrap() + 1, 0)
}

#[test]
fn authd_says_itself_which_files_a_plan_means() {
    let place = Scratch::new("fill");
    let (a, b) = (place.put("a", "some"), place.put("b", "text"));
    let missing = place.path("missing");
    fs::create_dir(place.0.join("real")).unwrap();
    place.put("real/x", "x");
    std::os::unix::fs::symlink(place.path("real"), place.path("link")).unwrap();
    let forged = |path: &str| Item { seen: Some(SEEN), into: Some((1, 2)), ..Item::new(path) };
    let through = place.path("link/x");
    let mut plan = asked(
        Act::Delete,
        vec![Item::new(&a), forged(&b), Item::new(&missing), Item::new(&through)],
    );
    (plan.plan.going_on, plan.plan.mark) = (true, 77);
    let things = check::fill(&System, &mut plan, &ana(), soon());
    assert_eq!((plan.plan.person.uid, plan.plan.person.home.as_str()), (1000, HOME));
    assert!(plan.plan.as_of.is_some());
    assert_eq!((plan.plan.going_on, plan.plan.mark), (true, 77));
    let seen: Vec<Seen> = plan.items.iter().map(|item| item.seen.unwrap()).collect();
    assert_eq!((seen[0].size, seen[0].dev != 0), (4, true));
    // One that is not as the person saw it, one that is not there and one
    // behind a link match no file.
    assert!(seen[1..].iter().all(|seen| (seen.dev, seen.ino) == (0, 0)), "{seen:?}");
    assert!(plan.items.iter().all(|item| item.into.is_none()));
    assert_eq!(
        things.iter().map(|thing| thing.kind).collect::<Vec<_>>(),
        [Some(Kind::File), Some(Kind::File), None, None]
    );

    let into = |to: &str| Item::going(&a, to);
    let mut plan = asked(
        Act::Copy,
        vec![into(&place.path("real/a")), into(&place.path("link/a")), into(&place.path("real/x"))],
    );
    let things = check::fill(&System, &mut plan, &ana(), soon());
    let real = plan.items[0].into.unwrap();
    assert_ne!(real, (0, 0));
    assert_eq!((plan.items[1].into, plan.items[2].into), (Some((0, 0)), Some(real)));
    assert_eq!(things.iter().map(|thing| thing.taken).collect::<Vec<_>>(), [false, false, true]);

    // A swap of two names replaces nothing.
    let mut plan = asked(Act::Rename, vec![Item::going(&a, &b), Item::going(&b, &a)]);
    let things = check::fill(&System, &mut plan, &ana(), soon());
    assert!(things.iter().all(|thing| !thing.taken));

    let made = |path: &str| Step::Made { path: path.to_owned(), seen: SEEN };
    let gone = Step::Gone { path: missing.clone(), folder: true, mode: 0o6777 };
    let mut plan = undo(vec![made(&a), gone]);
    let things = check::fill(&System, &mut plan, &ana(), soon());
    assert!(matches!(&plan.steps[0], Step::Made { seen, .. } if seen.ino == 0));
    assert!(matches!(plan.steps[1], Step::Gone { mode: 0o755, .. }));
    let said = words(&things, &plan.plan, &names()).unwrap();
    assert_eq!(said.heading, "Undo what was done with 2 items?");
    assert!(said.files.contains(&"missing, is made again, empty".to_owned()), "{said:?}");

    // What a file that was moved on had before is known by its old path.
    let had = |path: &str, seen: Seen| {
        let (owner, group, mode, access, inherited) = (0, 0, 0o600, None, None);
        Step::Rights { path: path.to_owned(), seen, owner, group, mode, access, inherited }
    };
    let (old, at) = (place.path("old"), place.path("real"));
    let moved = Step::Moved { from: old.clone(), to: at, seen: SEEN };
    let mut plan = undo(vec![had(&format!("{old}/x"), SEEN), moved, had(&missing, SEEN)]);
    let things = check::fill(&System, &mut plan, &ana(), soon());
    assert_eq!((things[0].kind, things[2].kind), (Some(Kind::File), None));
    let seen: Vec<_> = plan.steps.iter_mut().map(|step| step.seen_mut().unwrap().ino).collect();
    assert_eq!(seen, [SEEN.ino, 0, 0]);
}

#[test]
fn a_file_that_the_person_cannot_open_is_told() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let place = Scratch::new("closed");
    let mode = |name: &str, mode: u32| {
        fs::set_permissions(place.0.join(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    fs::create_dir(place.0.join("open")).unwrap();
    fs::create_dir(place.0.join("shut")).unwrap();
    for (name, bits) in [("open/a", 0o644), ("open/key", 0o600), ("shut/a", 0o644)] {
        place.put(name, "a");
        mode(name, bits);
    }
    mode("shut", 0o711);
    mode("open", 0o755);
    mode("", 0o755);
    let owner = fs::metadata(&place.0).unwrap().uid();
    // Not the one who runs the test, who owns the files.
    let other = Person { uid: owner + 1, groups: vec![owner + 1], ..ana() };
    let closed = |person: &Person, name: &str| {
        let item = Item::going(place.path(name), place.path("copy"));
        let mut plan = asked(Act::Copy, vec![item]);
        check::fill(&System, &mut plan, person, soon())[0].closed
    };
    assert_eq!(
        ["open/a", "open/key", "shut/a", "shut", "open"].map(|name| closed(&other, name)),
        [false, true, true, true, false]
    );
    let own = Person { uid: owner, ..ana() };
    assert!(!closed(&own, "open/key"));
}

/// The reports of the job that `plan` is once an administrator allowed it.
fn done(plan: &Asked) -> Vec<Report> {
    #[derive(Clone, Default)]
    struct Said(Rc<RefCell<Vec<u8>>>);
    impl Write for Said {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let said = Said::default();
    let mut text = written(&plan.plan, &[Word::Items(plan.items.clone())]);
    file_work::lines::write(&mut text, &Word::Begin).unwrap();
    // Whoever has the job done listens to its end.
    let (words, listens) = std::io::pipe().unwrap();
    let words = Box::new(std::io::BufReader::new(words));
    start::run(&System, Box::new(Cursor::new(text)), Some(words), said.clone()).unwrap();
    drop(listens);
    let said = said.0.borrow();
    said.split_inclusive(|&byte| byte == b'\n')
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect()
}

#[test]
fn a_file_put_in_anothers_place_before_the_yes_is_left_alone() {
    let place = Scratch::new("swap");
    let (stays, swapped) = (place.put("stays", "a"), place.put("swapped", "a"));
    let folder = place.path("folder");
    fs::create_dir(&folder).unwrap();
    let mut plan =
        asked(Act::Delete, [&stays, &swapped, &folder].map(|path| Item::new(path.as_str())).into());
    let things = check::fill(&System, &mut plan, &ana(), soon());
    assert_eq!(things.len(), 3);
    // While the prompt is open, a program of the person's puts another file
    // in the place of one, and another folder in that of the folder.
    place.put("other", "a");
    fs::rename(place.0.join("other"), &swapped).unwrap();
    fs::rename(&folder, place.0.join("away")).unwrap();
    fs::create_dir(&folder).unwrap();
    let reports = done(&plan);
    let left: Vec<_> = reports
        .iter()
        .flat_map(|report| match report {
            Report::Left(left) => left.clone(),
            _ => Vec::new(),
        })
        .map(|left| (left.path, left.why))
        .collect();
    assert_eq!(left, [(swapped.clone(), Why::Changed), (folder.clone(), Why::Changed)]);
    assert!(fs::metadata(&stays).is_err());
    assert!(fs::metadata(&swapped).is_ok() && fs::metadata(&folder).is_ok());
}

// The service.

fn copying(percent: u8) -> Running {
    let percent = Some(percent);
    Running { doing: Doing::Copying, count: 214, left_s: Some(120), percent, more: 0 }
}

#[test]
fn work_is_told_once_a_second_however_often_docd_says_it() {
    let start = Instant::now();
    let mut service = Service::new("ana", None);
    let mut told = 0;
    // 10,000 requests in one second.
    for n in 0..10_000u32 {
        service.running = Some(copying((n % 100) as u8));
        let now = start + Duration::from_micros(u64::from(n) * 100);
        told += u32::from(matches!(service.tell(Some(41), true, now), Telling::Now(_)));
    }
    assert_eq!(told, 1);
    let later = start + Duration::from_millis(1500);
    let work = serde_json::to_string(&copying(99)).unwrap();
    let event = ScreenEvent::Working { number: 41, work: Some(work) };
    assert_eq!(service.tell(Some(41), true, later), Telling::Now(event));
    assert_eq!(service.tell(Some(41), true, later), Telling::Nothing);
    // The end is told at once, as is another session that keeps docd.
    let none = || Telling::Now(ScreenEvent::Working { number: 41, work: None });
    assert_eq!(service.tell(Some(41), false, later), none());
    service.running = None;
    assert_eq!(service.tell(Some(41), true, later), Telling::Nothing);
    service.running = Some(copying(1));
    assert_eq!(service.tell(None, true, later), Telling::Nothing);
}

#[test]
fn a_docd_that_keeps_ending_is_started_less_and_less_often() {
    let place = Scratch::new("rest");
    let socket = place.0.join("files");
    let bind = || {
        let _ = std::fs::remove_file(&socket);
        Some(vec![UnixListener::bind(&socket).unwrap()])
    };
    let mut service = Service::new("ana", bind());
    let mut now = Instant::now();
    assert!(service.waits(now));
    for rest in [1, 2, 4, 8, 16, 30, 30] {
        let mut client = UnixStream::connect(&socket).unwrap();
        service.docd = Some(Docd::new(412, true, now));
        assert!(!service.waits(now));
        service.ended(Duration::from_millis(5), now);
        // Whoever waited hears that nobody comes, and so does who asks now.
        assert_eq!(client.read(&mut [0; 1]).unwrap_or(0), 0);
        assert!(UnixStream::connect(&socket).is_err());
        assert!(!service.waits(now + Duration::from_secs(rest) - Duration::from_millis(1)));
        now += Duration::from_secs(rest);
        assert!(service.waits(now));
        service.listeners = bind();
    }
    // One that worked for a while, then was killed, is started at the next
    // connection, which stays.
    let _client = UnixStream::connect(&socket).unwrap();
    service.docd = Some(Docd::new(413, true, now));
    service.running = Some(copying(5));
    service.ended(SOON, now);
    assert!(service.waits(now) && service.running.is_none());
    assert!(service.listeners.as_ref().unwrap()[0].accept().is_ok());
}

#[test]
fn nobody_is_heard_as_docd_but_the_process_that_authd_started() {
    let now = Instant::now();
    let mut services = FileServices::default();
    for (uid, name, docd) in
        [(1000, "ana", Some(412)), (1001, "ben", Some(413)), (1002, "cy", None)]
    {
        let mut service = Service::new(name, None);
        service.docd = docd.map(|process| Docd::new(process, true, now));
        services.of.insert(uid, service);
    }
    let mut heard = |process, user| {
        let service = services.of_docd(Peer { process, user, login: 0 });
        service.map(|service| service.name.clone())
    };
    assert_eq!(heard(412, 1000).as_deref(), Some("ana"));
    assert_eq!(heard(413, 1001).as_deref(), Some("ben"));
    // Another program of hers, the docd of another account, one of root's
    // and of somebody whose docd does not run.
    for (process, user) in [(500, 1000), (413, 1000), (412, 1001), (412, 0), (0, 1002)] {
        assert_eq!(heard(process, user), None, "{process} of {user}");
    }
}

#[test]
fn docd_is_told_to_end_once() {
    let now = Instant::now();
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let mut docd = Docd { link: Some(ours), ..Docd::new(412, false, now) };
    docd.end(now);
    docd.end(now + Duration::from_secs(1));
    assert_eq!(docd.ends, Some(now + Duration::from_secs(file_work::allow::END_SECONDS)));
    drop(docd);
    let mut said = String::new();
    theirs.read_to_string(&mut said).unwrap();
    assert_eq!(said, "\"end\"\n");
}

#[test]
fn a_session_is_one_by_its_first_process() {
    let process = |number, login, kind| Process {
        number,
        login,
        login_kind: Some(kind),
        user: 1000,
        ..Process::default()
    };
    let all = [
        process(10, 10, LoginKind::Console),
        process(11, 10, LoginKind::Console),
        process(20, 20, LoginKind::Ssh),
        process(30, 30, LoginKind::Job),
        process(41, 41, LoginKind::Screen),
        Process { run: "zombie".into(), ..process(50, 50, LoginKind::Web) },
    ];
    assert_eq!(sessions_among(&all), [(1000, 10), (1000, 20), (1000, 41)]);
}
