// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ledger of a job says that a file came only when it did, and a move
//! takes away no file that the ledger does not say it of: at whatever moment
//! the power goes, a drive goes, a call fails or the person stops the job.

use std::collections::BTreeSet;

use super::*;

const LEDGER: &str = "/users/dana/.local/state/files/ledgers/photos";
const COUNT: usize = 7;
/// A second disk in the computer: what is copied there is not written out
/// before it gets its name, nor when the home is.
const INNER: &str = "/volumes/INNER";
/// The number of the phone's drive in [`Computer::disks`].
const PHONE: usize = 3;

/// Photos on something that is plugged in.
fn with_photos() -> Computer {
    let mut computer = computer(1);
    for path in [".local", ".local/state", ".local/state/files", "Pictures"] {
        computer.put(&format!("{HOME}/{path}"), folder());
    }
    computer.put(INNER, folder());
    computer.attach(INNER, "sdd1", DiskKind::default());
    for number in 0..COUNT {
        computer.put(&from(number), content(number));
    }
    computer
}

fn from(number: usize) -> String {
    format!("{DISK}/{number}.jpg")
}

fn content(number: usize) -> What {
    file(&format!("photo {number}"))
}

fn items(into: &str) -> Vec<Item> {
    let item = |number| Item {
        free: true,
        entry: Some(format!("entry {number}")),
        ..Item::going(from(number), format!("{into}/{number}.jpg"))
    };
    (0..COUNT).map(item).collect()
}

fn with_ledger(act: Act) -> Plan {
    Plan { ledger: Some(LEDGER.into()), ..plan(act) }
}

/// The photos that the ledger has.
fn entered(computer: &Computer) -> BTreeSet<usize> {
    let Some(What::File(text)) = computer.what(LEDGER) else { return BTreeSet::new() };
    let text = String::from_utf8(text.clone()).unwrap();
    text.lines().filter_map(|line| line.strip_prefix("entry ")?.parse().ok()).collect()
}

/// Whether the photo is whole in `into`.
fn is_there(computer: &Computer, into: &str, number: usize) -> bool {
    computer.what(&format!("{into}/{number}.jpg")) == Some(&content(number))
}

fn check(computer: &Computer, act: &Act, into: &str, when: &str) {
    let entered = entered(computer);
    for number in 0..COUNT {
        let (is_there, is_entered) = (is_there(computer, into, number), entered.contains(&number));
        assert!(is_there || !is_entered, "{act:?} {into} {when}: {number} did not come");
        let is_gone = computer.what(&from(number)).is_none();
        assert!(is_entered || !is_gone, "{act:?} {into} {when}: {number} went without a word");
    }
}

/// Runs both acts to both disks, with what `trouble` and `says` give for one
/// call after the other, until the jobs end before it. `then` gets what each
/// left.
fn at_each_call(
    trouble: impl Fn(u64) -> Option<Trouble>,
    says: impl Fn(u64) -> Option<Word>,
    then: impl Fn(&Model, &Came, (&Act, &str, &str)),
) {
    for act in [Act::Copy, Act::Move] {
        for into in [&format!("{HOME}/Pictures"), INNER, STICK] {
            let mut calls = 0;
            let mut at = 0;
            while at <= calls {
                at += 1;
                let mut computer = with_photos();
                computer.trouble = trouble(at).map(|trouble| (at, trouble));
                let model = Model::new(computer);
                let mut starter = Starter::new(&model, Choice::LeaveOut);
                starter.says = says(at).map(|word| (at, word));
                let plan = Plan { check: true, ..with_ledger(act.clone()) };
                Job::new(&model, &mut starter, &plan).run(&items(into), Vec::new());
                calls = model.now().calls;
                then(&model, &Came::of(starter.said), (&act, into, &format!("at call {at}")));
            }
        }
    }
}

#[test]
fn each_photo_that_came_is_in_the_ledger() {
    let nothing = |_: u64| None;
    at_each_call(
        nothing,
        |_| None,
        |model, _, (act, into, when)| {
            let computer = model.now();
            check(&computer, act, into, when);
            assert_eq!(entered(&computer).len(), COUNT);
            let left = (0..COUNT).filter(|&number| computer.what(&from(number)).is_some()).count();
            assert_eq!(left, if *act == Act::Move { 0 } else { COUNT });
        },
    );
}

#[test]
fn a_power_cut_leaves_no_entry_too_many_and_the_job_goes_on() {
    let cut = |_: u64| Some(Trouble::Cut);
    at_each_call(
        cut,
        |_| None,
        |model, _, (act, into, when)| {
            let Some(cut) = model.cut.lock().unwrap().take() else { return };
            check(&cut, act, into, when);
            let model = Model::new(cut);
            let plan = Plan { going_on: true, check: true, ..with_ledger(act.clone()) };
            run(&model, &plan, &items(into), Choice::LeaveOut);
            let computer = model.now();
            check(&computer, act, into, when);
            assert_eq!(entered(&computer).len(), COUNT, "{act:?} {into} {when}");
            let there = list_names(&computer, into);
            assert_eq!(there.len(), COUNT, "{act:?} {into} {when}: {there:?}");
        },
    );
}

fn list_names(computer: &Computer, folder: &str) -> Vec<String> {
    match computer.what(folder) {
        Some(What::Folder(names)) => names.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

#[test]
fn neither_does_an_error_a_drive_that_goes_or_a_stop() {
    let errors = [libc::EIO, libc::ENOSPC, libc::EACCES];
    for error in errors {
        let fails = move |_: u64| Some(Trouble::Fails(error));
        at_each_call(
            fails,
            |_| None,
            |model, _, (act, into, when)| {
                check(&model.now(), act, into, &format!("{when}, error {error}"));
            },
        );
    }
    let gone = |_: u64| Some(Trouble::Gone(PHONE));
    at_each_call(
        gone,
        |_| None,
        |model, came, (act, into, when)| {
            let mut computer = model.now();
            // The job did not miss it if it went before the first look at it.
            computer.put_in();
            check(&computer, act, into, when);
            let count = entered(&computer).len() + came.left.len();
            assert_eq!(count, COUNT, "{act:?} {into} {when}: {:?}", came.left);
        },
    );
    at_each_call(
        |_| None,
        |_| Some(Word::Stop),
        |model, _, (act, into, when)| {
            let computer = model.now();
            check(&computer, act, into, when);
            for number in 0..COUNT {
                let is_entered = entered(&computer).contains(&number);
                assert_eq!(is_entered, is_there(&computer, into, number), "{act:?} {into} {when}");
            }
        },
    );
}

#[test]
fn without_a_ledger_the_old_files_stay_and_say_why() {
    let mut computer = with_photos();
    computer.close(&format!("{HOME}/.local/state/files"));
    let model = Model::new(computer);
    let into = format!("{HOME}/Pictures");
    let came = run(&model, &with_ledger(Act::Move), &items(&into), Choice::LeaveOut);
    assert_eq!(came.left, [Left { path: LEDGER.into(), to: None, why: Why::Denied, entry: None }]);
    let computer = model.now();
    for number in 0..COUNT {
        assert!(is_there(&computer, &into, number) && computer.what(&from(number)).is_some());
    }
}

#[test]
fn what_is_left_out_keeps_its_entry_and_what_was_there_stays() {
    let mut computer = with_photos();
    computer.put(&format!("{HOME}/.local/state/files/ledgers"), folder());
    computer.put(LEDGER, file("entry 9\nent"));
    let model = Model::new(computer);
    let into = format!("{HOME}/Pictures");
    let mut items = items(&into);
    items[2].path = format!("{DISK}/gone.jpg");
    let came = run(&model, &with_ledger(Act::Copy), &items, Choice::LeaveOut);
    let gone = &items[2];
    let (path, to, entry) = (gone.path.clone(), gone.to.clone(), gone.entry.clone());
    assert_eq!(came.left, [Left { path, to, why: Why::Missing, entry }]);
    assert_eq!(
        model.now().what(LEDGER),
        Some(&file("entry 9\nent\nentry 0\nentry 1\nentry 3\nentry 4\nentry 5\nentry 6\n"))
    );
    // Taking it back takes nothing out.
    undo(&model, came.steps);
    assert_eq!(entered(&model.now()).len(), COUNT);
}

#[test]
fn a_move_as_root_or_on_one_drive() {
    let mut computer = with_photos();
    computer.put(&format!("{HOME}/a"), file("a"));
    computer.put(&format!("{HOME}/b"), file("b"));
    let model = Model::new(computer);
    let item = |name: &str, entry: &str| Item {
        entry: Some(entry.into()),
        ..Item::going(format!("{HOME}/{name}"), format!("{HOME}/Pictures/{name}"))
    };
    run(&model, &with_ledger(Act::Move), &[item("a", "entry 1")], Choice::LeaveOut);
    let as_of = Some(model.now().tick());
    let plan = Plan { as_of, ..with_ledger(Act::Move) };
    run(&model, &plan, &[item("b", "entry 2")], Choice::LeaveOut);
    let computer = model.now();
    assert_eq!(entered(&computer), BTreeSet::from([1]));
    assert!(computer.what(&format!("{HOME}/Pictures/b")).is_some());
}
