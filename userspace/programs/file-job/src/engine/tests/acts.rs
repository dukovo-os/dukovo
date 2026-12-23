// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each act once, where nothing goes wrong.

use file_work::trash::Info;

use super::*;
use crate::files::Files;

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
    assert!(matches!(&came.steps[..], [Step::Made { path, .. }] if path == "/volumes/DISK/photos"));
    let back = undo(&model, came.steps);
    assert_eq!((back.left, model.now().tree()), (Vec::new(), before));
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
    let row = Left { path: "/users/dana/old/theirs/x".into(), to: None, why: Why::Denied };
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
