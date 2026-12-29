// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Jobs by chance, a hundred thousand of them, each with something that
//! goes wrong at a call by chance.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::plan::Moment;
use file_work::{is_in, split};

use super::*;
use crate::files::{Kind, Lists};

const SETTINGS: &str = "/system/settings";

/// So late that nothing changes after it.
const ALWAYS: Moment = Moment(i64::MAX, 0);

/// The content of every file, wherever it is.
pub(super) fn contents(tree: &BTreeMap<String, What>) -> BTreeSet<Vec<u8>> {
    let files = tree.iter().filter(|(path, _)| !path.ends_with(".trashinfo"));
    files
        .filter_map(|(_, what)| match what {
            What::File(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

const NAMES: [&str; 6] = ["a", "A", "b.txt", "c", "d:e", "f.tar.gz"];

/// Puts files by chance into the folder at `path`.
pub(super) fn grow(
    computer: &mut Computer,
    rng: &mut Rng,
    path: &str,
    depth: usize,
    count: &mut u32,
) {
    for _ in 0..rng.below(4) {
        let path = file_work::join(path, rng.of(&NAMES));
        let there = computer.look(&path).is_some();
        if there || path.starts_with(STICK) && path.contains(':') {
            continue;
        }
        *count += 1;
        match rng.below(8) {
            0..3 if depth < 2 => {
                computer.put(&path, folder());
                grow(computer, rng, &path, depth + 1, count);
            }
            3 if !path.starts_with(STICK) => {
                computer.put(&path, What::Link(format!("to {count}")));
            }
            _ => {
                // Some hold nothing but zeros here and there, and a few the
                // same as another.
                let number = if rng.one_in(6) { 1 } else { *count };
                let mut text = format!("{number}#").into_bytes();
                let len = if rng.one_in(3) { rng.below(60) } else { rng.below(12) };
                if number != 1 {
                    text.extend((0..len).map(|at| if at / 7 % 2 == 0 { 0 } else { b'x' }));
                }
                computer.put(&path, What::File(text));
            }
        }
    }
}

/// How many jobs of each kind are run.
pub(super) const COUNT: u64 = 25_000;

pub(super) struct Case {
    pub computer: Computer,
    pub plan: Plan,
    pub items: Vec<Item>,
    pub choice: Choice,
}

/// A copy or a move by chance. One in four is root's, about folders of
/// anyone's and at times the system's settings.
pub(super) fn case(seed: u64) -> Case {
    let mut rng = Rng::new(seed ^ 0xa71a5);
    let mut computer = computer(seed);
    let as_root = Rng::new(seed ^ 0x2007).one_in(4);
    let system = if as_root { SETTINGS } else { SHARED };
    let places = [HOME, HOME, STICK, DISK, NAS, system];
    let (from, to) = (*rng.of(&places), *rng.of(&places));
    let (from, to) = (format!("{from}/from"), format!("{to}/to"));
    computer.put(&from, folder());
    computer.put(&to, folder());
    let mut count = 1;
    while computer.tree().keys().all(|path| !path.starts_with(&format!("{from}/"))) {
        grow(&mut computer, &mut rng, &from, 0, &mut count);
    }
    if rng.one_in(2) {
        grow(&mut computer, &mut rng, &to, 0, &mut count);
    }
    let names: Vec<String> = match computer.what(&from) {
        Some(What::Folder(names)) => names.keys().cloned().collect(),
        _ => unreachable!("a folder"),
    };
    let act = rng.of(&[Act::Copy, Act::Move]).clone();
    let items = names.iter().map(|name| {
        let to = file_work::join(&to, name);
        Item { free: rng.one_in(6), ..Item::going(file_work::join(&from, name), to) }
    });
    let items = items.collect();
    let choices = [Choice::Replace, Choice::KeepBoth, Choice::LeaveOut, Choice::ReplaceOlder];
    let choice = *rng.of(&choices);
    let mut plan = plan(act);
    if as_root {
        plan.as_of = Some(ALWAYS);
        let of = |path: &&String| is_in(path, &from) || is_in(path, &to);
        for path in computer.everything().keys().filter(of) {
            let owner = *rng.of(&[(0, 0), (1000, 1000), (1001, 1001)]);
            computer.give(path, owner, *rng.of(&[0o755, 0o775, 0o777, 0o600, 0o1777]));
        }
    }
    let shares = if system == SETTINGS { &[][..] } else { &[&*from, &*to][..] };
    share(&mut computer, &mut Rng::new(seed ^ 0x5a7e), shares);
    Case { computer, plan, items, choice }
}

/// An access list for new files that names a person, who can change all.
pub(super) fn shared_with(person: u32) -> Vec<u8> {
    let mut list = Acl::from_mode(0o750);
    list.set(Entry { tag: Tag::User, id: person, perm: 7 });
    list.set(Entry { tag: Tag::Mask, id: NO_ID, perm: 7 });
    list.to_value()
}

/// Gives what is in `folders` rights by chance, and has none of them, one or
/// both be shared, with the same people or with others.
fn share(computer: &mut Computer, rng: &mut Rng, folders: &[&str]) {
    let lists = [None, Some(shared_with(1001)), Some(shared_with(1002))];
    for folder in folders {
        let list = rng.of(&lists).clone();
        let below = computer.everything().into_iter().filter(|(path, _)| is_in(path, folder));
        for (path, what) in below.collect::<Vec<_>>() {
            // What was made in a shared folder is so too, unless it was
            // closed later or came there from somewhere else.
            let list = list.clone().filter(|_| path == *folder || !rng.one_in(4));
            let is_folder = matches!(what, What::Folder(_));
            if matches!(what, What::Link(_)) || path.starts_with(STICK) {
                continue;
            }
            let mode = if is_folder {
                *rng.of(&[0o755, 0o700, 0o2770])
            } else {
                *rng.of(&[0o644, 0o600, 0o755, 0o400, 0o664])
            };
            let owner = (1000, *rng.of(&[1000, 50]));
            computer.give(&path, owner, mode);
            let access = list.as_ref().map(|list| crate::model::set_mode(list, mode));
            computer.give_lists(&path, Lists { access, inherited: list.filter(|_| is_folder) });
        }
    }
}

/// The mode and the lists of each path.
type Rights = BTreeMap<String, (u32, Lists)>;

/// Who may use each file and folder that is not in a Trash, on the drives
/// that know that. Not which group each is in: that hangs on who makes a
/// copy and where, and so does whether a folder passes it on.
pub(super) fn rights(computer: &Computer) -> Rights {
    let paths = computer.tree().into_keys().filter(|path| !path.starts_with(STICK));
    let rights = paths.filter_map(|path| {
        let facts = computer.facts_of(&path)?;
        let lists = computer.lists_of(&path)?;
        (facts.kind != Kind::Link).then_some((path, (facts.mode & !0o2000, lists)))
    });
    rights.collect()
}

/// The rights in `now` are those of `then`.
fn check_rights(seed: u64, now: &Rights, then: &Rights, when: &str) {
    for path in now.keys().chain(then.keys()) {
        assert_eq!(now.get(path), then.get(path), "{seed}: {when}: the rights of {path}");
    }
}

/// What root brought to the settings since they were as in `before` is not
/// for anyone else to change. What it says that it `left` may not have its
/// owner yet, which is root then.
fn check_settings(seed: u64, before: &BTreeMap<String, What>, after: &Computer, left: &[Left]) {
    for (path, what) in after.everything() {
        let is_new = path.starts_with(&format!("{SETTINGS}/to/")) && !before.contains_key(&path);
        let is_said = left.iter().any(|left| left.path == path);
        if is_new && !is_said && !matches!(what, What::Link(_)) {
            let path = path.as_str();
            let facts = after.facts_of(path).unwrap();
            // Whoever has the folder that was there has all that came to it.
            let mut above = std::iter::successors(split(path), |(above, _)| split(above));
            let there = above.find(|(above, _)| before.contains_key(*above)).unwrap().0;
            let folder = after.facts_of(there).unwrap();
            assert_eq!(facts.owner, folder.owner, "{seed}: {path}");
            assert_eq!(facts.mode & 0o022, 0, "{seed}: {path}");
        }
    }
}

/// Whether the person was told that what a file replaces is gone for good,
/// and chose it.
pub(super) fn may_lose(said: &[Report], choice: Choice) -> bool {
    let replaces = matches!(choice, Choice::Replace | Choice::ReplaceOlder);
    replaces
        && said.iter().any(|report| match report {
            Report::Clashes { rows, .. } => rows.iter().any(|row| !row.trash),
            _ => false,
        })
}

fn check_whole(seed: u64, before: &BTreeMap<String, What>, after: &Computer, what: &str) {
    let known = contents(before);
    for (path, what_now) in after.everything() {
        let What::File(text) = what_now else { continue };
        if path.ends_with(".trashinfo") {
            continue;
        }
        let part = path.split('/').any(file_work::names::is_part);
        assert!(part || known.contains(&text), "{seed}: {what}: {path} is not whole");
    }
}

pub(super) fn check_kept(seed: u64, before: &BTreeMap<String, What>, after: &Computer, what: &str) {
    let now = contents(&after.everything());
    for text in contents(before) {
        let text_is = String::from_utf8_lossy(&text).into_owned();
        assert!(now.contains(&text), "{seed}: {what}: lost {text_is:?}");
    }
}

pub(super) fn check_same(
    seed: u64,
    now: &BTreeMap<String, What>,
    then: &BTreeMap<String, What>,
    what: &str,
) {
    let differ = |one: &BTreeMap<String, What>, other: &BTreeMap<String, What>| {
        let only = one.iter().filter(|(path, what)| other.get(*path) != Some(what));
        only.map(|(path, _)| path.clone()).collect::<Vec<_>>()
    };
    let (more, less) = (differ(now, then), differ(then, now));
    assert!(more.is_empty() && less.is_empty(), "{seed}: {what}: {more:?} for {less:?}");
}

/// Runs a case with `trouble`, and checks what has to be true of any.
fn check(seed: u64, trouble: Option<(u64, Trouble)>, says: Option<(u64, Word)>) -> u64 {
    let mut case = case(seed);
    let gone = matches!(trouble, Some((_, Trouble::Gone(_))));
    case.computer.trouble = trouble;
    let model = Model::new(case.computer);
    let all = model.now().everything();
    let tree = model.now().tree();
    let had = rights(&model.now());
    let mut starter = Starter::new(&model, case.choice);
    starter.says = says;
    Job::new(&model, &mut starter, &case.plan).run(&case.items, Vec::new());
    let came = Came::of(starter.said);
    // A drive that went before the job knew it is missing, and that is that.
    model.now().put_in();
    if !case.items[0].path.starts_with(SETTINGS) {
        check_settings(seed, &all, &model.now(), &came.left);
    }
    let lossy = may_lose(&came.said, case.choice);
    let calls = model.now().calls;
    let undo = |steps| undo_with(&model, &case.plan, steps);
    check_whole(seed, &all, &model.now(), "after");
    if !lossy {
        check_kept(seed, &all, &model.now(), "after");
    }
    for path in model.now().everything().keys() {
        let name = path.rsplit('/').next().unwrap();
        assert!(!file_work::names::is_part(name), "{seed}: {path} is left");
    }
    if let Some(cut) = model.cut.lock().unwrap().take() {
        check_whole(seed, &all, &cut, "power cut");
        if !lossy {
            check_kept(seed, &all, &cut, "power cut");
        }
    }
    if lossy {
        return calls;
    }
    let done = model.now().tree();
    let has = rights(&model.now());
    let is_there = case.items[0].to.as_deref().is_some_and(|to| to.starts_with(NAS));
    let is_remote = is_there || case.items[0].path.starts_with(NAS);
    if (gone || is_remote) && case.plan.as_of.is_some() {
        // An administrator's yes is for the very file. On a drive that came
        // back each is another one, and on another computer once that has
        // forgotten its number.
        undo(came.steps);
        check_kept(seed, &all, &model.now(), "undo");
        return calls;
    }
    if is_there {
        // What a job made where there is no Trash stays.
        let back = undo(came.steps);
        let stays = |why| back.left.iter().any(|left| left.why == why);
        let other = |left: &Left| !matches!(left.why, Why::NoTrash | Why::Changed);
        assert!(!back.left.iter().any(other), "{seed}: {:?}", back.left);
        assert!(stays(Why::NoTrash) || !stays(Why::Changed), "{seed}: {:?}", back.left);
        check_kept(seed, &all, &model.now(), "undo");
        return calls;
    }
    let back = undo(came.steps);
    assert_eq!(back.left, [], "{seed}: undo leaves nothing");
    let undone = model.now().tree();
    check_same(seed, &undone, &tree, "undo");
    let is_persons = case.plan.as_of.is_none();
    if is_persons {
        check_rights(seed, &rights(&model.now()), &had, "undo");
    }
    let again = undo(back.steps);
    // Nor does what the undo made there, since the job had found its like,
    // and the folders it is in.
    let is_there =
        |left: &Left| matches!(left.why, Why::NoTrash | Why::Changed) && left.path.starts_with(NAS);
    let stays = again.left.iter().any(|left| left.why == Why::NoTrash);
    if stays && again.left.iter().all(is_there) {
        return calls;
    }
    assert_eq!(again.left, [], "{seed}: redo leaves nothing");
    check_same(seed, &model.now().tree(), &done, "redo");
    if is_persons {
        check_rights(seed, &rights(&model.now()), &has, "redo");
    }
    calls
}

/// Runs `one` for so many seeds, on every processor.
pub(super) fn many(seeds: u64, one: impl Fn(u64) + Sync) {
    let threads = std::thread::available_parallelism().map_or(1, usize::from) as u64;
    std::thread::scope(|scope| {
        for first in 0..threads {
            let one = &one;
            scope.spawn(move || {
                for seed in (first..seeds).step_by(threads as usize) {
                    let ran = catch_unwind(AssertUnwindSafe(|| one(seed)));
                    assert!(ran.is_ok(), "the job of seed {seed}");
                }
            });
        }
    });
}

/// A call by chance in the job of `seed`.
pub(super) fn some_call(seed: u64) -> (u64, Rng) {
    let mut rng = Rng::new(seed.wrapping_add(77));
    let calls = check(seed, None, None);
    (1 + rng.next() % calls, rng)
}

#[test]
fn any_job_can_be_undone_and_done_again() {
    many(COUNT, |seed| {
        check(seed, None, None);
    });
}

#[test]
fn no_error_loses_a_file() {
    many(COUNT, |seed| {
        let (at, mut rng) = some_call(seed);
        let error = *rng.of(&[libc::EIO, libc::ENOSPC, libc::EACCES, libc::EROFS]);
        check(seed, Some((at, Trouble::Fails(error))), None);
    });
}

#[test]
fn no_power_cut_loses_a_file() {
    many(COUNT, |seed| {
        let (at, _) = some_call(seed);
        check(seed, Some((at, Trouble::Cut)), None);
    });
}

/// A job that the power cut ended goes on with its record: in the end each
/// file is where it belongs, and nothing is left half copied.
#[test]
fn a_job_that_was_cut_off_goes_on() {
    let odd = AtomicU64::new(0);
    many(COUNT, |seed| {
        let (at, mut rng) = some_call(seed);
        let whole = Model::new(case(seed).computer);
        let Case { mut computer, plan, mut items, choice } = case(seed);
        run(&whole, &plan, &items, choice);
        let before = computer.everything();
        computer.trouble = Some((at, Trouble::Cut));
        let model = Model::new(computer);
        let mut starter = Starter::new(&model, choice);
        Job::new(&model, &mut starter, &plan).run(&items, Vec::new());
        let Some(cut) = model.cut.lock().unwrap().take() else { return };
        let lossy = may_lose(&starter.said, choice);
        starter.name(&mut items);
        let model = Model::new(cut);
        let goes_on = !rng.one_in(4);
        let plan = Plan { going_on: goes_on, clearing: !goes_on, ..plan };
        let came = run(&model, &plan, &items, choice);
        for path in model.now().everything().keys() {
            let name = path.rsplit('/').next().unwrap();
            assert!(!file_work::names::is_part(name), "{seed}: {path} is left");
        }
        let lossy = lossy || may_lose(&came.said, choice);
        if !lossy {
            check_kept(seed, &before, &model.now(), "after");
        }
        if goes_on && !lossy {
            let (now, then) = (model.now().tree(), whole.now().tree());
            odd.fetch_add(u64::from(!went_on(&now, &then)), Ordering::Relaxed);
        }
    });
    // A folder that got a number for a file with its name gets another
    // one, and to FAT two names can be one: nothing says which was which.
    let odd = odd.into_inner();
    assert!(odd <= COUNT / 1000, "{odd} jobs ended otherwise than without a cut");
}

/// Whether a job that went on left `now` what one without a cut leaves
/// `then`, but for what has its name already: that is done and not asked
/// about, though it was there before.
fn went_on(now: &BTreeMap<String, What>, then: &BTreeMap<String, What>) -> bool {
    let known = |path: &String, what: &What| {
        !now.contains_key(path) && now.values().any(|twin| twin == what)
    };
    let then: Vec<_> = then.iter().filter(|(path, what)| !known(path, what)).collect();
    now.iter().collect::<Vec<_>>() == then
}

/// That the stick or the disk goes, whichever the job of `seed` is about.
fn goes(seed: u64) -> Option<(u64, Trouble)> {
    let (at, mut rng) = some_call(seed);
    let item = &case(seed).items[0];
    let is_on = |top: &str| {
        item.path.starts_with(top) || item.to.as_ref().is_some_and(|to| to.starts_with(top))
    };
    let drives = [(STICK, 2), (DISK, 3)].into_iter().filter(|(top, _)| is_on(top));
    let drives: Vec<usize> = drives.map(|(_, disk)| disk).collect();
    (!drives.is_empty()).then(|| (at, Trouble::Gone(*rng.of(&drives))))
}

#[test]
fn a_drive_that_goes_and_comes_back_loses_no_file() {
    many(COUNT, |seed| {
        if let Some(trouble) = goes(seed) {
            check(seed, Some(trouble), None);
        }
    });
}

#[test]
fn a_job_that_is_stopped_keeps_what_is_whole() {
    many(COUNT, |seed| {
        let (at, mut rng) = some_call(seed);
        let word = if rng.one_in(4) { Word::Pause } else { Word::Stop };
        check(seed, None, Some((at, word)));
    });
}

/// The folders that a copy or a move goes from and to.
pub(super) fn folders_of(item: &Item) -> Vec<String> {
    let paths = [Some(&item.path), item.to.as_ref()].into_iter().flatten();
    paths.map(|path| file_work::split(path).expect("it is in a folder").0.to_owned()).collect()
}

/// Whatever somebody else changes while a job is at work, and while it is
/// undone: what they wrote is there in the end, and what they did not take
/// away.
#[test]
fn what_others_change_meanwhile_is_not_lost() {
    many(COUNT, |seed| {
        let (at, mut rng) = some_call(seed);
        let Case { mut computer, plan, items, choice } = case(seed);
        computer.others.in_ = folders_of(&items[0]);
        computer.put(&file_work::join(ELSEWHERE, "kept"), file("elsewhere"));
        let elsewhere = |computer: &Computer| {
            let tree = computer.everything().into_iter();
            tree.filter(|(path, _)| file_work::is_in(path, ELSEWHERE)).collect::<Vec<_>>()
        };
        let (all, theirs) = (computer.everything(), elsewhere(&computer));
        computer.trouble = Some((at, Trouble::Others(rng.next())));
        let model = Model::new(computer);
        let check = |when: &str| {
            let now = model.now();
            let did = &now.others.did;
            assert_eq!(elsewhere(&now), theirs, "{seed}: {when}: {did:?}");
            let kept: BTreeSet<_> = contents(&now.everything());
            let known: BTreeSet<_> = contents(&all).union(&now.others.wrote).cloned().collect();
            for text in known.difference(&now.others.took) {
                let text = String::from_utf8_lossy(text);
                assert!(kept.contains(text.as_bytes()), "{seed}: {when}: lost {text:?}: {did:?}");
            }
            for path in now.everything().keys() {
                let is_part = path.split('/').any(file_work::names::is_part);
                assert!(!is_part, "{seed}: {when}: {path} is left: {did:?}");
            }
            for text in kept {
                let text_is = String::from_utf8_lossy(&text);
                assert!(known.contains(&text), "{seed}: {when}: {text_is:?} is not whole: {did:?}");
            }
        };
        let came = run(&model, &plan, &items, choice);
        if may_lose(&came.said, choice) {
            return;
        }
        check("after");
        let calls = Model::new(model.now().clone());
        undo_with(&calls, &plan, came.steps.clone());
        let undoing = (calls.now().calls - model.now().calls).max(1);
        let at = model.now().calls + 1 + rng.next() % undoing;
        model.now().trouble = Some((at, Trouble::Others(rng.next())));
        undo_with(&model, &plan, came.steps);
        check("undo");
    });
}

/// What an undo says that it did not undo is all that is left to undo.
#[test]
fn an_undo_that_is_stopped_can_be_finished() {
    many(COUNT / 2, |seed| {
        let Case { computer, plan, items, choice } = case(seed);
        let model = Model::new(computer);
        let tree = model.now().tree();
        let all = model.now().everything();
        let came = run(&model, &plan, &items, choice);
        if may_lose(&came.said, choice)
            || items[0].to.as_ref().is_some_and(|to| to.starts_with(NAS))
        {
            return;
        }
        let done = model.now().calls;
        let calls = {
            let twin = Model::new(model.now().clone());
            undo_with(&twin, &plan, came.steps.clone());
            let calls = twin.now().calls;
            calls - done
        };
        let at = done + 1 + Rng::new(seed).next() % calls.max(1);
        let mut starter =
            Starter { says: Some((at, Word::Stop)), ..Starter::new(&model, Choice::LeaveOut) };
        let undo_plan = Plan { as_of: plan.as_of, ..super::plan(Act::Undo) };
        Job::new(&model, &mut starter, &undo_plan).run(&[], came.steps);
        let stopped = Came::of(starter.said);
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        let undo_plan = Plan { going_on: true, ..undo_plan };
        Job::new(&model, &mut starter, &undo_plan).run(&[], stopped.rest);
        let back = Came::of(starter.said);
        if items[0].path.starts_with(NAS) && !back.left.is_empty() {
            // The same is there already, and only the job that ended could
            // tell that this is a copy and not the file itself, which another
            // way leads to.
            // The folder that it is in stays with it.
            let is_there = |left: &Left| matches!(left.why, Why::Taken | Why::Changed);
            assert!(back.left.iter().all(is_there), "{seed}: {:?}", back.left);
            assert!(back.left.iter().any(|left| left.why == Why::Taken), "{seed}");
            return check_kept(seed, &all, &model.now(), "undone in two");
        }
        assert_eq!((back.left, back.rest), (Vec::new(), Vec::new()), "{seed}");
        check_same(seed, &model.now().tree(), &tree, "undone in two");
    });
}

/// Runs `plan` from where `computer` is, one time in three as it goes and else
/// with an error or a power cut at one of its calls. Gives what there is then,
/// or was at the power cut, and what the job said.
fn run_by_chance(
    computer: &Computer,
    plan: &Plan,
    items: &[Item],
    rng: &mut Rng,
) -> (Computer, Came, Option<Trouble>) {
    let mut computer = computer.clone();
    (computer.trouble, computer.came) = (None, false);
    let whole = Model::new(computer.clone());
    run(&whole, plan, items, Choice::LeaveOut);
    let calls = whole.now().calls - computer.calls;
    let error = *rng.of(&[libc::EIO, libc::ENOSPC, libc::EACCES, libc::EROFS]);
    let trouble = *rng.of(&[None, Some(Trouble::Fails(error)), Some(Trouble::Cut)]);
    let at = computer.calls + 1 + rng.next() % calls.max(1);
    computer.trouble = trouble.map(|trouble| (at, trouble));
    let model = Model::new(computer);
    let came = run(&model, plan, items, Choice::LeaveOut);
    let cut = model.cut.lock().unwrap().take();
    let then = cut.unwrap_or_else(|| model.now().clone());
    (then, came, trouble)
}

/// What went to the Trash is there or where it was, what is put back is in
/// one of the two, and only what is in the Trash goes when that is emptied:
/// whatever fails, and whenever the power goes.
#[test]
fn the_trash_loses_no_file() {
    let (threw, emptied) = (AtomicU64::new(0), AtomicU64::new(0));
    many(COUNT, |seed| {
        let mut rng = Rng::new(seed);
        let Case { computer, items, .. } = case(seed);
        let all = computer.everything();
        let items: Vec<Item> = items.iter().map(|item| Item::new(&*item.path)).collect();
        let (now, came, trouble) = run_by_chance(&computer, &plan(Act::Trash), &items, &mut rng);
        check_kept(seed, &all, &now, "thrown away");
        check_whole(seed, &all, &now, "thrown away");
        // After a power cut, one that was said may not have got there.
        let bins = came.steps.iter().filter_map(|step| match step {
            Step::Trashed { at, .. } => Some(Item::new(&**at)),
            _ => None,
        });
        let bins: Vec<Item> = bins.collect();
        threw.fetch_add(u64::from(trouble.is_none() && !bins.is_empty()), Ordering::Relaxed);
        let half = &bins[..bins.len().div_ceil(2)];
        let (now, _, _) = run_by_chance(&now, &plan(Act::PutBack), half, &mut rng);
        check_kept(seed, &all, &now, "put back");
        check_whole(seed, &all, &now, "put back");
        let tree = now.tree();
        let (now, came, trouble) = run_by_chance(&now, &plan(Act::Empty), &[], &mut rng);
        if matches!(trouble, Some(Trouble::Cut)) {
            // What was put back last may be in the Trash again.
            check_kept(seed, &tree, &now, "emptied");
        } else {
            check_same(seed, &now.tree(), &tree, "emptied");
        }
        if trouble.is_none() && came.left.is_empty() {
            emptied.fetch_add(1, Ordering::Relaxed);
            let stays = |path: &&String| path.contains("Trash") && path.contains("/files/");
            let known = now.everything();
            let stay: Vec<_> = known.keys().filter(stays).collect();
            let is_part = |path: &&String| path.split('/').any(file_work::names::is_part);
            assert!(stay.iter().all(is_part), "{seed}: {stay:?}");
        }
    });
    assert!(threw.into_inner() > COUNT / 10 && emptied.into_inner() > COUNT / 10);
}

/// Deletes what [`case`] would copy.
fn check_delete(seed: u64, trouble: Option<(u64, Trouble)>, says: Option<(u64, Word)>) -> u64 {
    let mut case = case(seed);
    case.computer.trouble = trouble;
    let model = Model::new(case.computer);
    let before = model.now().tree();
    let items: Vec<Item> = case.items.iter().map(|item| Item::new(&*item.path)).collect();
    let is_item = |path: &str| items.iter().any(|item| file_work::is_in(path, &item.path));
    // What stays is what it was, and nothing else is gone.
    let check = |after: &BTreeMap<String, What>, when: &str| {
        for (path, what) in after {
            assert_eq!(before.get(path), Some(what), "{seed}: {when}: {path}");
        }
        for path in before.keys().filter(|path| !after.contains_key(*path)) {
            assert!(is_item(path), "{seed}: {when}: {path} is gone");
        }
    };
    let mut starter = Starter::new(&model, Choice::LeaveOut);
    starter.says = says;
    Job::new(&model, &mut starter, &plan(Act::Delete)).run(&items, Vec::new());
    let came = Came::of(starter.said);
    let after = model.now().tree();
    check(&after, "after");
    if came.ended.how == How::Done {
        // Each file that stays has a row, or a folder it is in has one that
        // could not be read; a folder holds something that has one.
        for path in after.keys().filter(|path| is_item(path)) {
            let is_why = |left: &Left| {
                file_work::is_in(&left.path, path) || file_work::is_in(path, &left.path)
            };
            assert!(
                came.left.iter().any(is_why),
                "{seed}: {path} stays, and nothing says why: {:?}",
                came.left
            );
        }
    }
    if let Some(cut) = model.cut.lock().unwrap().take() {
        check(&cut.tree(), "power cut");
    }
    model.now().calls
}

#[test]
fn a_delete_takes_what_it_was_given_and_says_what_stays() {
    many(COUNT, |seed| {
        let calls = check_delete(seed, None, None);
        let mut rng = Rng::new(seed.wrapping_add(77));
        let at = 1 + rng.next() % calls;
        let error = *rng.of(&[libc::EIO, libc::ENOSPC, libc::EACCES, libc::EROFS]);
        match rng.below(4) {
            0 => check_delete(seed, None, Some((at, Word::Stop))),
            1 => check_delete(seed, Some((at, Trouble::Cut)), None),
            _ => check_delete(seed, Some((at, Trouble::Fails(error))), None),
        };
    });
}

#[test]
#[ignore = "one job with all it says, by its seed"]
fn one_job() {
    let seed = std::env::var("SEED").unwrap().parse().unwrap();
    let mut case = case(seed);
    eprintln!("{:?} {:?} {:#?}", case.plan.act, case.choice, case.items);
    let mut says = None;
    let with = std::env::var("WITH").unwrap_or_default();
    let (at, mut rng) = if with.is_empty() { (0, Rng::new(1)) } else { some_call(seed) };
    match with.as_str() {
        "error" => {
            let error = *rng.of(&[libc::EIO, libc::ENOSPC, libc::EACCES, libc::EROFS]);
            eprintln!("error {error} at {at}");
            case.computer.trouble = Some((at, Trouble::Fails(error)));
        }
        "stop" => says = Some((at, Word::Stop)),
        "gone" => case.computer.trouble = goes(seed),
        _ => {}
    }
    eprintln!("{:?}", case.computer.trouble);
    if std::env::var("CHECK").is_ok() {
        check(seed, case.computer.trouble, says);
        return;
    }
    let model = Model::new(case.computer);
    let show = |what: &str| {
        eprintln!("--- {what}");
        for (path, what) in model.now().everything() {
            eprintln!(
                "  {path} {}",
                match what {
                    What::File(text) => String::from_utf8_lossy(&text).replace('\0', "0"),
                    What::Folder(_) => "/".into(),
                    What::Link(to) => to,
                    What::Special => "?".into(),
                }
            );
        }
    };
    show("before");
    let mut starter = Starter::new(&model, case.choice);
    starter.says = says;
    Job::new(&model, &mut starter, &case.plan).run(&case.items, Vec::new());
    let came = Came::of(starter.said);
    eprintln!("{came:#?}");
    show("after");
    let back = undo_with(&model, &case.plan, came.steps);
    eprintln!("{back:#?}");
    show("undone");
    let again = undo_with(&model, &case.plan, back.steps);
    eprintln!("{again:#?}");
    show("again");
}
