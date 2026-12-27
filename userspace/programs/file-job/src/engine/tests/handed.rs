// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What comes into a shared folder is for the people whom that is shared
//! with, and has its old rights again when it goes back.

use acl::{Acl, Tag};
use file_work::plan::Moment;

use super::chance::{Case, case, many, rights, shared_with, some_call};
use super::root::as_root;
use super::*;
use crate::files::Lists;

const OURS: &str = "/shared/ours";
const DEEP: &str = "/shared/deep";

/// The people of [`OURS`]: a neighbor may change all in it.
const NEIGHBOR: u32 = 1001;

/// A computer with a folder that is shared, and one beside it that is not
/// and holds files with one name each and these modes.
fn shared(files: &[(&str, u32)]) -> Computer {
    let mut computer = computer(1);
    computer.put(OURS, folder());
    computer.give(OURS, (1000, 1000), 0o770);
    let list = shared_with(NEIGHBOR);
    computer.give_lists(OURS, Lists { access: Some(list.clone()), inherited: Some(list) });
    computer.put(DEEP, folder());
    computer.give(DEEP, (1000, 1000), 0o700);
    for &(name, mode) in files {
        let path = format!("{DEEP}/{name}");
        computer.put(&path, file(name));
        computer.give(&path, (1000, 1000), mode);
    }
    computer
}

/// What the neighbor may do with the file at `path`, by its access list.
fn neighbors(model: &Model, path: &str) -> u8 {
    let lists = model.now().lists_of(path).unwrap_or_else(|| panic!("{path} is there"));
    let Some(list) = lists.access.and_then(|list| Acl::from_value(&list)) else { return 0 };
    let entry = list.get(Tag::User, NEIGHBOR).map_or(0, |entry| entry.perm);
    entry & list.mask().unwrap_or(7)
}

fn mode(model: &Model, path: &str) -> u32 {
    model.now().facts_of(path).unwrap().mode
}

const FILES: [(&str, u32); 3] = [("in/letter", 0o600), ("in/more/tool", 0o755), ("in/old", 0o400)];

/// A folder comes into a shared one: by a copy and a move, on its drive and
/// from another.
#[test]
fn what_comes_into_a_shared_folder_is_for_its_people() {
    for (act, from) in [
        (Act::Copy, DEEP.to_owned()),
        (Act::Move, DEEP.to_owned()),
        (Act::Copy, format!("{DISK}/deep")),
        (Act::Move, format!("{DISK}/deep")),
    ] {
        let mut computer = shared(&FILES);
        for (name, mode) in FILES {
            let path = format!("{DISK}/deep/{name}");
            computer.put(&path, file(name));
            computer.give(&path, (1000, 1000), mode);
        }
        let model = Model::new(computer);
        let tree = model.now().tree();
        let had = rights(&model.now());
        let items = [Item::going(format!("{from}/in"), format!("{OURS}/in"))];
        let came = run(&model, &plan(act.clone()), &items, Choice::LeaveOut);
        assert_eq!(came.left, [], "{act:?} {from}");
        // They have what the folder gives and its owner had: nobody changes
        // what was only to be read, and a program runs.
        for (name, theirs, all) in [
            ("in", 7, 0o770),
            ("in/letter", 6, 0o660),
            ("in/more/tool", 7, 0o770),
            ("in/old", 4, 0o440),
        ] {
            let path = format!("{OURS}/{name}");
            let now = (neighbors(&model, &path), mode(&model, &path));
            assert_eq!(now, (theirs, all), "{act:?} {from}: {name}");
        }
        let inherited = model.now().lists_of(&format!("{OURS}/in/more")).unwrap().inherited;
        assert_eq!(inherited, Some(shared_with(NEIGHBOR)), "what is made in it later is too");
        let back = undo(&model, came.steps);
        assert_eq!((back.left, model.now().tree()), (Vec::new(), tree), "{act:?} {from}");
        assert_eq!(rights(&model.now()), had, "{act:?} {from}");
    }
}

#[test]
fn what_was_closed_in_a_shared_folder_stays_closed_there() {
    let mut computer = shared(&[]);
    let list = shared_with(NEIGHBOR);
    computer.put(&format!("{OURS}/mine"), file("mine"));
    computer.give(&format!("{OURS}/mine"), (1000, 1000), 0o600);
    computer.put(&format!("{OURS}/one"), folder());
    let lists = Lists { access: Some(list.clone()), inherited: Some(list) };
    computer.give_lists(&format!("{OURS}/one"), lists);
    let model = Model::new(computer);
    let mine = format!("{OURS}/mine");
    for (act, from, to) in [
        (Act::Copy, "mine", "mine 2"),
        (Act::Copy, "mine", "one/mine"),
        (Act::Rename, "mine 2", "mine 3"),
        (Act::Move, "mine 3", "one/mine 3"),
    ] {
        let to = format!("{OURS}/{to}");
        let items = [Item::going(format!("{OURS}/{from}"), to.as_str())];
        let came = run(&model, &plan(act.clone()), &items, Choice::LeaveOut);
        assert_eq!((came.left, neighbors(&model, &to), mode(&model, &to)), (vec![], 0, 0o600));
        let own = model.now().lists_of(&mine);
        assert_eq!(model.now().lists_of(&to), own, "{act:?} {to}");
    }
}

#[test]
fn what_leaves_a_shared_folder_keeps_what_it_had() {
    let model = Model::new(shared(&[("a", 0o640)]));
    let (a, ours, out) = (format!("{DEEP}/a"), format!("{OURS}/a"), format!("{DEEP}/out"));
    run(&model, &plan(Act::Move), &[Item::going(a, ours.as_str())], Choice::LeaveOut);
    let had = (mode(&model, &ours), model.now().lists_of(&ours));
    assert_eq!(neighbors(&model, &ours), 6);
    run(&model, &plan(Act::Move), &[Item::going(ours, out.as_str())], Choice::LeaveOut);
    assert_eq!((mode(&model, &out), model.now().lists_of(&out)), had);
}

/// Only its owner says who may use a file, and nothing is changed of one
/// that does not go.
#[test]
fn a_file_of_another_person_or_with_a_taken_name_keeps_its_rights() {
    let mut computer = shared(&[("theirs", 0o604), ("taken", 0o600)]);
    computer.give(&format!("{DEEP}/theirs"), (1002, 1002), 0o604);
    computer.put(&format!("{OURS}/taken"), file("another"));
    let model = Model::new(computer);
    let had = rights(&model.now());
    let items = ["theirs", "taken"]
        .map(|name| Item::going(format!("{DEEP}/{name}"), format!("{OURS}/{name}")));
    let came = run(&model, &plan(Act::Move), &items, Choice::LeaveOut);
    let theirs = format!("{OURS}/theirs");
    assert_eq!((mode(&model, &theirs), neighbors(&model, &theirs)), (0o604, 0));
    let taken = format!("{DEEP}/taken");
    assert_eq!(rights(&model.now())[&taken], had[&taken]);
    let is_of_rights = |step: &Step| matches!(step, Step::Rights { .. });
    assert!(!came.steps.iter().any(is_of_rights), "{:?}", came.steps);
}

/// What an administrator puts there belongs to whoever has the folder, and
/// is for its people as well, within the folder that it comes from too.
#[test]
fn what_root_puts_into_a_shared_folder_is_for_its_people() {
    let mut computer = shared(&[("a", 0o640)]);
    computer.give(&format!("{DEEP}/a"), (0, 0), 0o640);
    computer.put(&format!("{OURS}/b"), file("b"));
    computer.give(&format!("{OURS}/b"), (0, 0), 0o600);
    let model = Model::new(computer);
    let plan = Plan { as_of: Some(Moment(i64::MAX, 0)), ..plan(Act::Copy) };
    let items = [
        Item::going(format!("{DEEP}/a"), format!("{OURS}/a")),
        Item::going(format!("{OURS}/b"), format!("{OURS}/b 2")),
    ];
    assert_eq!(run(&model, &plan, &items, Choice::LeaveOut).left, []);
    for name in ["a", "b 2"] {
        let path = format!("{OURS}/{name}");
        assert_eq!(model.now().facts_of(&path).unwrap().owner, (1000, 1000), "{name}");
        assert_eq!((neighbors(&model, &path), mode(&model, &path)), (6, 0o660), "{name}");
    }
}

/// Wherever a move into a shared folder is cut off, what it said so far is
/// enough to give each file that is still at its old place its old rights,
/// and to go on.
#[test]
fn a_move_that_was_cut_off_can_give_all_rights_back() {
    many(5_000, |seed| {
        let (at, _) = some_call(seed);
        let Case { mut computer, plan, items, .. } = case(seed);
        if plan.as_of.is_some() || plan.act != Act::Move {
            return;
        }
        let had = rights(&computer);
        computer.trouble = Some((at, Trouble::Cut));
        let model = Model::new(computer);
        let mut starter = Starter::new(&model, Choice::KeepBoth);
        Job::new(&model, &mut starter, &plan).run(&items, Vec::new());
        let Some(cut) = model.cut.lock().unwrap().take() else { return };
        let noted = starter.noted;
        let check = |model: &Model, what: &str| {
            let left = rights(&model.now());
            for (path, now) in left {
                let is_old = had.get(&path).filter(|_| !file_work::is_in(&path, OURS));
                assert!(is_old.is_none_or(|old| *old == now), "{seed}: {what}: {path}");
            }
        };
        let stopped = Model::new(cut.clone());
        undo(&stopped, noted.clone());
        check(&stopped, "undone after the cut");
        let model = Model::new(cut);
        let came = run(&model, &Plan { going_on: true, ..plan }, &items, Choice::KeepBoth);
        undo(&model, [noted, came.steps].concat());
        check(&model, "undone after it went on");
    });
}

/// A stick keeps no rights: what comes from one has those of a new file.
#[test]
fn what_comes_from_a_stick_is_as_if_it_was_made_there() {
    for (act, is_roots) in [(Act::Copy, false), (Act::Move, false), (Act::Copy, true)] {
        let mut computer = shared(&[]);
        let from = |to: &str| format!("{STICK}{to}/in");
        for to in [OURS, DEEP] {
            computer.put(&format!("{}/letter", from(to)), file("letter"));
        }
        let model = Model::new(computer);
        let plan = if is_roots { as_root(&model, act.clone()) } else { plan(act.clone()) };
        let items = [OURS, DEEP].map(|to| Item::going(from(to), format!("{to}/in")));
        let came = run(&model, &plan, &items, Choice::LeaveOut);
        assert_eq!(came.left, [], "{act:?}");
        let what = format!("{act:?}, as root: {is_roots}");
        assert_eq!(mode(&model, &format!("{DEEP}/in")), 0o755, "{what}");
        assert_eq!(mode(&model, &format!("{DEEP}/in/letter")), 0o644, "{what}");
        assert_eq!(mode(&model, &format!("{OURS}/in")), 0o770, "{what}");
        assert_eq!(mode(&model, &format!("{OURS}/in/letter")), 0o660, "{what}");
        assert_eq!(neighbors(&model, &format!("{OURS}/in")), 7, "{what}");
        assert_eq!(neighbors(&model, &format!("{OURS}/in/letter")), 6, "{what}");
    }
}
