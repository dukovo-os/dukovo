// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packing. What the job wrote is read again by what unpacks the archives
//! of others.

use std::sync::atomic::{AtomicU64, Ordering};

use file_inside::unpack::What as Inside;
use file_work::archive::{Format, Pack, Trouble as Unfit};

use super::chance::{COUNT, check_kept, check_same, contents, grow, many};
use super::unpack::is_clean;
use super::*;
use crate::engine::{DEPTH_MAX, ZIP_MEMBERS_MOST, ZIP_NAMES_MOST};
use crate::pack::tests::read;

const TO: &str = "/users/dana/a.zip";

fn pack(format: Format) -> Plan {
    plan(Act::Pack(Pack { format, locked: false, password: None, throw: false }))
}

/// A plan after which the files are in the Trash.
fn pack_away() -> Plan {
    let how = Pack { format: Format::Zip, locked: false, password: None, throw: true };
    plan(Act::Pack(how))
}

fn into(to: &str, paths: &[&str]) -> Vec<Item> {
    paths.iter().map(|path| Item { free: true, ..Item::going(*path, to) }).collect()
}

/// What is in the archive at `path`, as [`list`] says it.
fn held(computer: &Computer, path: &str, password: Option<&str>) -> Vec<String> {
    let Some(What::File(bytes)) = computer.what(path) else { panic!("no archive at {path}") };
    let format = Format::ALL.into_iter().find(|format| path.ends_with(format.ending()));
    let (came, why, _) = read(bytes, format.unwrap(), password);
    assert_eq!(why, None, "{path}");
    let mut held: Vec<String> = came
        .iter()
        .map(|(thing, bytes)| {
            let path = thing.path.trim_end_matches('/');
            match &thing.what {
                Inside::Folder => format!("{path}/"),
                Inside::Link(to) => format!("{path} -> {to}"),
                Inside::File => format!("{path} = {}", String::from_utf8_lossy(bytes)),
                other => panic!("{path} is {other:?}"),
            }
        })
        .collect();
    held.sort();
    held
}

/// A computer with a few files in Dana's folder.
fn some_files() -> Computer {
    let mut computer = computer(1);
    computer.put("/users/dana/trip", folder());
    computer.put("/users/dana/trip/deep", folder());
    computer.put("/users/dana/trip/deep/long", file(&"many bytes, ".repeat(30)));
    computer.put("/users/dana/trip/empty", file(""));
    computer.put("/users/dana/trip/last", What::Link("deep/long".into()));
    computer.put("/users/dana/notes", file("some notes"));
    computer
}

const ITEMS: [&str; 2] = ["/users/dana/trip", "/users/dana/notes"];

fn all_held() -> Vec<String> {
    vec![
        "notes = some notes".into(),
        format!("trip/deep/long = {}", "many bytes, ".repeat(30)),
        "trip/deep/".into(),
        "trip/empty = ".into(),
        "trip/last -> deep/long".into(),
        "trip/".into(),
    ]
}

fn sorted(mut list: Vec<String>) -> Vec<String> {
    list.sort();
    list
}

#[test]
fn an_archive_holds_all_that_was_chosen_and_comes_back_off() {
    for format in Format::ALL {
        let model = Model::new(some_files());
        let before = model.now().tree();
        let to = format!("/users/dana/a{}", format.ending());
        let came = run(&model, &pack(format), &into(&to, &ITEMS), Choice::LeaveOut);
        assert_eq!(held(&model.now(), &to, None), sorted(all_held()));
        assert_eq!((came.left.len(), came.ended.done, came.ended.of), (0, 6, 6));
        assert_eq!(came.ended.bytes, 370);
        assert!(matches!(&came.steps[..], [Step::Made { path, .. }] if *path == to));
        // Others may not read it, since one of the files is not for them.
        assert_eq!(model.now().facts_of(&to).unwrap().mode & 0o777, 0o644);
        undo(&model, came.steps);
        assert_eq!(model.now().tree(), before);
    }
}

#[test]
fn nobody_reads_in_the_archive_what_they_could_not_read_before() {
    let mut computer = some_files();
    computer.give("/users/dana/notes", (1000, 1000), 0o600);
    let model = Model::new(computer);
    run(&model, &pack(Format::Zip), &into(TO, &ITEMS), Choice::LeaveOut);
    assert_eq!(model.now().facts_of(TO).unwrap().mode & 0o777, 0o600);
}

#[test]
fn a_name_that_is_taken_is_left_alone() {
    let mut computer = some_files();
    computer.put(TO, file("another"));
    let model = Model::new(computer);
    run(&model, &pack(Format::Zip), &into(TO, &ITEMS), Choice::LeaveOut);
    assert_eq!(model.now().what(TO), Some(&file("another")));
    assert_eq!(held(&model.now(), "/users/dana/a (2).zip", None), sorted(all_held()));
}

#[test]
fn what_comes_from_two_folders_keeps_two_names() {
    let mut computer = some_files();
    computer.put("/shared/notes", file("theirs"));
    computer.put("/shared/trip", folder());
    let model = Model::new(computer);
    let items = into(TO, &["/users/dana/notes", "/shared/notes", "/shared/trip"]);
    run(&model, &pack(Format::Zip), &items, Choice::LeaveOut);
    let held = held(&model.now(), TO, None);
    assert_eq!(held, ["notes (2) = theirs", "notes = some notes", "trip/"]);
}

#[test]
fn an_archive_does_not_hold_itself() {
    let model = Model::new(some_files());
    let to = "/users/dana/trip/deep/a.tar.zst";
    let came = run(&model, &pack(Format::TarZst), &into(to, &ITEMS), Choice::LeaveOut);
    assert_eq!(held(&model.now(), to, None), sorted(all_held()));
    assert_eq!(came.left, []);
}

#[test]
fn files_go_to_the_trash_once_the_archive_is_whole() {
    let model = Model::new(some_files());
    let before = model.now().tree();
    let came = run(&model, &pack_away(), &into(TO, &ITEMS), Choice::LeaveOut);
    assert_eq!(list(&model, HOME).len(), 1);
    assert_eq!(held(&model.now(), TO, None), sorted(all_held()));
    assert_eq!((came.ended.done, came.ended.of), (8, 8));
    let back = undo(&model, came.steps);
    assert_eq!(back.left, []);
    assert_eq!(model.now().tree(), before);
}

#[test]
fn no_file_goes_when_one_is_not_in_the_archive() {
    let mut computer = some_files();
    computer.put("/users/dana/trip/pipe", What::Special);
    let model = Model::new(computer);
    let before = model.now().tree();
    let came = run(&model, &pack_away(), &into(TO, &ITEMS), Choice::LeaveOut);
    let left: Vec<_> = came.left.iter().map(|left| (&*left.path, left.why.clone())).collect();
    assert_eq!(left, [("/users/dana/trip/pipe", Why::Special)]);
    assert_eq!(held(&model.now(), TO, None), sorted(all_held()));
    let mut now = model.now().tree();
    now.remove(TO);
    assert_eq!(now, before);
}

/// Somebody saves a file deep in a folder that is in the archive already, as
/// it was before: at once, or while the job had stopped.
#[test]
fn a_folder_with_a_file_saved_since_it_was_packed_does_not_go() {
    const SAVED: &str = "/users/dana/trip/deep/long";
    let cut_at = |at| {
        let mut computer = some_files();
        computer.trouble = Some((at, Trouble::Cut));
        let model = Model::new(computer);
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        let mut items = into(TO, &ITEMS);
        Job::new(&model, &mut starter, &pack_away()).run(&items, Vec::new());
        starter.name(&mut items);
        (model.cut.lock().unwrap().take().expect("the job is longer"), items)
    };
    let whole = (1..).find(|at| cut_at(*at).0.what(TO).is_some()).unwrap();
    let is_said = |(_, items): &(_, Vec<Item>)| items.iter().all(|item| item.sum.is_some());
    let (stopped, named) = (whole..).map(cut_at).find(is_said).unwrap();
    let begins = stopped.calls + 1;
    let going = Plan { going_on: true, ..pack_away() };
    let runs =
        [(some_files(), whole + 1, pack_away(), into(TO, &ITEMS)), (stopped, begins, going, named)];
    for (computer, at, plan, items) in runs {
        // One of a few by chance writes to the file, and does no more.
        let saved = (0..200).find_map(|seed| {
            let mut computer = computer.clone();
            computer.others.in_ = vec!["/users/dana/trip/deep".into()];
            computer.trouble = Some((at, Trouble::Others(seed)));
            let model = Model::new(computer);
            let came = run(&model, &plan, &items, Choice::LeaveOut);
            let is_saved = model.now().others.did == [format!("wrote to {SAVED}")];
            is_saved.then_some((model, came))
        });
        let (model, came) = saved.expect("a file is saved now and then");
        let left: Vec<_> = came.left.iter().map(|left| (&*left.path, left.why.clone())).collect();
        assert_eq!(left, [("/users/dana/trip", Why::Changed)], "{at}");
        let now = model.now();
        assert!(
            matches!(now.what(SAVED), Some(What::File(text)) if now.others.wrote.contains(text))
        );
        assert_eq!(now.what("/users/dana/notes"), None, "what did not change goes");
    }
}

/// Somebody saves a file once it is in the archive but before that is whole,
/// and then the power goes: once the packing goes on, only the sum that was
/// said of it tells that the file is another one.
#[test]
fn what_was_saved_while_it_was_packed_stays_when_the_packing_goes_on() {
    static CUT_AT: AtomicU64 = AtomicU64::new(0);
    const LONG: &str = "/users/dana/trip/deep/long";
    let packs = |trouble| {
        let mut computer = some_files();
        computer.trouble = Some(trouble);
        let model = Model::new(computer);
        let mut items = into(TO, &ITEMS);
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        Job::new(&model, &mut starter, &pack_away()).run(&items, Vec::new());
        starter.name(&mut items);
        let cut = model.cut.lock().unwrap().take();
        cut.map(|cut| (cut, items))
    };
    let is_said = |at: &u64| {
        let (_, items) = packs((*at, Trouble::Cut)).expect("the job is longer");
        items.iter().all(|item| item.sum.is_some())
    };
    let said = (1..).find(is_said).unwrap();
    CUT_AT.store(said, Ordering::Relaxed);
    let save = |computer: &mut Computer| {
        computer.write_new(LONG, b"saved".to_vec());
        computer.trouble = Some((CUT_AT.load(Ordering::Relaxed), Trouble::Cut));
    };
    let mut stayed = 0;
    for at in 1..said {
        let Some((cut, items)) = packs((at, Trouble::Does(save))) else { continue };
        let model = Model::new(cut);
        let came = run(&model, &Plan { going_on: true, ..pack_away() }, &items, Choice::LeaveOut);
        let is_in = held(&model.now(), TO, None).contains(&"trip/deep/long = saved".to_owned());
        let stays = model.now().what(LONG).is_some();
        assert!(is_in || stays, "saved at {at}: {:?}", came.left);
        stayed += u32::from(stays);
    }
    assert!(stayed > 0);
}

#[test]
fn an_archive_stays_when_not_all_that_is_in_it_is_back() {
    for empties in [false, true] {
        let model = Model::new(some_files());
        let came = run(&model, &pack_away(), &into(TO, &ITEMS), Choice::LeaveOut);
        if empties {
            let trashed = came.steps.iter().find_map(|step| match step {
                Step::Trashed { from, at, .. } if from == "/users/dana/notes" => Some(at),
                _ => None,
            });
            model.now().take(trashed.unwrap());
        }
        let back = undo(&model, came.steps);
        let why: Vec<_> = back.left.iter().map(|left| (&*left.path, left.why.clone())).collect();
        assert_eq!(model.now().what(TO).is_some(), empties, "{why:?}");
        assert_eq!(why.contains(&(TO, Why::NotBack)), empties, "{why:?}");
        assert!(model.now().what("/users/dana/trip/deep/long").is_some());
    }
}

/// What was downloaded is asked about before it is opened, also when it went
/// into an archive and came out again.
#[test]
fn an_archive_came_from_where_what_is_in_it_came_from() {
    let marks = vec![("user.xdg.origin.url", b"https://example.org/run".to_vec())];
    for marked in ["/users/dana/trip/deep/long", "/users/dana/notes"] {
        let mut computer = some_files();
        computer.give_marks(marked, marks.clone());
        let model = Model::new(computer);
        run(&model, &pack(Format::Zip), &into(TO, &ITEMS), Choice::LeaveOut);
        assert_eq!(model.now().marks_of(TO), marks, "{marked}");
    }
}

/// Unpacking takes no path with more parts.
#[test]
fn nothing_goes_in_that_would_not_come_out_again() {
    let mut computer = computer(1);
    let deep = format!("/users/dana/trip{}", "/in".repeat(DEPTH_MAX - 2));
    computer.put(&format!("{deep}/last"), file("1"));
    computer.put(&format!("{deep}/in/more"), file("2"));
    let model = Model::new(computer);
    let came = run(&model, &pack(Format::Zip), &into(TO, &ITEMS[..1]), Choice::LeaveOut);
    let left: Vec<_> = came.left.iter().map(|left| (&*left.path, left.why.clone())).collect();
    assert_eq!(left, [(&*format!("{deep}/in/more"), Why::TooDeep)]);
}

#[test]
fn an_archive_that_would_hold_nothing_is_not_made() {
    let mut computer = some_files();
    computer.put("/users/dana/pipe", What::Special);
    let model = Model::new(computer);
    let before = model.now().tree();
    let items = into(TO, &["/users/dana/pipe", "/users/dana/gone"]);
    let came = run(&model, &pack_away(), &items, Choice::LeaveOut);
    assert_eq!(came.left.len(), 2);
    assert_eq!(model.now().tree(), before);
    assert!(is_clean(&model.now()));
}

#[test]
fn the_password_is_asked_for_once() {
    let model = Model::new(some_files());
    let how = Pack { format: Format::SevenZ, locked: true, password: None, throw: false };
    let plan = plan(Act::Pack(how));
    let to = "/users/dana/a.7z";
    let mut starter = Starter::new(&model, Choice::LeaveOut);
    starter.passwords = vec!["never", "open"];
    Job::new(&model, &mut starter, &plan).run(&into(to, &ITEMS), Vec::new());
    let asked = |report: &&Report| matches!(report, Report::Locked { wrong: false, .. });
    assert_eq!(starter.said.iter().filter(asked).count(), 1);
    assert_eq!(held(&model.now(), to, Some("open")), sorted(all_held()));
}

/// Files by chance that are packed: the computer, the plan and the items,
/// and where the archive goes.
fn case(seed: u64) -> (Computer, Plan, Vec<Item>, String) {
    let mut rng = Rng::new(seed ^ 0x9ac4);
    let mut computer = computer(seed);
    let places = [HOME, HOME, STICK, DISK, NAS, SHARED];
    let from = format!("{}/from", rng.of(&places));
    computer.put(&from, folder());
    let mut count = 1;
    while computer.tree().keys().all(|path| !path.starts_with(&format!("{from}/"))) {
        grow(&mut computer, &mut rng, &from, 0, &mut count);
    }
    let names: Vec<String> = match computer.what(&from) {
        Some(What::Folder(names)) => names.keys().cloned().collect(),
        _ => unreachable!("a folder"),
    };
    let format = *rng.of(&Format::ALL);
    let place = if rng.one_in(3) { &*from } else { *rng.of(&places) };
    let to = file_work::join(place, &format!("archive{}", format.ending()));
    let items: Vec<String> = names.iter().map(|name| file_work::join(&from, name)).collect();
    let items = into(&to, &items.iter().map(|item| &**item).collect::<Vec<_>>());
    let how = Pack { format, locked: false, password: None, throw: rng.one_in(2) };
    (computer, plan(Act::Pack(how)), items, to)
}

/// What of the tree `all` the archive of `items` holds.
fn meant(all: &BTreeMap<String, What>, items: &[Item]) -> Vec<String> {
    let (folder, _) = file_work::split(&items[0].path).unwrap();
    let is_chosen = |path: &str| items.iter().any(|item| file_work::is_in(path, &item.path));
    let chosen = all.iter().filter(|(path, _)| is_chosen(path)).map(|(path, what)| {
        let path = &path[folder.len() + 1..];
        match what {
            What::File(text) => format!("{path} = {}", String::from_utf8_lossy(text)),
            What::Folder(_) => format!("{path}/"),
            What::Link(target) => format!("{path} -> {target}"),
            What::Special => format!("{path} ?"),
        }
    });
    sorted(chosen.collect())
}

/// Every file that was there still is, or is in the Trash, and whatever is
/// called as the archive holds only what is whole.
fn check_now(seed: u64, before: &BTreeMap<String, What>, now: &Computer, to: &str, what: &str) {
    check_kept(seed, before, now, what);
    let known = contents(before);
    for (path, there) in now.everything() {
        let What::File(text) = there else { continue };
        let part = path.split('/').any(file_work::names::is_part);
        if part || path.ends_with(".trashinfo") || known.contains(&text) {
            continue;
        }
        assert_eq!(path, to, "{seed}: {what}: {path} is new");
        for held in held(now, to, None) {
            let Some((_, text)) = held.split_once(" = ") else { continue };
            assert!(known.contains(text.as_bytes()), "{seed}: {what}: {held} is not whole");
        }
    }
}

/// Packs files by chance, with `trouble`, and gives how many calls it took.
fn check(seed: u64, trouble: Option<(u64, Trouble)>, says: Option<(u64, Word)>) -> u64 {
    let (mut computer, plan, items, to) = case(seed);
    let is_calm = trouble.is_none() && says.is_none();
    let gone = matches!(trouble, Some((_, Trouble::Gone(_))));
    computer.trouble = trouble;
    let model = Model::new(computer);
    let all = model.now().everything();
    let tree = model.now().tree();
    let mut starter = Starter::new(&model, Choice::LeaveOut);
    starter.says = says;
    Job::new(&model, &mut starter, &plan).run(&items, Vec::new());
    let came = Came::of(starter.said);
    model.now().put_in();
    let calls = model.now().calls;
    check_now(seed, &all, &model.now(), &to, "after");
    assert!(is_clean(&model.now()), "{seed}: a part is left");
    if let Some(cut) = model.cut.lock().unwrap().take() {
        check_now(seed, &all, &cut, &to, "power cut");
    }
    let is_there = model.now().what(&to).is_some();
    assert!(is_there || !is_calm, "{seed}: {:?}", came.left);
    if is_calm || is_there && came.left.is_empty() {
        assert_eq!(held(&model.now(), &to, None), meant(&all, &items), "{seed}");
    }
    if is_calm {
        let no_trash = |left: &Left| left.why == Why::NoTrash && left.path.starts_with(NAS);
        assert!(came.left.iter().all(no_trash), "{seed}: {:?}", came.left);
        assert_eq!(came.ended.done + came.left.len() as u64, came.ended.of, "{seed}");
    }
    if !to.starts_with(NAS) && !gone {
        let done = model.now().tree();
        let back = undo(&model, came.steps);
        assert_eq!(back.left, [], "{seed}: undo leaves nothing");
        check_same(seed, &model.now().tree(), &tree, "undo");
        undo(&model, back.steps);
        check_same(seed, &model.now().tree(), &done, "redo");
    }
    calls
}

/// A call by chance in the job of `seed`.
fn some_call(seed: u64) -> (u64, Rng) {
    let mut rng = Rng::new(seed.wrapping_add(26));
    let calls = check(seed, None, None);
    (1 + rng.next() % calls, rng)
}

#[test]
fn no_trouble_loses_a_file_or_leaves_half_an_archive() {
    many(COUNT / 4, |seed| {
        let (at, mut rng) = some_call(seed);
        let error = *rng.of(&[libc::EIO, libc::ENOSPC, libc::EACCES, libc::EROFS]);
        let (trouble, says) = match rng.below(4) {
            0 => (Trouble::Fails(error), None),
            1 => (Trouble::Cut, None),
            2 => (Trouble::Gone(2 + rng.below(2)), None),
            _ => (Trouble::Fails(0), Some((at, Word::Stop))),
        };
        check(seed, says.is_none().then_some((at, trouble)), says);
    });
}

/// After a power cut the job goes on or clears away, and the archive is
/// there once.
#[test]
fn a_cut_off_packing_goes_on() {
    many(COUNT / 8, |seed| {
        let (at, mut rng) = some_call(seed);
        let (mut computer, plan, mut items, to) = case(seed);
        let before = computer.everything();
        let whole = Model::new(computer.clone());
        run(&whole, &plan, &items, Choice::LeaveOut);
        computer.trouble = Some((at, Trouble::Cut));
        let model = Model::new(computer);
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        Job::new(&model, &mut starter, &plan).run(&items, Vec::new());
        let Some(cut) = model.cut.lock().unwrap().take() else { return };
        starter.name(&mut items);
        let model = Model::new(cut);
        let goes_on = !rng.one_in(4);
        let plan = Plan { going_on: goes_on, clearing: !goes_on, ..plan };
        run(&model, &plan, &items, Choice::LeaveOut);
        assert!(is_clean(&model.now()), "{seed}");
        check_kept(seed, &before, &model.now(), "after");
        if goes_on {
            assert_eq!(held(&model.now(), &to, None), held(&whole.now(), &to, None), "{seed}");
            let files = |model: &Model| {
                let mut tree = model.now().tree();
                tree.remove(&to);
                tree
            };
            check_same(seed, &files(&model), &files(&whole), "went on");
        }
    });
}

/// What others change meanwhile is in the archive as it was at one time, or
/// not at all, and nothing of theirs is lost.
#[test]
fn what_others_change_meanwhile_is_whole_or_left_out() {
    many(COUNT / 4, |seed| {
        let (at, mut rng) = some_call(seed);
        let (mut computer, plan, items, to) = case(seed);
        computer.put(&file_work::join(ELSEWHERE, "kept"), file("elsewhere"));
        let (folder, _) = file_work::split(&items[0].path).unwrap();
        computer.others.in_ = vec![folder.to_owned()];
        let before = contents(&computer.everything());
        computer.trouble = Some((at, Trouble::Others(rng.next())));
        let model = Model::new(computer);
        let came = run(&model, &plan, &items, Choice::LeaveOut);
        let check = |when: &str| {
            let now = model.now();
            let did = &now.others.did;
            let kept = contents(&now.everything());
            let known: BTreeSet<_> = before.union(&now.others.wrote).cloned().collect();
            for text in known.difference(&now.others.took) {
                let text = String::from_utf8_lossy(text);
                assert!(kept.contains(text.as_bytes()), "{seed}: {when}: lost {text:?}: {did:?}");
            }
            assert!(is_clean(&now), "{seed}: {when}: a part is left: {did:?}");
            if matches!(now.what(&to), Some(What::File(text)) if !known.contains(text)) {
                for held in held(&now, &to, None) {
                    let Some((_, text)) = held.split_once(" = ") else { continue };
                    let is_whole = known.contains(text.as_bytes());
                    assert!(is_whole, "{seed}: {when}: {held} is not whole: {did:?}");
                }
            }
        };
        check("after");
        undo(&model, came.steps);
        check("undo");
    });
}

/// A ZIP file that could not be opened again is not begun, and no file goes.
#[test]
fn what_is_too_much_for_one_zip_file_is_not_packed() {
    let mut many = computer(1);
    many.put("/users/dana/trip", folder());
    for number in 0..ZIP_MEMBERS_MOST {
        many.put(&format!("/users/dana/trip/{number}"), file(""));
    }
    // A file and the folder it is in are two members, with their names.
    let mut long = computer(1);
    long.put("/users/dana/trip", folder());
    let name = "n".repeat(200);
    for number in 0..ZIP_NAMES_MOST / 200 {
        long.put(&format!("/users/dana/trip/{number}{name}"), file(""));
    }
    for computer in [many, long] {
        let model = Model::new(computer);
        let before = model.now().tree();
        let came = run(&model, &pack_away(), &into(TO, &ITEMS[..1]), Choice::LeaveOut);
        let left: Vec<_> = came.left.iter().map(|left| (&*left.path, left.why.clone())).collect();
        assert_eq!(left, [(TO, Why::Archive(Unfit::TooMany))]);
        assert_eq!(model.now().tree(), before);
    }
}
