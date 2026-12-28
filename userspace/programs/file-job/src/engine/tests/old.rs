// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When an old file goes and when it stays: on drives that number their
//! files in ways of their own, with others at work meanwhile, and where a
//! drive does not take what was written.

use file_work::places::Keeper;
use file_work::trash::Info;

use super::chance::contents;
use super::*;
use crate::engine::DEPTH_MAX;

const INNER: &str = "/volumes/INNER";
const OTHER_WAY: &str = "/network/nas.local";
/// A shared folder of the other computer.
const SHARE: &str = "/network/nas/to";
const THEIRS: &str = "what a colleague saved meanwhile";

/// Runs the job with somebody else's work at each of its calls in turn, and
/// has `check` look at what came of it.
fn at_each_call(
    computer: &Computer,
    plan: &Plan,
    items: &[Item],
    choice: Choice,
    trouble: Trouble,
    mut check: impl FnMut(u64, &Model, &Came),
) {
    for at in 1.. {
        let mut computer = computer.clone();
        computer.trouble = Some((at, trouble));
        let model = Model::new(computer);
        let mut starter = Starter::new(&model, choice);
        Job::new(&model, &mut starter, plan).run(items, Vec::new());
        if !model.now().came {
            assert!(at > 10, "the job is longer");
            return;
        }
        check(at, &model, &Came::of(starter.said));
    }
}

fn left(came: &Came) -> Vec<(&str, Why)> {
    came.left.iter().map(|left| (&*left.path, left.why.clone())).collect()
}

fn holds(model: &Model, text: &str) -> bool {
    contents(&model.now().everything()).contains(text.as_bytes())
}

/// More files than another computer keeps the numbers of.
#[test]
fn a_large_folder_leaves_another_computer_whole() {
    let mut computer = computer(1);
    for number in 0..40 {
        computer.put(&format!("{NAS}/trip/{number:02}"), file(&format!("photo {number}")));
    }
    let model = Model::new(computer);
    let items = [Item::going(format!("{NAS}/trip"), format!("{HOME}/trip"))];
    let came = run(&model, &plan(Act::Move), &items, Choice::LeaveOut);
    assert_eq!((left(&came), list(&model, NAS)), (vec![], vec![]));
    assert_eq!(list(&model, HOME).len(), 41);
}

#[test]
fn many_names_that_were_taken_on_another_computer_are_asked_about_once() {
    let mut computer = computer(1);
    let mut items = Vec::new();
    for number in 0..30 {
        let (from, to) = (format!("{SHARE}/{number}"), format!("{HOME}/{number}"));
        computer.put(&from, file(&format!("one {number}")));
        computer.put(&to, file(&format!("the other {number}")));
        let (from, to) = if number % 2 == 0 { (from, to) } else { (to, from) };
        let seen = Some(computer.facts_of(&from).unwrap().seen);
        items.push(Item { seen, ..Item::going(from, to) });
    }
    let model = Model::new(computer);
    let came = run(&model, &plan(Act::Move), &items, Choice::Replace);
    assert_eq!((left(&came), came.asked()), (vec![], 1));
    assert!(items.iter().all(|item| model.now().look(&item.path).is_none()));
}

#[test]
fn a_file_that_ends_before_its_size_does_not_go() {
    let mut computer = computer(1);
    computer.put(&format!("{SHARE}/a"), file("all of its content"));
    computer.cut_short = Some(b"all of its content".to_vec());
    let model = Model::new(computer);
    let items = [Item::going(format!("{SHARE}/a"), format!("{HOME}/a"))];
    let came = run(&model, &plan(Act::Move), &items, Choice::LeaveOut);
    assert_eq!(left(&came), [("/network/nas/to/a", Why::Changed)]);
    assert_eq!((list(&model, SHARE).len(), list(&model, HOME).len()), (1, 0));
}

/// A colleague saves the file, if there is one.
fn save_theirs(computer: &mut Computer) {
    if computer.look("/network/nas/to/a").is_some() {
        computer.write_new("/network/nas/to/a", THEIRS.into());
        computer.others.wrote.insert(THEIRS.into());
    }
}

fn was_shown(came: &Came, size: usize) -> bool {
    came.said.iter().any(|report| match report {
        Report::Clashes { rows, .. } => rows.iter().any(|row| row.to.size == size as u64),
        _ => false,
    })
}

/// The list that the other computer gave still shows the file as it was.
#[test]
fn a_file_that_was_saved_on_another_computer_does_not_go_by_an_old_list() {
    let mut computer = computer(1);
    computer.keeps_list = true;
    computer.put(&format!("{SHARE}/a"), file("on the other one"));
    let items = [Item::going(format!("{SHARE}/a"), format!("{HOME}/a"))];
    let trouble = Trouble::Does(save_theirs);
    let plan = plan(Act::Move);
    let mut lost = Vec::new();
    at_each_call(&computer, &plan, &items, Choice::LeaveOut, trouble, |at, model, _| {
        if !model.now().others.wrote.is_empty() && !holds(model, THEIRS) {
            lost.push(at);
        }
    });
    // Nothing can be asked between the last look and the call that removes
    // the file.
    assert!(lost.len() <= 1, "{lost:?}");
}

/// FAT and its like number a file by where its name is, so it has another
/// number once it has another name.
#[test]
fn what_got_another_place_on_a_stick_comes_back() {
    let at = |name: &str| format!("{STICK}/{name}");
    let mut computer = computer(1);
    for (name, text) in [("a.txt", "one"), ("in/b.txt", "two"), ("c.txt", "three")] {
        computer.put(&at(name), file(text));
    }
    computer.put(&at("in/a.txt"), file("the one that was there"));
    let before = computer.tree();
    let going = |from: &str, to: &str| vec![Item::going(at(from), at(to))];
    for (act, items) in [
        (Act::Rename, going("a.txt", "z.txt")),
        (Act::Move, going("c.txt", "in/c.txt")),
        (Act::Move, going("a.txt", "in/a.txt")),
        (Act::Move, going("in", "out")),
        (Act::Trash, vec![Item::new(at("a.txt")), Item::new(at("in"))]),
    ] {
        let model = Model::new(computer.clone());
        let came = run(&model, &plan(act.clone()), &items, Choice::Replace);
        let done = model.now().tree();
        assert!(came.left.is_empty() && done != before, "{act:?}");
        let back = undo(&model, came.steps);
        assert_eq!((left(&back), model.now().tree() == before), (vec![], true), "{act:?}");
        let again = undo(&model, back.steps);
        assert_eq!((left(&again), model.now().tree() == done), (vec![], true), "{act:?}");
    }
}

/// A network folder has no Trash: what is replaced there is what the person
/// was shown, or they are asked again.
#[test]
fn nothing_is_replaced_for_good_that_was_not_shown() {
    let items = [Item::going(format!("{HOME}/a"), format!("{SHARE}/a"))];
    let mut computer = computer(1);
    computer.put(&items[0].path, file("a new one that takes some time to copy"));
    computer.put(&format!("{SHARE}/a"), file("old"));
    let trouble = Trouble::Does(save_theirs);
    for (act, keeps_list) in [(Act::Copy, false), (Act::Move, false), (Act::Move, true)] {
        computer.keeps_list = keeps_list;
        let plan = plan(act);
        let mut lost = Vec::new();
        at_each_call(&computer, &plan, &items, Choice::Replace, trouble, |at, model, came| {
            let is_written = !model.now().others.wrote.is_empty();
            let is_kept = holds(model, THEIRS) || was_shown(came, THEIRS.len());
            if is_written && !is_kept && !(keeps_list && came.asked() > 1) {
                lost.push(at);
            }
        });
        // Nothing can be asked between the last look and the call that
        // removes the file.
        assert!(lost.len() <= 1, "{:?}: {lost:?}", plan.act);
    }
}

/// The same of a folder that a file takes the place of.
#[test]
fn what_comes_into_a_folder_that_is_replaced_for_good_is_not_lost() {
    let items = [Item::going(format!("{HOME}/a"), format!("{SHARE}/a"))];
    let mut computer = computer(1);
    computer.put(&items[0].path, file("a new one that takes some time to copy"));
    computer.put(&format!("{SHARE}/a/deep/old"), file("old"));
    let put_theirs = |computer: &mut Computer| {
        if computer.look("/network/nas/to/a/deep").is_some() {
            computer.put("/network/nas/to/a/deep/new", file(THEIRS));
            computer.others.wrote.insert(THEIRS.into());
        }
    };
    let plan = plan(Act::Copy);
    let trouble = Trouble::Does(put_theirs);
    let mut lost = Vec::new();
    let mut asked = 0;
    at_each_call(&computer, &plan, &items, Choice::Replace, trouble, |at, model, came| {
        let is_written = !model.now().others.wrote.is_empty();
        if is_written && !holds(model, THEIRS) && came.asked() < 2 {
            lost.push(at);
        }
        asked += u32::from(came.asked() > 1);
    });
    // What comes before the person is asked was shown to them. While the
    // folder goes, nothing more can be asked of what is read by then.
    assert!(asked > 30 && lost.iter().filter(|at| **at > 30).count() < 10, "{lost:?}");
}

/// Nor can the person have been shown all of it.
#[test]
fn a_folder_that_cannot_be_looked_at_whole_is_not_replaced_for_good() {
    let mut computer = computer(1);
    computer.put(&format!("{HOME}/a"), file("new"));
    let deep = format!("{SHARE}/a{}/old", "/in".repeat(DEPTH_MAX));
    computer.put(&deep, file("old"));
    let model = Model::new(computer);
    let items = [Item::going(format!("{HOME}/a"), format!("{SHARE}/a"))];
    let came = run(&model, &plan(Act::Copy), &items, Choice::Replace);
    assert_eq!(left(&came), [(&*items[0].path, Why::Unreadable)]);
    assert!(model.now().look(&deep).is_some());
}

/// Neither disk can be taken out, so a copy has its name before anything is
/// written out.
#[test]
fn each_file_whose_copy_was_not_written_out_is_named() {
    let mut computer = computer(1);
    computer.put(INNER, folder());
    computer.attach(INNER, "sdd1", DiskKind::default());
    let mut items = Vec::new();
    for number in 0..7 {
        let from = format!("{HOME}/{number}/file");
        computer.put(&from, file(&format!("the file {number}")));
        items.push(Item::going(format!("{HOME}/{number}"), format!("{INNER}/{number}")));
    }
    let plan = plan(Act::Move);
    // What found no room is not written by a second try either.
    for error in [libc::EIO, libc::ENOSPC] {
        let mut most = 0;
        let trouble = Trouble::Fails(error);
        at_each_call(&computer, &plan, &items, Choice::LeaveOut, trouble, |at, model, came| {
            let stays = |item: &&Item| model.now().look(&item.path).is_some();
            let stay: Vec<&Item> = items.iter().filter(stays).collect();
            for item in &stay {
                let is_of = |left: &&Left| file_work::is_in(&left.path, &item.path);
                assert_eq!(came.left.iter().filter(is_of).count(), 1, "at {at}: {}", item.path);
            }
            // A folder and the file in it. One that has its copy and could not
            // go counts.
            let has_copies = came.left.iter().any(|left| left.to.is_none());
            assert!(
                has_copies || came.ended.done <= 2 * (items.len() - stay.len()) as u64 + 1,
                "at {at}"
            );
            most = most.max(stay.len());
        });
        assert!(most >= 3, "all that waited stay, not {most}");
    }
}

/// Two ways lead to one folder of another computer, which nothing tells: the
/// file at the other end of a move is the file itself.
#[test]
fn a_move_between_two_ways_to_one_folder_loses_nothing() {
    let mut computer = computer(1);
    computer.put(OTHER_WAY, folder());
    computer.attach_again(OTHER_WAY, NAS);
    for (path, text) in [("a", "one"), ("in/b", "another"), ("in/c", "a third")] {
        computer.put(&format!("{NAS}/{path}"), file(text));
    }
    let whole = contents(&computer.everything());
    let items =
        ["a", "in"].map(|name| Item::going(format!("{NAS}/{name}"), format!("{OTHER_WAY}/{name}")));
    let choices = [Choice::LeaveOut, Choice::KeepBoth, Choice::Replace, Choice::ReplaceOlder];
    let troubles = [
        Trouble::Gone(4),
        Trouble::Fails(libc::ETIMEDOUT),
        Trouble::Fails(libc::EIO),
        Trouble::Cut,
    ];
    let plan = plan(Act::Move);
    for (choice, trouble) in choices.iter().flat_map(|choice| troubles.map(|it| (*choice, it))) {
        at_each_call(&computer, &plan, &items, choice, trouble, |at, model, _| {
            let when = format!("{choice:?}, {trouble:?} at {at}");
            model.now().put_in();
            assert_eq!(contents(&model.now().everything()), whole, "{when}");
            let Some(mut cut) = model.cut.lock().unwrap().take() else { return };
            cut.put_in();
            let model = Model::new(cut);
            assert!(whole.is_subset(&contents(&model.now().everything())), "{when}, cut");
            let going = Plan { going_on: true, ..plan.clone() };
            run(&model, &going, &items, choice);
            assert_eq!(contents(&model.now().everything()), whole, "{when}, going on");
        });
    }
}

/// The first run copied the file and did not get to take the old one away.
#[test]
fn a_move_to_or_from_another_computer_that_was_cut_off_is_finished() {
    for (from, to) in [(HOME, NAS), (NAS, HOME)] {
        let mut computer = computer(1);
        for folder in [from, to] {
            computer.put(&format!("{folder}/a"), file("one"));
        }
        let model = Model::new(computer);
        let items = [Item::going(format!("{from}/a"), format!("{to}/a"))];
        let going = Plan { going_on: true, ..plan(Act::Move) };
        let came = run(&model, &going, &items, Choice::LeaveOut);
        assert_eq!((left(&came), came.asked()), (vec![], 0));
        let there = [list(&model, from), list(&model, to)];
        assert_eq!(there, [vec![], vec![format!("{to}/a = one")]]);
    }
}

/// Another computer's folder that this one certainly has under no other path.
#[test]
fn a_file_replaces_one_of_another_computer_that_holds_the_same() {
    let mut computer = computer(1);
    for folder in [HOME, SHARE] {
        computer.put(&format!("{folder}/a"), file("one"));
    }
    let model = Model::new(computer);
    let items = [Item::going(format!("{HOME}/a"), format!("{SHARE}/a"))];
    let came = run(&model, &plan(Act::Move), &items, Choice::Replace);
    assert_eq!((left(&came), came.asked()), (vec![], 1));
    let there = [list(&model, HOME), list(&model, SHARE)];
    assert_eq!(there, [vec![], vec![format!("{SHARE}/a = one")]]);
}

/// Another disk is attached in the folder that the files go to.
#[test]
fn a_move_into_a_folder_with_a_disk_in_it_loses_nothing_when_the_power_goes() {
    let mut computer = computer(1);
    computer.put("/things/disk", folder());
    computer.attach("/things/disk", "sdd1", DiskKind::default());
    for name in ["a", "disk/b", "disk/deep/c"] {
        computer.put(&format!("{DISK}/things/{name}"), file(name));
    }
    let whole = contents(&computer.everything());
    let items = [Item::going(format!("{DISK}/things"), "/things")];
    let plan = plan(Act::Move);
    at_each_call(&computer, &plan, &items, Choice::LeaveOut, Trouble::Cut, |at, model, _| {
        let cut = model.cut.lock().unwrap().take().expect("the power went");
        assert!(whole.is_subset(&contents(&cut.everything())), "at {at}");
    });
}

/// A name stands in the way only once the copy is to have it, in a folder
/// that is there already: the answer has all of the old folder go.
#[test]
fn a_folder_goes_though_a_name_in_it_was_taken_at_the_last_moment() {
    let mut computer = computer(1);
    for name in ["a", "b"] {
        computer.put(&format!("{HOME}/in/{name}"), file(name));
    }
    computer.put(&format!("{DISK}/in/other"), file("other"));
    let put_theirs = |computer: &mut Computer| {
        if computer.look("/volumes/DISK/in/a").is_none() {
            computer.put("/volumes/DISK/in/a", file(THEIRS));
        }
    };
    let items = [Item::going(format!("{HOME}/in"), format!("{DISK}/in"))];
    let plan = plan(Act::Move);
    let trouble = Trouble::Does(put_theirs);
    at_each_call(&computer, &plan, &items, Choice::KeepBoth, trouble, |at, model, came| {
        assert_eq!((left(came), list(model, HOME)), (vec![], vec![]), "at {at}");
    });
}

#[test]
fn a_folder_that_stays_for_what_came_into_it_says_so() {
    let mut computer = computer(1);
    computer.put(&format!("{HOME}/in/deep/a"), file("a"));
    computer.put(&format!("{HOME}/in/b"), file("b"));
    let put_theirs = |computer: &mut Computer| {
        if computer.look("/users/dana/in/deep").is_some() {
            computer.put("/users/dana/in/deep/theirs", file(THEIRS));
        }
    };
    let items = [Item::going(format!("{HOME}/in"), format!("{DISK}/in"))];
    let plan = plan(Act::Move);
    let trouble = Trouble::Does(put_theirs);
    at_each_call(&computer, &plan, &items, Choice::LeaveOut, trouble, |at, model, came| {
        let stays = model.now().look("/users/dana/in").is_some();
        let expected: &[_] =
            if stays { &[("/users/dana/in/deep/theirs", Why::Changed)] } else { &[] };
        let is_said = left(came) == expected
            || stays && left(came) == [("/users/dana/in/deep", Why::Changed)];
        assert!(is_said, "at {at}: {:?}", came.left);
    });
}

/// It has two names, and was saved after the first of them was copied.
#[test]
fn the_second_name_of_a_file_has_what_was_in_it_when_its_turn_came() {
    let mut computer = computer(1);
    computer.put(&format!("{HOME}/1"), file("old"));
    computer.add(&format!("{HOME}/1"), &format!("{HOME}/9"));
    for number in 2..9 {
        computer.put(&format!("{HOME}/{number}"), file(&format!("the file {number}")));
    }
    let going = |number| Item::going(format!("{HOME}/{number}"), format!("{SHARED}/{number}"));
    let items: Vec<Item> = (1..10).map(going).collect();
    let write = |computer: &mut Computer| computer.write_new("/users/dana/1", THEIRS.into());
    let is_apart = std::cell::Cell::new(false);
    let plan = plan(Act::Copy);
    let trouble = Trouble::Does(write);
    at_each_call(&computer, &plan, &items, Choice::LeaveOut, trouble, |_, model, _| {
        let is_old = |path: &str| model.now().what(path) == Some(&file("old"));
        is_apart.set(is_apart.get() || is_old("/shared/1") && !is_old("/shared/9"));
    });
    assert!(is_apart.get());
}

#[test]
fn names_that_change_with_each_other_keep_no_name_for_the_meanwhile() {
    let mut computer = computer(1);
    for name in ["a", "b", "c"] {
        computer.put(&format!("{HOME}/{name}"), file(name));
    }
    let at = |name: &str| format!("{HOME}/{name}");
    let items = [("a", "b"), ("b", "c"), ("c", "a")].map(|(of, to)| Item::going(at(of), at(to)));
    let plan = plan(Act::Rename);
    let trouble = Trouble::Fails(libc::EACCES);
    at_each_call(&computer, &plan, &items, Choice::LeaveOut, trouble, |when, model, came| {
        let names: Vec<_> = model.now().tree().into_keys().collect();
        let is_spare = |name: &String| name.contains(" (") && !name.ends_with(" (2)");
        assert!(!names.iter().any(is_spare), "at {when}: {names:?}");
        assert_eq!(names.iter().filter(|name| name.starts_with(HOME)).count(), 4, "at {when}");
        undo(model, came.steps.clone());
        assert_eq!(model.now().what("/users/dana/a"), Some(&file("a")), "at {when}");
    });
}

/// The Trash needs a little room to note where a file was.
#[test]
fn a_file_that_a_full_drive_s_trash_cannot_take_can_go_for_good() {
    let mut computer = computer(1);
    computer.put(&format!("{STICK}/a"), file("a"));
    computer.put(&format!("{STICK}/.Trash-1000/files"), folder());
    computer.put(&format!("{STICK}/.Trash-1000/info"), folder());
    let items = [Item::new(format!("{STICK}/a"))];
    let plan = plan(Act::Trash);
    let trouble = Trouble::Fails(libc::ENOSPC);
    let (mut said, mut held) = (Vec::new(), Vec::new());
    at_each_call(&computer, &plan, &items, Choice::LeaveOut, trouble, |at, model, came| {
        if model.now().look("/volumes/STICK/a").is_some() {
            assert_eq!(left(came), [("/volumes/STICK/a", Why::NoTrash)], "at {at}");
            said.push(at);
        }
        if !came.held().is_empty() {
            held.push(at);
        }
    });
    // Once the Trash was found, only the end holds the job: what is done is
    // written out then.
    let holds = held.iter().filter(|at| **at > said[0]).count();
    assert!(said.len() > 10 && holds <= 1, "{said:?}, {held:?}");
}

#[test]
fn an_emptied_trash_keeps_what_another_job_has_on_its_way_there() {
    let bin = format!("{HOME}/.local/share/Trash");
    let mut computer = computer(1);
    computer.put(&format!("{bin}/info"), folder());
    let part = format!("{bin}/files/{}", file_work::names::part("a", 7, 7));
    computer.put(&part, file("on its way"));
    computer.put(&format!("{bin}/files/b"), file("thrown away"));
    let model = Model::new(computer);
    let came = run(&model, &plan(Act::Empty), &[], Choice::LeaveOut);
    assert_eq!((left(&came), came.ended.done), (vec![], 1));
    assert!(model.now().look(&part).is_some());
}

#[test]
fn a_file_with_the_name_of_a_part_that_was_thrown_away_is_listed_and_emptied() {
    let mut computer = computer(1);
    let own = format!("{HOME}/{}", file_work::names::part("a", 7, 7));
    computer.put(&own, file("the person's own"));
    let model = Model::new(computer);
    let trash = plan(Act::Trash);
    assert_eq!(left(&run(&model, &trash, &[Item::new(&*own)], Choice::LeaveOut)), []);
    let mut listed = Vec::new();
    let bins = crate::bins::all(&model, &trash.person);
    crate::bins::trashed(&model, &bins, |row, _| listed.push(row.from));
    assert_eq!(listed, [Some(own)]);
    let came = run(&model, &plan(Act::Empty), &[], Choice::LeaveOut);
    assert_eq!((left(&came), came.ended.done), (vec![], 1));
}

/// What a Trash notes of a file is no leave to go to every place.
#[test]
fn nothing_is_put_back_where_only_a_program_puts_something() {
    let bin = format!("{HOME}/.local/share/Trash");
    let mut computer = computer(1);
    computer.put("/system/programs", folder());
    computer.put(&format!("{bin}/files/a"), file("a"));
    let info = Info { path: "/system/programs/a".into(), when: "2026-12-23T10:00:00".into() };
    computer.put(&format!("{bin}/info/a.trashinfo"), file(&info.to_text()));
    let model = Model::new(computer);
    let items = [Item::new(format!("{bin}/files/a"))];
    let came = run(&model, &plan(Act::PutBack), &items, Choice::LeaveOut);
    assert_eq!(left(&came), [(&*items[0].path, Why::Kept(Keeper::System))]);
    assert!(model.now().look("/system/programs/a").is_none());
}

/// The drive fails as the last of it is written out, after somebody stopped
/// the job.
#[test]
fn a_job_that_is_stopped_says_that_its_drive_failed() {
    let mut computer = computer(1);
    for number in 0..8 {
        computer.put(&format!("{HOME}/{number}"), file(&format!("the file {number}")));
    }
    let going = |number| Item::going(format!("{HOME}/{number}"), format!("{DISK}/{number}"));
    let items: Vec<Item> = (0..8).map(going).collect();
    let says_so = |stop, fail| {
        let mut computer = computer.clone();
        computer.trouble = Some((fail, Trouble::Fails(libc::EIO)));
        let model = Model::new(computer);
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        starter.says = Some((stop, Word::Stop));
        Job::new(&model, &mut starter, &plan(Act::Copy)).run(&items, Vec::new());
        let came = Came::of(starter.said);
        came.ended.how == How::Stopped && left(&came) == [(DISK, Why::Unreadable)]
    };
    assert!((40..80).any(|stop| (stop..stop + 30).any(|fail| says_so(stop, fail))));
}

/// What was copied goes to the Trash when that is undone, but not what
/// somebody did in it since.
#[test]
fn a_folder_that_somebody_worked_in_stays_when_its_copy_is_undone() {
    for to in [DISK, STICK, SHARED] {
        let mut computer = computer(1);
        for name in ["a", "deep/b"] {
            computer.put(&format!("{HOME}/in/{name}"), file(name));
        }
        let model = Model::new(computer);
        let items = [Item::going(format!("{HOME}/in"), format!("{to}/in"))];
        let came = run(&model, &plan(Act::Copy), &items, Choice::LeaveOut);
        let done = Model::new(model.now().clone());
        // FAT keeps its times to two seconds.
        (0..3).for_each(|_| _ = done.now().tick());
        done.now().write_new(&format!("{to}/in/deep/b"), THEIRS.into());
        let back = undo(&done, came.steps.clone());
        assert_eq!(left(&back), [(&*format!("{to}/in/deep/b"), Why::Changed)]);
        assert_eq!(back.rest, came.steps);
        assert!(done.now().what(&format!("{to}/in/a")).is_some());
        let back = undo(&model, came.steps);
        assert_eq!((left(&back), list(&model, to)), (vec![], vec![]), "{to}");
    }
}

/// What was done right before the power went is not said yet, but all before
/// that is. A job with a ledger says each step with its entry.
#[test]
fn an_undo_after_a_job_went_on_takes_back_what_both_runs_did() {
    const LEDGER: &str = "/users/dana/ledgers/one";
    let mut computer = computer(1);
    computer.put("/users/dana/out", folder());
    computer.put("/users/dana/ledgers", folder());
    let mut items = Vec::new();
    for number in 0..40 {
        let from = format!("{HOME}/in/{number}");
        computer.put(&from, file(&format!("the file {number}")));
        items.push(Item::going(from, format!("{HOME}/out/{number}")));
    }
    let before = list(&Model::new(computer.clone()), "/users/dana/in");
    for (ledger, most) in [(Some(LEDGER.to_owned()), 0), (None, 20)] {
        let plan = Plan { ledger, ..plan(Act::Move) };
        for at in (1..).step_by(7) {
            let mut computer = computer.clone();
            computer.trouble = Some((at, Trouble::Cut));
            let model = Model::new(computer);
            let mut starter = Starter::new(&model, Choice::LeaveOut);
            Job::new(&model, &mut starter, &plan).run(&items, Vec::new());
            let Some(cut) = model.cut.lock().unwrap().take() else { break };
            let model = Model::new(cut);
            let going = Plan { going_on: true, ..plan.clone() };
            let came = run(&model, &going, &items, Choice::LeaveOut);
            undo(&model, [starter.noted, came.steps].concat());
            let back = list(&model, "/users/dana/in");
            let missing = before.iter().filter(|path| !back.contains(path)).count();
            assert!(missing <= most, "cut at {at}: {missing} are not back");
        }
    }
}

/// One folder can take as long as many files.
#[test]
fn an_undo_after_a_folder_was_copied_in_two_runs_takes_it_back() {
    let mut computer = computer(1);
    computer.put("/users/dana/out", folder());
    for number in 0..80 {
        let path = format!("{HOME}/in/{}/{number}", number / 10);
        computer.put(&path, file(&format!("the file {number}")));
    }
    let items = [Item::going(format!("{HOME}/in"), format!("{HOME}/out/in"))];
    let plan = plan(Act::Copy);
    for at in (1..).step_by(7) {
        let mut computer = computer.clone();
        computer.trouble = Some((at, Trouble::Cut));
        let model = Model::new(computer);
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        Job::new(&model, &mut starter, &plan).run(&items, Vec::new());
        let Some(cut) = model.cut.lock().unwrap().take() else { break };
        let model = Model::new(cut);
        let going = Plan { going_on: true, ..plan.clone() };
        let came = run(&model, &going, &items, Choice::LeaveOut);
        let steps = [starter.noted, came.steps].concat();
        assert!(steps.len() < 120, "cut at {at}: {} steps", steps.len());
        undo(&model, steps);
        let stay = list(&model, "/users/dana/out").len();
        assert!(stay <= 20, "cut at {at}: {stay} files stay");
        assert_eq!(list(&model, "/users/dana/in").len(), 88, "cut at {at}");
    }
}
