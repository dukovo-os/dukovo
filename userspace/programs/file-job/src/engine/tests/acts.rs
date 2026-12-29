// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each act once, where nothing goes wrong.

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::archive::{Format, Pack};
use file_work::places::Keeper;
use file_work::plan::{May, Moment, Rights, Whom};
use file_work::trash::Info;

use super::*;
use crate::bins;
use crate::files::{Files, Lists, reach};

#[test]
fn a_folder_is_copied_with_all_in_it_and_comes_back_off() {
    let mut computer = computer(1);
    computer.put("/users/dana/photos/a.jpg", file("one"));
    computer.put("/users/dana/photos/far/b.jpg", file("a second one that is long"));
    computer.put("/users/dana/photos/far/link", What::Link("b.jpg".into()));
    let model = Model::new(computer);
    let before = model.now().tree();
    let items = [Item::going("/users/dana/photos", "/volumes/DISK/photos")];
    let came = run(&model, &plan(Act::Copy), &items, Choice::LeaveOut);
    assert_eq!(
        list(&model, DISK),
        [
            "/volumes/DISK/photos/",
            "/volumes/DISK/photos/a.jpg = one",
            "/volumes/DISK/photos/far/",
            "/volumes/DISK/photos/far/b.jpg = a second one that is long",
            "/volumes/DISK/photos/far/link -> b.jpg",
        ]
    );
    let old = model.now().facts_of("/users/dana/photos/far/b.jpg").unwrap();
    let new = model.now().facts_of("/volumes/DISK/photos/far/b.jpg").unwrap();
    assert_eq!((old.seen.modified, old.mode), (new.seen.modified, new.mode));
    assert_eq!((came.ended.done, came.ended.of), (5, 5));
    // One step says all of it, for as long as it was not said.
    assert!(matches!(&came.steps[0], Step::Made { path, .. } if path == "/volumes/DISK/photos"));
    let back = undo(&model, came.steps);
    assert_eq!((back.left, model.now().tree()), (Vec::new(), before));
}

/// The kernel lists a file whose name is no text, and nothing opens it.
#[test]
fn a_file_whose_name_cannot_be_read_is_said_and_stays() {
    let folder = format!("{HOME}/old");
    let unread = format!("{folder}/br\u{fffd}n");
    let packs = Pack { format: Format::Zip, locked: false, password: None, throw: true };
    for (act, stays) in [(Act::Copy, 2), (Act::Move, 1), (Act::Delete, 1), (Act::Pack(packs), 2)] {
        let mut computer = computer(1);
        computer.put(&format!("{folder}/a"), file("text"));
        computer.put(&unread, file("other"));
        let model = Model::new(computer);
        let items = [Item::going(&*folder, format!("{DISK}/old"))];
        let came = run(&model, &plan(act.clone()), &items, Choice::LeaveOut);
        let mut left = came.left.iter().map(|left| (&*left.path, &left.why));
        assert!(left.any(|left| left == (&*unread, &Why::Unnamed)), "{act:?}");
        let names = model.names(&reach(&model, &folder).unwrap()).unwrap();
        assert_eq!(names.len(), stays, "{act:?}");
    }
}

/// A folder with files, a link, a folder in it and one closed to its owner.
fn deep(computer: &mut Computer, path: &str) {
    for at in 0..20 {
        computer.put(&format!("{path}/{at}"), file("some"));
    }
    computer.put(&format!("{path}/far/b.jpg"), file("another"));
    if !path.starts_with(STICK) {
        computer.put(&format!("{path}/far/link"), What::Link("b.jpg".into()));
    }
}

/// A folder is the one that was shown whatever came into it since, and so is
/// a file that a program writes to, unless it is to go for good. Another file
/// with the name is not.
#[test]
fn what_changed_since_it_was_shown_goes_unless_that_loses_what_nobody_saw() {
    let names = ["folder", "log", "other"].map(|name| format!("{HOME}/from/{name}"));
    for act in [Act::Trash, Act::Move, Act::Copy, Act::Delete] {
        let mut computer = computer(1);
        computer.put(&format!("{HOME}/from/folder/old"), file("old"));
        for name in &names[1..] {
            computer.put(name, file("as it was"));
        }
        computer.put(&format!("{HOME}/to"), What::Folder(BTreeMap::new()));
        let goes_there = matches!(act, Act::Move | Act::Copy);
        let items = names.each_ref().map(|path| {
            let (_, name) = file_work::split(path).unwrap();
            let to = goes_there.then(|| format!("{HOME}/to/{name}"));
            let seen = Some(computer.facts_of(path).unwrap().seen);
            Item { to, seen, ..Item::new(path) }
        });
        computer.put(&format!("{HOME}/from/folder/new"), file("new"));
        computer.write_new(&names[1], b"as it was, and more".to_vec());
        computer.take(&names[2]);
        computer.put(&names[2], file("as it was"));
        for (name, item) in names.iter().zip(&items) {
            assert_ne!(Some(computer.facts_of(name).unwrap().seen), item.seen, "{name}");
        }
        let model = Model::new(computer);
        let came = run(&model, &plan(act.clone()), &items, Choice::LeaveOut);
        let stays = if act == Act::Delete { &names[1..] } else { &names[2..] };
        let left: Vec<_> = came.left.iter().map(|left| (&left.path, &left.why)).collect();
        let expected: Vec<_> = stays.iter().map(|path| (path, &Why::Changed)).collect();
        assert_eq!(left, expected, "{act:?}");
        let there = list(&model, &format!("{HOME}/to"));
        assert_eq!(there.len(), if goes_there { 4 } else { 0 }, "{act:?}: {there:?}");
        let is_there = names.each_ref().map(|path| model.now().look(path).is_some());
        let expected = match act {
            Act::Copy => [true; 3],
            Act::Delete => [false, true, true],
            _ => [false, false, true],
        };
        assert_eq!(is_there, expected, "{act:?}");
    }
}

fn delete(model: &Model, path: &str, says: Option<(u64, Word)>) -> Came {
    let plan = plan(Act::Delete);
    let mut starter = Starter { says, ..Starter::new(model, Choice::LeaveOut) };
    Job::new(model, &mut starter, &plan).run(&[Item::new(path)], Vec::new());
    Came::of(starter.said)
}

#[test]
fn a_delete_begins_at_once_and_the_folder_goes_last() {
    for path in ["/users/dana/old", "/volumes/STICK/old"] {
        let mut computer = computer(1);
        deep(&mut computer, path);
        let all = list(&Model::new(computer.clone()), path).len() as u64 + 1;
        // The first file goes before anything else was looked at.
        let model = Model::new(computer.clone());
        let came = delete(&model, path, Some((15, Word::Stop)));
        let stays = list(&model, path).len() as u64;
        assert!((1..all - 1).contains(&stays), "{path}: {stays} of {all} after 15 calls");
        assert_eq!(
            (came.ended.how, came.ended.done, came.ended.left),
            (How::Stopped, all - 1 - stays, 0)
        );
        assert!(model.now().look(path).is_some(), "{path} is not done");

        // One call for a file: some lists say no kinds, which takes another.
        let model = Model::new(computer);
        let came = delete(&model, path, None);
        assert!(model.now().look(path).is_none());
        let calls = model.now().calls;
        assert!(calls < 20 + all * 2, "{path}: {calls} calls for {all}");
        let ended = &came.ended;
        assert_eq!((ended.how, ended.done, ended.of, ended.left), (How::Done, all, all, 0));
        assert!(came.steps.is_empty(), "nothing brings it back");
    }
}

#[test]
fn what_cannot_be_deleted_stays_with_the_folders_it_is_in() {
    let mut computer = computer(1);
    deep(&mut computer, "/users/dana/old");
    computer.put("/users/dana/old/theirs/x", file("x"));
    computer.close("/users/dana/old/theirs");
    let model = Model::new(computer);
    let came = delete(&model, "/users/dana/old", None);
    assert_eq!(
        list(&model, HOME),
        ["/users/dana/old/", "/users/dana/old/theirs/", "/users/dana/old/theirs/x = x"]
    );
    let row =
        Left { path: "/users/dana/old/theirs/x".into(), to: None, why: Why::Denied, entry: None };
    assert_eq!(came.left, [row]);
}

#[test]
fn files_go_from_the_trash_with_what_said_where_they_were() {
    let mut computer = computer(1);
    computer.put("/users/dana/a.txt", file("one"));
    deep(&mut computer, "/users/dana/old");
    let model = Model::new(computer);
    let items = ["/users/dana/a.txt", "/users/dana/old"].map(Item::new);
    let came = run(&model, &plan(Act::Trash), &items, Choice::LeaveOut);
    let trash = "/users/dana/.local/share/Trash";
    let inside = |folder: &str| {
        let all = model.now().everything().into_keys();
        let inside = all.filter(|path| file_work::is_in(path, &format!("{trash}/{folder}")));
        inside.count() - 1
    };
    assert_eq!((came.steps.len(), inside("info")), (2, 2));
    // What says something of a file that is gone goes too, but for one of
    // today, which may be on its way in.
    for (name, day) in [("gone", "2020-01-01"), ("coming", &model.wall_clock()[..10])] {
        let info = Info { path: format!("/users/dana/{name}"), when: format!("{day}T10:00:00") };
        let text = What::File(info.to_text().into_bytes());
        model.now().put(&format!("{trash}/info/{name}.trashinfo"), text);
    }
    let elsewhere = run(&model, &plan(Act::Empty), &[Item::new(STICK)], Choice::LeaveOut);
    assert_eq!((elsewhere.ended.done, inside("files") > 0), (0, true));
    run(&model, &plan(Act::Empty), &[], Choice::LeaveOut);
    assert_eq!((inside("files"), inside("info")), (0, 1));
}

/// The homes are attached apart from the top of the system's drive.
#[test]
fn the_trash_of_the_systems_drive_is_emptied_alone() {
    let mut computer = computer(1);
    computer.put("/users/dana/a", file("one"));
    computer.put("/volumes/STICK/b", file("two"));
    let model = Model::new(computer);
    let items = ["/users/dana/a", "/volumes/STICK/b"].map(Item::new);
    run(&model, &plan(Act::Trash), &items, Choice::LeaveOut);
    let drives = || {
        let mut drives = Vec::new();
        let bins = bins::all(&model, &dana());
        bins::trashed(&model, &bins, |trashed, _| drives.push(trashed.drive));
        drives
    };
    assert_eq!(drives(), ["/", STICK]);
    run(&model, &plan(Act::Empty), &[Item::new("/")], Choice::LeaveOut);
    assert_eq!(drives(), [STICK]);
}

#[test]
fn files_change_names_with_each_other() {
    let mut computer = computer(1);
    for (name, text) in [("a", "one"), ("b", "two"), ("c", "three")] {
        computer.put(&format!("{HOME}/{name}"), file(text));
    }
    let model = Model::new(computer);
    let before = model.now().tree();
    let at = |name: &str| format!("{HOME}/{name}");
    let items = [("a", "b"), ("b", "a"), ("c", "d")].map(|(of, to)| Item::going(at(of), at(to)));
    let came = run(&model, &plan(Act::Rename), &items, Choice::LeaveOut);
    let now = ["/users/dana/a = two", "/users/dana/b = one", "/users/dana/d = three"];
    assert_eq!((list(&model, HOME), came.asked()), (now.map(String::from).to_vec(), 0));
    undo(&model, came.steps);
    assert_eq!(model.now().tree(), before);
}

#[test]
fn a_link_leads_to_the_very_path_and_fat_has_none() {
    let mut computer = computer(1);
    computer.put("/users/dana/a", file("one"));
    let model = Model::new(computer);
    let items =
        ["/users/dana/link", "/volumes/STICK/link"].map(|to| Item::going(format!("{HOME}/a"), to));
    let came = run(&model, &plan(Act::Link), &items, Choice::LeaveOut);
    assert_eq!(list(&model, HOME), ["/users/dana/a = one", "/users/dana/link -> /users/dana/a"]);
    let row = Left {
        path: items[1].path.clone(),
        to: items[1].to.clone(),
        why: Why::NoLinks,
        entry: None,
    };
    assert_eq!(came.left, [row]);
    undo(&model, came.steps);
    assert_eq!(list(&model, HOME), ["/users/dana/a = one"]);
}

#[test]
fn a_link_is_pointed_elsewhere_and_back_and_nothing_else_is() {
    let mut computer = computer(1);
    computer.put("/users/dana/a", file("one"));
    computer.put("/users/dana/link", What::Link("a".into()));
    let model = Model::new(computer);
    let before = model.now().tree();
    let items = ["link", "a"].map(|name| Item::new(format!("{HOME}/{name}")));
    let came = run(&model, &plan(Act::Point("../b".into())), &items, Choice::LeaveOut);
    assert_eq!(list(&model, HOME), ["/users/dana/a = one", "/users/dana/link -> ../b"]);
    assert_eq!(
        came.left,
        [Left { path: items[1].path.clone(), to: None, why: Why::Changed, entry: None }]
    );
    assert!(matches!(&came.steps[..], [Step::Pointed { to, .. }] if to == "a"));
    let back = undo(&model, came.steps);
    assert_eq!(model.now().tree(), before);
    undo(&model, back.steps);
    assert_eq!(list(&model, HOME), ["/users/dana/a = one", "/users/dana/link -> ../b"]);
    // It leads there as it is.
    let calls = model.now().facts_of("/users/dana/link");
    let came = run(&model, &plan(Act::Point("../b".into())), &items[..1], Choice::LeaveOut);
    assert_eq!((came.steps, came.left, came.ended.done), (Vec::new(), Vec::new(), 1));
    assert_eq!(model.now().facts_of("/users/dana/link"), calls);
}

/// At every call: an error, a power cut, and somebody else's file in the
/// place of the link.
#[test]
fn a_link_that_is_pointed_elsewhere_is_there_at_every_moment() {
    let new = || {
        let mut computer = computer(1);
        computer.put("/users/dana/link", What::Link("a".into()));
        computer
    };
    let plan = plan(Act::Point("b".into()));
    let items = [Item::new("/users/dana/link")];
    let twin = Model::new(new());
    run(&twin, &plan, &items, Choice::LeaveOut);
    let calls = twin.now().calls;
    let leads = |computer: &Computer| match computer.what("/users/dana/link") {
        Some(What::Link(to)) => to == "a" || to == "b",
        _ => false,
    };
    for at in 1..=calls {
        for trouble in [Trouble::Fails(libc::EIO), Trouble::Fails(libc::ENOSPC), Trouble::Cut] {
            let mut computer = new();
            computer.trouble = Some((at, trouble));
            let model = Model::new(computer);
            run(&model, &plan, &items, Choice::LeaveOut);
            assert!(leads(&model.now()), "{at}: {trouble:?}");
            if let Some(cut) = model.cut.lock().unwrap().take() {
                assert!(leads(&cut), "{at}: {trouble:?}");
            }
        }
    }
}

/// As Ctrl+C and Ctrl+V do in one folder.
#[test]
fn a_folder_is_copied_beside_itself_and_never_into_itself() {
    let mut computer = computer(1);
    computer.put("/users/dana/a/b/c", file("c"));
    let model = Model::new(computer);
    let copy = |item: Item| run(&model, &plan(Act::Copy), &[item], Choice::KeepBoth);
    let there = Item::going(format!("{HOME}/a"), format!("{HOME}/a"));
    let beside = copy(Item { free: true, ..there.clone() });
    assert_eq!(beside.left, []);
    let all = [
        "/users/dana/a/",
        "/users/dana/a (2)/",
        "/users/dana/a (2)/b/",
        "/users/dana/a (2)/b/c = c",
        "/users/dana/a/b/",
        "/users/dana/a/b/c = c",
    ];
    assert_eq!(list(&model, HOME), all);
    let inside = Item { free: true, ..Item::going(&there.path, format!("{HOME}/a/b/a")) };
    for item in [there, inside] {
        let to = item.to.clone();
        let left = Left { path: format!("{HOME}/a"), to, why: Why::IntoItself, entry: None };
        assert_eq!(copy(item).left, [left]);
    }
    assert_eq!(list(&model, HOME), all);
}

/// A drive on which capitals do not count has one folder by many names.
#[test]
fn a_folder_goes_not_into_itself_by_another_of_its_names() {
    let mut computer = computer(1);
    computer.put("/volumes/STICK/a/b/c", file("c"));
    let model = Model::new(computer);
    let all = list(&model, STICK);
    for act in [Act::Copy, Act::Move] {
        for (to, free) in [("A/B/a", true), ("A/a", true), ("A", false)] {
            let to = format!("{STICK}/{to}");
            let from = format!("{STICK}/a");
            if act == Act::Move && !free {
                // Only its name changes.
                continue;
            }
            let item = Item { free, ..Item::going(&from, &to) };
            let left = run(&model, &plan(act.clone()), &[item], Choice::KeepBoth).left;
            let why = Why::IntoItself;
            assert_eq!(left, [Left { path: from, to: Some(to), why, entry: None }], "{act:?}");
            assert_eq!(list(&model, STICK), all);
        }
    }
}

/// A folder or file made from the menu goes again with an undo only while
/// nothing is in it.
#[test]
fn what_is_new_gets_the_next_free_name_and_goes_while_it_is_empty() {
    let mut computer = computer(1);
    computer.put("/system/templates/text.md", file("# Title"));
    let model = Model::new(computer);
    let new =
        |path: &str, to: &str| Item { free: true, ..Item::going(path, format!("{HOME}/{to}")) };
    let make = |act: Act, items: &[Item]| run(&model, &plan(act), items, Choice::LeaveOut);
    let folders = make(Act::MakeFolder, &[new("", "New folder"), new("", "New folder")]);
    let files = [new("", "empty.txt"), new("/system/templates/text.md", "text.md")];
    let files = make(Act::MakeFile, &files);
    let all = [
        "/users/dana/New folder/",
        "/users/dana/New folder (2)/",
        "/users/dana/empty.txt = ",
        "/users/dana/text.md = # Title",
    ];
    assert_eq!(list(&model, HOME), all);
    model.now().put("/users/dana/New folder/mine", file("mine"));
    model.now().write_new("/users/dana/empty.txt", b"written".to_vec());
    let left = |came: Came| {
        let left = came.left.into_iter();
        left.map(|left| (left.path, left.why)).collect::<Vec<_>>()
    };
    assert_eq!(left(undo(&model, folders.steps)), [(format!("{HOME}/New folder"), Why::Changed)]);
    assert_eq!(left(undo(&model, files.steps)), [(format!("{HOME}/empty.txt"), Why::Changed)]);
    let stay = [
        "/users/dana/New folder/",
        "/users/dana/New folder/mine = mine",
        "/users/dana/empty.txt = written",
    ];
    assert_eq!(list(&model, HOME), stay);
}

/// Erin's file is Erin's again when Dana, who threw it away, puts it back.
/// Only root makes a folder in `/shared`, so Dana's Trash there is authd's
/// work, and a file goes into it as it is and not as a copy of Dana's.
#[test]
fn a_file_of_somebody_else_s_comes_back_from_the_trash_as_theirs() {
    let note = "/shared/everyone/note";
    let mut computer = computer(1);
    computer.attach(SHARED, "sda2", DiskKind { clones: true, ..DiskKind::default() });
    computer.close(SHARED);
    computer.put(note, file("note"));
    computer.give(note, (1001, 1001), 0o664);
    computer.put("/shared/.Trash-1000", folder());
    let model = Model::new(computer);
    let owner = |path: &str| model.now().facts_of(path).map(|facts| facts.owner);
    let came = run(&model, &plan(Act::Trash), &[Item::new(note)], Choice::LeaveOut);
    assert_eq!(came.left, []);
    let thrown = "/shared/.Trash-1000/files/note";
    assert_eq!((owner(note), owner(thrown)), (None, Some((1001, 1001))));
    assert_eq!(undo(&model, came.steps).left, []);
    assert_eq!((owner(note), owner(thrown)), (Some((1001, 1001)), None));
}

#[test]
fn what_is_put_back_goes_where_it_was_also_into_a_folder_that_is_gone() {
    let mut computer = computer(1);
    for path in ["old/deep/a", "b", "c", "d"] {
        computer.put(&format!("{HOME}/{path}"), file(path));
    }
    computer.put("/volumes/DISK/e", file("e"));
    let model = Model::new(computer);
    let paths = [
        "/users/dana/old/deep/a",
        "/users/dana/b",
        "/users/dana/c",
        "/users/dana/d",
        "/volumes/DISK/e",
    ];
    let came = run(&model, &plan(Act::Trash), &paths.map(Item::new), Choice::LeaveOut);
    let thrown: Vec<String> = came
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Trashed { at, .. } => Some(at.clone()),
            _ => None,
        })
        .collect();
    let [a, b, c, d, e] = &thrown[..] else { panic!("five in the Trash: {thrown:?}") };
    {
        let mut computer = model.now();
        computer.take("/users/dana/old/deep");
        computer.take("/users/dana/old");
        // One came in its place, and of another nothing says where it was.
        computer.put("/users/dana/b", file("another b"));
        computer.take(&format!("{}.trashinfo", d.replace("/files/", "/info/")));
    }
    let items =
        [Item::new(a), Item::new(b), Item::going(c, "/shared/c"), Item::new(d), Item::new(e)];
    let came = run(&model, &plan(Act::PutBack), &items, Choice::KeepBoth);
    let back = [
        "/users/dana/b = another b",
        "/users/dana/b (2) = b",
        "/users/dana/old/",
        "/users/dana/old/deep/",
        "/users/dana/old/deep/a = old/deep/a",
    ];
    let home: Vec<_> =
        list(&model, HOME).into_iter().filter(|line| !line.contains("/.local")).collect();
    assert_eq!(home, back);
    assert_eq!(list(&model, SHARED), ["/shared/c = c"]);
    assert!(model.now().look("/volumes/DISK/e").is_some());
    assert_eq!(came.left, [Left { path: d.clone(), to: None, why: Why::Missing, entry: None }]);
    // Nothing is left that says where what is back was; an undo throws it
    // away again, and takes the folders away that were made for it.
    let infos = |model: &Model| {
        let all = model.now().everything().into_keys();
        all.filter(|path| path.ends_with(".trashinfo")).count()
    };
    assert_eq!(infos(&model), 0);
    let again = undo(&model, came.steps);
    assert_eq!((again.left, infos(&model)), (Vec::new(), 4));
    let home: Vec<_> =
        list(&model, HOME).into_iter().filter(|line| !line.contains("/.local")).collect();
    assert_eq!(home, ["/users/dana/b = another b"]);
}

#[test]
fn rights_change_inside_too_and_come_back() {
    let mut computer = computer(1);
    deep(&mut computer, "/users/dana/ours");
    computer.put("/volumes/STICK/x", file("x"));
    let model = Model::new(computer);
    let rights = |model: &Model| {
        let paths = ["", "/3", "/far", "/far/b.jpg"].map(|path| format!("/users/dana/ours{path}"));
        paths.map(|path| {
            let now = model.now();
            (now.facts_of(&path).unwrap().mode, now.lists_of(&path).unwrap())
        })
    };
    let before = rights(&model);
    let act = Act::Rights(Rights {
        may: vec![(Whom::Person(1001), May::Change), (Whom::Others, May::Nothing)],
        inside: true,
        ..Rights::default()
    });
    let items =
        ["/users/dana/ours", "/users/dana/ours/far/link", "/volumes/STICK/x"].map(Item::new);
    let came = run(&model, &plan(act), &items, Choice::LeaveOut);
    let now = rights(&model);
    assert_eq!(now.each_ref().map(|(mode, _)| *mode), [0o770, 0o660, 0o770, 0o660]);
    assert!(now.iter().all(|(_, lists)| lists.access.is_some()));
    assert!(now[2].1.inherited.is_some() && now[3].1.inherited.is_none());
    let left: Vec<_> = came.left.iter().map(|left| left.path.as_str()).collect();
    assert_eq!(left, ["/users/dana/ours/far/link", "/volumes/STICK/x"]);
    let back = undo(&model, came.steps);
    assert_eq!((back.left, rights(&model)), (Vec::new(), before));
}

#[test]
fn sharing_a_folder_opens_the_way_to_it_and_one_undo_closes_all() {
    let lake = "/users/dana/ours";
    let mut computer = computer(1);
    deep(&mut computer, lake);
    let model = Model::new(computer);
    let modes = |model: &Model| {
        let mode = |path| model.now().facts_of(path).unwrap().mode;
        [HOME, lake].map(mode)
    };
    let before = modes(&model);
    let to =
        |may, inside| Rights { may: vec![(Whom::Person(1001), may)], inside, ..Rights::default() };
    let each = [(HOME.into(), to(May::Pass, false)), (lake.into(), to(May::Read, true))];
    let items = [Item::new(lake), Item::new(HOME)];
    let came = run(&model, &plan(Act::Share(each.into())), &items, Choice::LeaveOut);
    assert_eq!(came.left, []);
    let entry = |path| {
        let lists = model.now().lists_of(path).unwrap();
        let list = Acl::from_value(&lists.access.unwrap()).unwrap();
        list.get(Tag::User, 1001).map(|entry| entry.perm)
    };
    assert_eq!((entry(HOME), entry(lake)), (Some(1), Some(5)));
    let back = undo(&model, came.steps);
    assert_eq!((back.left, modes(&model)), (Vec::new(), before));
    assert!(model.now().lists_of(HOME).unwrap().access.is_none());
}

/// A home is closed, and what is in it is open to everybody by its own
/// rights. Whoever is let through it finds nothing there but what is theirs.
#[test]
fn a_folder_that_lets_somebody_through_closes_what_is_in_it() {
    let mut computer = computer(1);
    let modes = [
        ("letters", 0o755, 0o750),
        ("letters/old", 0o755, 0o755),
        ("notes.txt", 0o644, 0o640),
        ("ours", 0o755, 0o750),
    ];
    for (path, mode, _) in modes {
        let path = format!("{HOME}/{path}");
        computer.put(&path, if path.ends_with("txt") { file("a") } else { folder() });
        computer.give(&path, (1000, 1000), mode);
    }
    computer.put(&format!("{DISK}/late"), folder());
    computer.give(&format!("{DISK}/late"), (1000, 1000), 0o755);
    let kims = Acl::from_mode(0o644);
    let kims =
        [(Tag::User, 1002, 4), (Tag::Mask, NO_ID, 0)].into_iter().fold(kims, |mut list, of| {
            list.set(Entry { tag: of.0, id: of.1, perm: of.2 });
            list
        });
    let access = Some(kims.to_value());
    computer.give_lists(&format!("{HOME}/notes.txt"), Lists { access, inherited: None });
    let model = Model::new(computer);
    let before = chance::rights(&model.now());

    let ours = format!("{HOME}/ours");
    let to = |may| Rights { may: vec![(Whom::Person(1001), may)], ..Rights::default() };
    let way = Rights { closes: true, ..to(May::Pass) };
    let each = [(ours.clone(), to(May::Read)), (HOME.to_owned(), way)];
    let items = [Item::new(&ours), Item::new(HOME)];
    let came = run(&model, &plan(Act::Share(each.into())), &items, Choice::LeaveOut);
    assert_eq!(came.left, []);
    let mode = |path: &str| model.now().facts_of(path).unwrap().mode & 0o777;
    for (path, _, then) in modes {
        // With a list the middle bits are the most that those named may.
        let kept = if path == "notes.txt" { 0o600 } else { then };
        assert_eq!(mode(&format!("{HOME}/{path}")), kept, "{path}");
    }
    let list = |path: &str| model.now().lists_of(path).unwrap();
    let access = Acl::from_value(&list(&ours).access.unwrap()).unwrap();
    assert_eq!(access.get(Tag::User, 1001).map(|entry| entry.perm), Some(5));
    let inherited = Acl::from_value(&list(HOME).inherited.unwrap()).unwrap();
    assert_eq!(inherited, Acl::from_mode(0o750));

    // What comes later loses the same, and no more: by a copy from another
    // drive and by a new name on this one.
    let shared = "/shared/late";
    model.now().put(shared, folder());
    model.now().give(shared, (1000, 1000), 0o755);
    for (act, from) in [(Act::Copy, format!("{DISK}/late")), (Act::Move, shared.to_owned())] {
        let to = format!("{HOME}/{}", if act == Act::Copy { "copied" } else { "moved" });
        let had = mode(&from);
        let late =
            run(&model, &plan(act), &[Item::going(from.as_str(), to.as_str())], Choice::LeaveOut);
        assert_eq!((late.left, mode(&to)), (vec![], 0o750), "{to}");
        undo(&model, late.steps);
        assert_eq!(mode(&from), had);
    }

    let back = undo(&model, came.steps);
    assert_eq!(back.left, []);
    model.now().take(shared);
    assert_eq!(chance::rights(&model.now()), before);
}

/// Dana cannot change the rights of a file that Erin put into the shared
/// folder. That file has no need of it: Erin is its owner.
#[test]
fn the_files_that_a_person_put_into_a_shared_folder_stay_as_they_are_when_they_leave_it() {
    let lake = "/users/dana/ours";
    let mut computer = computer(1);
    deep(&mut computer, lake);
    let model = Model::new(computer);
    let erin = Whom::Person(1001);
    let shared = Rights { may: vec![(erin, May::Change)], inside: true, ..Rights::default() };
    let act = plan(Act::Rights(shared));
    assert_eq!(run(&model, &act, &[Item::new(lake)], Choice::LeaveOut).left, []);
    let theirs = format!("{lake}/far/b.jpg");
    model.now().give(&theirs, (1001, 1001), 0o660);
    let named = |path: &str| {
        let access = model.now().lists_of(path).unwrap().access;
        access.and_then(|list| Acl::from_value(&list)?.get(Tag::User, 1001).copied()).is_some()
    };
    let closed = Rights { out: vec![erin], inside: true, ..Rights::default() };
    let came = run(&model, &plan(Act::Rights(closed)), &[Item::new(lake)], Choice::LeaveOut);
    assert_eq!(came.left, []);
    let far = format!("{lake}/far");
    assert_eq!([lake, &far, &theirs].map(named), [false, false, true]);
}

/// Asks for more folders, and then for the end.
struct Looker(Vec<Report>, Vec<Word>);

impl Talk for Looker {
    fn say(&mut self, report: Report) {
        self.0.push(report);
    }

    fn heard(&mut self) -> Option<Word> {
        None
    }

    fn hear(&mut self, _: Option<Duration>) -> Option<Word> {
        Some(if self.1.is_empty() { Word::Stop } else { self.1.remove(0) })
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

#[test]
fn an_administrators_yes_shows_one_folder_and_those_in_it() {
    let mut computer = computer(1);
    computer.put("/users/erin/notes/a", file("secret"));
    computer.put("/users/erin/notes/more/b", file("b"));
    computer.put("/users/erin/notes/away", What::Link("/users/erin/other".into()));
    computer.put("/users/erin/other/c", file("c"));
    let model = Model::new(computer);
    let look = [
        "/users/erin/notes/more",
        "/users/erin/other",
        "/users/erin/notes/away",
        "/users/erin/notes/../other",
    ];
    let mut looker = Looker(Vec::new(), look.map(|path| Word::Look(path.into())).to_vec());
    let plan = Plan { as_of: Some(Moment(i64::MAX, 0)), ..plan(Act::Look) };
    Job::new(&model, &mut looker, &plan).run(&[Item::new("/users/erin/notes")], Vec::new());
    let said: Vec<String> = looker
        .0
        .iter()
        .filter_map(|report| match report {
            Report::Folder { path, rows } => {
                let rows: Vec<_> =
                    rows.rows.iter().map(|row| format!("{} {}", row.name, row.size)).collect();
                Some(format!("{path}: {}", rows.join(", ")))
            }
            Report::NoFolder { path, why } => Some(format!("{path}: {why:?}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        said[..3],
        [
            "/users/erin/notes: a 6, away 17, more 1",
            "/users/erin/notes/more: b 1",
            "/users/erin/other: Denied",
        ]
    );
    // Neither a link nor two dots lead out of it.
    assert!(said[3..].iter().all(|said| !said.contains("c 1")), "{said:?}");
    assert_eq!(said.len(), 5);
}

#[test]
fn a_full_drive_holds_the_job_until_there_is_room() {
    let mut computer = computer(1);
    computer.put("/users/dana/in/a", file("one that takes some room"));
    computer.put("/users/dana/in/b", file("another"));
    let items = [Item::going("/users/dana/in", "/volumes/STICK/in")];
    let model = Model::new(computer.clone());
    let whole = run(&model, &plan(Act::Copy), &items, Choice::LeaveOut);
    let calls = model.now().calls;
    let copied = list(&model, STICK);
    let mut held = 0;
    for at in 1..=calls {
        computer.trouble = Some((at, Trouble::Fails(libc::ENOSPC)));
        let model = Model::new(computer.clone());
        let came = run(&model, &plan(Act::Copy), &items, Choice::LeaveOut);
        assert_eq!((list(&model, STICK), came.left.len()), (copied.clone(), 0), "at {at}");
        assert_eq!(came.ended.done, whole.ended.done, "at {at}");
        held += usize::from(came.held() == [Why::Full]);
    }
    assert!(held > 5, "{held} of {calls}");
}

/// Says nothing while the job waits, as when nobody is there; `sees` does
/// what goes on at the computer meanwhile, by how often the job has looked.
struct Nobody<'a, F: FnMut(&mut Computer, usize)> {
    model: &'a Model,
    said: Vec<Report>,
    looked: Vec<Duration>,
    sees: F,
}

impl<F: FnMut(&mut Computer, usize)> Talk for Nobody<'_, F> {
    fn say(&mut self, report: Report) {
        self.said.push(report);
    }

    fn heard(&mut self) -> Option<Word> {
        None
    }

    fn hear(&mut self, at_most: Option<Duration>) -> Option<Word> {
        self.looked.push(at_most.expect("it waits for nobody"));
        assert!(self.looked.len() < 100, "the job does not end");
        (self.sees)(&mut self.model.now(), self.looked.len());
        None
    }

    fn elapsed(&self) -> Duration {
        self.looked.iter().sum()
    }
}

/// The rest of the file first, then what else is in the folders around it,
/// then the items after.
#[test]
fn what_is_copied_next_is_read_while_a_stick_is_written_out() {
    let mut computer = computer(1);
    computer.put("/users/dana/in/a", What::File(vec![b'a'; 100]));
    computer.put("/users/dana/in/far/b", What::File(vec![b'b'; 70]));
    computer.put("/users/dana/in/z", file("z"));
    computer.put("/users/dana/last", file("last"));
    computer.put("/volumes/STICK/there", What::Folder(BTreeMap::new()));
    let ahead = |computer: &Computer, from: &str, to: &str| {
        let going = |name: &str| Item::going(format!("{from}/{name}"), format!("{to}/{name}"));
        let model = Model::new(computer.clone());
        let mut starter = Starter { is_still: true, ..Starter::new(&model, Choice::LeaveOut) };
        let items = [going("in"), going("last")];
        Job::new(&model, &mut starter, &plan(Act::Copy)).run(&items, Vec::new());
        let came = Came::of(starter.said);
        assert!(came.left.is_empty(), "{:?}", came.left);
        let mut after = model.now().clone();
        (std::mem::take(&mut after.ahead), after)
    };
    let (read, computer) = ahead(&computer, "/users/dana", STICK);
    let names = |at: usize| -> Vec<(&str, u64)> {
        read[at].iter().map(|(name, from)| (name.as_str(), *from)).collect()
    };
    assert_eq!(names(0), [("a", 66), ("far", 0), ("z", 0), ("last", 0)]);
    assert_eq!(names(1), [("b", 30), ("z", 0), ("last", 0)]);
    assert_eq!(names(2), [("last", 0)]);
    assert_eq!(read.len(), 3);
    // A drive that is read and written by turns would only be slower.
    let (read, _) = ahead(&computer, STICK, &format!("{STICK}/there"));
    assert_eq!(read, [] as [Vec<(String, u64)>; 0]);
}

#[test]
fn a_job_goes_on_by_itself_once_the_very_drive_is_back() {
    let mut computer = computer(1);
    computer.put("/users/dana/in/a", file("one that takes some room"));
    computer.put("/users/dana/in/b", file("another"));
    let items = [Item::going("/users/dana/in", "/volumes/STICK/in")];
    let model = Model::new(computer.clone());
    run(&model, &plan(Act::Copy), &items, Choice::LeaveOut);
    let calls = model.now().calls;
    let copied = list(&model, STICK);
    let mut held = 0;
    for at in 1..=calls {
        computer.trouble = Some((at, Trouble::Gone(2)));
        let model = Model::new(computer.clone());
        let number = computer.disks[2].number.clone();
        // Another stick with its name is plugged in first.
        let sees = |computer: &mut Computer, looked| match looked {
            2 => {
                computer.put_in();
                computer.disks[2].number = "another".into();
            }
            5 => computer.disks[2].number.clone_from(&number),
            _ => {}
        };
        let mut nobody = Nobody { model: &model, said: Vec::new(), looked: Vec::new(), sees };
        Job::new(&model, &mut nobody, &plan(Act::Copy)).run(&items, Vec::new());
        let looked = nobody.looked;
        let came = Came::of(nobody.said);
        assert!(came.left.is_empty(), "at {at}: {:?}", came.left);
        if !came.held().is_empty() {
            assert_eq!((came.held(), looked.len()), (vec![Why::DriveGone], 5), "at {at}");
            assert_eq!(list(&model, STICK), copied, "at {at}");
            held += 1;
        }
    }
    assert!(held > 5, "{held} of {calls}");
}

/// The server of another computer's drive numbers files as it likes, and
/// anew once it has forgotten them.
#[test]
fn a_move_to_another_computer_is_undone_though_its_files_have_new_numbers() {
    let mut computer = computer(1);
    computer.put("/shared/in/a", file("one"));
    computer.put("/shared/in/b/c", file("another"));
    computer.put("/shared/d", file("alone"));
    let before = list(&Model::new(computer.clone()), "/shared");
    let model = Model::new(computer);
    let to = |name: &str| format!("{NAS}/{name}");
    let items = [Item::going("/shared/in", &*to("in")), Item::going("/shared/d", &*to("d"))];
    let came = run(&model, &plan(Act::Move), &items, Choice::LeaveOut);
    assert!(came.left.is_empty() && list(&model, "/shared").is_empty(), "{:?}", came.left);
    model.now().number_anew(NAS);
    let came = undo(&model, came.steps);
    assert_eq!((came.left, list(&model, "/shared")), (vec![], before));
    assert!(list(&model, NAS).is_empty());
}

/// The copy got a number, the drive went, and the file that was there first
/// holds the same: undone, no copy stays.
#[test]
fn a_copy_with_a_number_is_known_again_when_its_drive_is_back() {
    let mut computer = computer(1);
    computer.put("/volumes/STICK/a", file("one"));
    computer.put("/shared/a", file("one"));
    let before = computer.tree();
    let items = [Item::going("/volumes/STICK/a", "/shared/a")];
    let model = Model::new(computer.clone());
    run(&model, &plan(Act::Move), &items, Choice::KeepBoth);
    for at in 1..=model.now().calls {
        computer.trouble = Some((at, Trouble::Gone(2)));
        let model = Model::new(computer.clone());
        let came = run(&model, &plan(Act::Move), &items, Choice::KeepBoth);
        model.now().put_in();
        undo(&model, came.steps);
        assert_eq!(model.now().tree(), before, "at {at}");
    }
}

/// A folder has a number since a file has its name, and the power went while
/// a file was copied into it.
#[test]
fn half_a_file_goes_from_a_folder_with_a_number_too() {
    let items = [Item::going("/shared/from", "/shared/to")];
    let mut half = 0;
    // What a drive keeps of the last calls is up to chance.
    for seed in 1..20 {
        let mut computer = computer(seed);
        computer.put("/shared/from/a/a", file("one that takes some time"));
        computer.put("/shared/to/a", file("a file"));
        let model = Model::new(computer.clone());
        run(&model, &plan(Act::Copy), &items, Choice::KeepBoth);
        for at in 1..=model.now().calls {
            computer.trouble = Some((at, Trouble::Cut));
            let model = Model::new(computer.clone());
            run(&model, &plan(Act::Copy), &items, Choice::KeepBoth);
            let Some(cut) = model.cut.lock().unwrap().take() else { continue };
            let model = Model::new(cut);
            let parts = || {
                let now = list(&model, "/shared/to/a (2)");
                now.iter().filter(|path| path.contains(".part-")).count()
            };
            half += parts();
            let clearing = Plan { clearing: true, ..plan(Act::Copy) };
            run(&model, &clearing, &items, Choice::KeepBoth);
            assert_eq!(parts(), 0, "seed {seed}, at {at}");
        }
    }
    assert!(half > 0);
}

#[test]
fn a_version_that_is_put_back_has_the_rights_of_the_present_file() {
    let (version, present, other) =
        ("/snapshots/daily-1/users/dana/a", "/users/dana/a", "/users/dana/b");
    let mut computer = computer(1);
    computer.put(version, file("as it was"));
    computer.put(present, file("as it is"));
    computer.put(other, file("another"));
    let model = Model::new(computer);
    let rights = |path| {
        let now = model.now();
        (now.facts_of(path).unwrap().mode, now.lists_of(path).unwrap())
    };
    let may = vec![(Whom::Person(1001), May::Change), (Whom::Others, May::Nothing)];
    let private = Act::Rights(Rights { may, ..Rights::default() });
    run(&model, &plan(private), &[Item::new(present)], Choice::LeaveOut);
    let ours = rights(present);
    assert_ne!(ours, rights(version));

    let copy =
        |from: &str| run(&model, &plan(Act::Copy), &[Item::going(from, present)], Choice::Replace);
    copy(version);
    assert_eq!(model.now().what(present), Some(&file("as it was")));
    assert_eq!(rights(present), ours);
    // Another file that takes its place brings its own.
    copy(other);
    assert_eq!(rights(present), rights(other));
}

#[test]
fn only_an_older_file_is_replaced_if_that_is_the_choice() {
    let mut computer = computer(1);
    for (name, ours, theirs) in [("old", 200, 100), ("new", 200, 300), ("same", 200, 200)] {
        let (from, to) = (format!("{HOME}/{name}"), format!("{SHARED}/{name}"));
        computer.put(&from, file("ours"));
        computer.put(&to, file("theirs"));
        computer.set_modified(&from, Moment(ours, 0));
        computer.set_modified(&to, Moment(theirs, 0));
    }
    let model = Model::new(computer);
    let item = |name| Item::going(format!("{HOME}/{name}"), format!("{SHARED}/{name}"));
    let items = ["old", "new", "same"].map(item);
    let came = run(&model, &plan(Act::Copy), &items, Choice::ReplaceOlder);
    let now = ["/shared/new = theirs", "/shared/old = ours", "/shared/same = theirs"];
    assert_eq!((list(&model, SHARED), came.asked()), (now.map(String::from).to_vec(), 1));
}

#[test]
fn files_that_hold_the_same_are_left_out_but_for_those_chosen_by_hand() {
    let mut computer = computer(1);
    for (name, theirs) in [("a", "ours"), ("b", "ours"), ("c", "theirs"), ("d", "ours")] {
        computer.put(&format!("{HOME}/{name}"), file("ours"));
        computer.put(&format!("{SHARED}/{name}"), file(theirs));
    }
    let model = Model::new(computer);
    let item = |name| Item::going(format!("{HOME}/{name}"), format!("{SHARED}/{name}"));
    let mut starter = Starter::new(&model, Choice::KeepBoth);
    starter.answer = Answer {
        rows: vec![(0, Choice::KeepBoth)],
        unchosen: vec![(1, Choice::Replace), (2, Choice::Replace)],
        others: Choice::KeepBoth,
        leave_same: true,
    };
    Job::new(&model, &mut starter, &plan(Act::Copy)).run(&["a", "b", "c", "d"].map(item), vec![]);
    // Of the four only the first is there twice, and the third is new.
    let now = ["a = ours", "a (2) = ours", "b = ours", "c = ours", "d = ours"];
    assert_eq!(list(&model, SHARED), now.map(|line| format!("{SHARED}/{line}")));
    assert_eq!(Came::of(starter.said).ended.left, 0);
}

/// Both names of a file go, though taking the first away gives the file a
/// new time; what is neither file, folder nor link stays.
#[test]
fn a_file_with_two_names_moves_and_a_special_one_stays() {
    let mut computer = computer(1);
    computer.put("/users/dana/in/a", file("one"));
    computer.add("/users/dana/in/a", "/users/dana/in/b");
    let before = computer.tree();
    let items = [Item::going("/users/dana/in", "/volumes/DISK/in")];
    let model = Model::new(computer.clone());
    let came = run(&model, &plan(Act::Move), &items, Choice::LeaveOut);
    let moved = ["/volumes/DISK/in/", "/volumes/DISK/in/a = one", "/volumes/DISK/in/b = one"];
    assert_eq!(
        (list(&model, HOME), list(&model, DISK)),
        (Vec::new(), moved.map(String::from).to_vec())
    );
    undo(&model, came.steps);
    assert_eq!(model.now().tree(), before);

    computer.put("/users/dana/in/socket", What::Special);
    let model = Model::new(computer);
    let came = run(&model, &plan(Act::Move), &items, Choice::LeaveOut);
    assert_eq!(list(&model, HOME), ["/users/dana/in/", "/users/dana/in/socket ?"]);
    let left: Vec<_> = came.left.iter().map(|left| (left.path.as_str(), &left.why)).collect();
    assert_eq!(left, [("/users/dana/in/socket", &Why::Special)]);
}

/// The folders that a home is made with, and what is in the one with its
/// apps, stay whatever the answer is (ADR 1235).
#[test]
fn nothing_takes_the_place_of_what_a_program_looks_after() {
    let start = || {
        let mut computer = computer(1);
        computer.put("/users/dana/documents/letter", file("letter"));
        computer.put("/users/dana/applications/game/run", file("game"));
        computer.put("/shared/from/documents", file("a file"));
        computer.put("/shared/from/applications/game/run", file("another"));
        computer.put("/shared/from/applications/more", file("more"));
        Model::new(computer)
    };
    let kept = list(&start(), HOME);
    for act in [Act::Copy, Act::Move] {
        for (name, keeper) in [("documents", Keeper::HomeFolder), ("applications", Keeper::App)] {
            let model = start();
            let from = format!("/shared/from/{name}");
            let to = format!("{HOME}/{name}");
            let before = list(&model, "/shared");
            let items = [Item::going(&*from, &*to)];
            let came = run(&model, &plan(act.clone()), &items, Choice::Replace);
            let row = Left { path: from, to: Some(to), why: Why::Kept(keeper), entry: None };
            assert_eq!(came.left, [row], "{act:?}");
            assert_eq!(list(&model, HOME), kept, "{act:?} {name}");
            assert_eq!(list(&model, "/shared"), before, "{act:?} {name}");
        }
    }
    // Into a folder that is no app's, all the same.
    let model = start();
    model.now().put("/shared/from/folder/documents/more", file("more"));
    let items = [Item::going("/shared/from/folder/documents", format!("{HOME}/documents"))];
    let came = run(&model, &plan(Act::Move), &items, Choice::Replace);
    assert_eq!(came.left, []);
    assert!(model.now().look("/users/dana/documents/more").is_some());
}

#[test]
fn rights_for_all_that_is_in_a_home_leave_its_apps_alone() {
    let mut computer = computer(1);
    for path in ["documents/letter", "applications/game/run"] {
        let path = format!("{HOME}/{path}");
        computer.put(&path, file("text"));
        computer.give(&path, (1000, 1000), 0o600);
    }
    let model = Model::new(computer);
    let change = Rights { mode: Some(0o755), inside: true, ..Rights::default() };
    let came = run(&model, &plan(Act::Rights(change)), &[Item::new(HOME)], Choice::LeaveOut);
    let apps = format!("{HOME}/applications");
    assert_eq!(
        came.left,
        [Left { path: apps, to: None, why: Why::Kept(Keeper::App), entry: None }]
    );
    let mode = |path: &str| model.now().facts_of(&format!("{HOME}/{path}")).unwrap().mode & 0o777;
    assert_ne!(mode("documents/letter"), 0o600);
    assert_eq!(mode("applications/game/run"), 0o600);
}

/// Two disks in the computer, neither of which can be taken out: a copy
/// there has its name before it is written out.
#[test]
fn a_move_to_two_disks_loses_nothing_when_the_power_goes() {
    const INNER: &str = "/volumes/INNER";
    let mut at = 0;
    loop {
        at += 1;
        let mut computer = computer(1);
        computer.put(INNER, folder());
        computer.attach(INNER, "sdd1", DiskKind::default());
        let items: Vec<Item> = (0..6)
            .map(|number| {
                let into = if number % 2 == 0 { INNER } else { HOME };
                Item::going(format!("{DISK}/{number}"), format!("{into}/{number}"))
            })
            .collect();
        for item in &items {
            computer.put(&item.path, file(&item.path));
        }
        computer.trouble = Some((at, Trouble::Cut));
        let model = Model::new(computer);
        run(&model, &plan(Act::Move), &items, Choice::LeaveOut);
        let Some(cut) = model.cut.lock().unwrap().take() else { break };
        for item in &items {
            let whole = file(&item.path);
            let is_at = |path: &str| cut.what(path) == Some(&whole);
            assert!(is_at(&item.path) || item.to.as_deref().is_some_and(is_at), "{at}: {item:?}");
        }
    }
}
