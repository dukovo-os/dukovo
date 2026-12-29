// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Unpacking. The archives here are what a worker says of one, so they can
//! say anything.

use file_inside::unpack::{Failed, Out, Thing, What as Inside};
use file_work::archive::{Trouble as Bad, Unpack};
use file_work::inside::Holds;
use file_work::lines;
use file_work::plan::Moment;
use file_work::said::NotKept;

use super::chance::{COUNT, contents, many};
use super::*;
use crate::files::{Kind, Lists};

const AT: &str = "/users/dana/a.zip";

/// What a worker says of an archive.
#[derive(Clone, Default)]
struct Archive(Vec<u8>);

impl Archive {
    fn say(mut self, out: &Out) -> Archive {
        lines::write(&mut self.0, out).unwrap();
        self
    }

    fn thing(self, path: &str, what: Inside) -> Archive {
        self.say(&Out::Thing(Thing { path: path.into(), what, ..Thing::default() }))
    }

    /// Bytes that come in pieces of five.
    fn bytes(mut self, bytes: &[u8]) -> Archive {
        for piece in bytes.chunks(5) {
            let taken = self.0.len() as u64;
            self = self.say(&Out::Bytes { count: piece.len(), taken });
            self.0.extend(piece);
        }
        self
    }

    fn file(self, path: &str, text: &str) -> Archive {
        self.thing(path, Inside::File).bytes(text.as_bytes()).say(&Out::End(None))
    }

    fn folder(self, path: &str) -> Archive {
        self.thing(path, Inside::Folder)
    }

    fn link(self, path: &str, to: &str) -> Archive {
        self.thing(path, Inside::Link(to.into()))
    }

    fn over(self, how: Option<Failed>) -> What {
        What::File(self.say(&Out::Over(how)).0)
    }

    fn locked(self, password: &str) -> What {
        let What::File(said) = self.over(None) else { unreachable!() };
        What::File([format!("locked {password}\n").into_bytes(), said].concat())
    }
}

fn archive() -> Archive {
    Archive::default()
}

fn with(archive: What) -> Model {
    let mut computer = computer(1);
    computer.put(AT, archive);
    Model::new(computer)
}

fn unpack() -> Plan {
    plan(Act::Unpack(Unpack::default()))
}

fn to(folder: &str) -> [Item; 1] {
    [Item { free: true, ..Item::going(AT, file_work::join(folder, "a")) }]
}

/// Unpacks `archive` in the home folder, and gives what is there then.
fn unpacked(archive: What) -> (Vec<String>, Came) {
    let model = with(archive);
    let came = run(&model, &unpack(), &to(HOME), Choice::LeaveOut);
    let mut list = list(&model, HOME);
    list.retain(|path| !path.starts_with(AT));
    (list.iter().map(|path| path.replacen("/users/dana/", "", 1)).collect(), came)
}

fn bad(came: &Came) -> Vec<(&str, Why)> {
    came.left.iter().map(|left| (&*left.path, left.why.clone())).collect()
}

#[test]
fn an_archive_becomes_a_folder_and_comes_back_off() {
    let made = archive()
        .say(&Out::Holds(Holds { things: 7, bytes: 40, ..Holds::default() }))
        .folder("photos/")
        .file("photos/one.jpg", "the first one")
        .file("./photos/deep/er//two.jpg", "another")
        .link("photos/deep/last", "../one.jpg")
        .thing("same.jpg", Inside::Same("photos/one.jpg".into()))
        .thing("own.jpg", Inside::Copy("photos/one.jpg".into()))
        .file("empty", "")
        .over(None);
    let model = with(made);
    let before = model.now().tree();
    let came = run(&model, &unpack(), &to(HOME), Choice::LeaveOut);
    let there = list(&model, "/users/dana/a");
    assert_eq!(
        there,
        [
            "/users/dana/a/empty = ",
            "/users/dana/a/own.jpg = the first one",
            "/users/dana/a/photos/",
            "/users/dana/a/photos/deep/",
            "/users/dana/a/photos/deep/er/",
            "/users/dana/a/photos/deep/er/two.jpg = another",
            "/users/dana/a/photos/deep/last -> ../one.jpg",
            "/users/dana/a/photos/one.jpg = the first one",
            "/users/dana/a/same.jpg = the first one",
        ]
    );
    let links = |path: &str| model.now().facts_of(path).unwrap().links;
    assert_eq!((links("/users/dana/a/same.jpg"), links("/users/dana/a/own.jpg")), (2, 1));
    assert_eq!((came.left.len(), came.ended.done, came.ended.of), (0, 7, 7));
    assert_eq!(came.ended.bytes, model.now().facts_of(AT).unwrap().seen.size);
    assert!(matches!(&came.steps[..], [Step::Made { path, .. }] if path == "/users/dana/a"));
    undo(&model, came.steps);
    assert_eq!(model.now().tree(), before);
}

#[test]
fn a_single_thing_comes_out_by_itself() {
    let (list, came) = unpacked(archive().file("notes/a.txt", "one").over(None));
    assert_eq!(list, ["notes/", "notes/a.txt = one"]);
    assert!(matches!(&came.steps[..], [Step::Made { path, .. }] if path == "/users/dana/notes"));
    let (list, _) = unpacked(archive().file("a.txt", "one").over(None));
    assert_eq!(list, ["a.txt = one"]);
    let (list, _) = unpacked(archive().over(None));
    assert_eq!(list, ["a/"]);
    // A link would lead to something else there.
    let (list, _) = unpacked(archive().link("a.txt", "plan.txt").over(None));
    assert_eq!(list, ["a/", "a/a.txt -> plan.txt"]);
    let made = archive().file("in/a.txt", "one").link("in/b", "../in/a.txt").over(None);
    assert_eq!(unpacked(made).0, ["a/", "a/in/", "a/in/a.txt = one", "a/in/b -> ../in/a.txt"]);
    // What is hidden would have an effect in a home, and nobody would see it.
    let (list, _) = unpacked(archive().file(".ssh/authorized_keys", "one").over(None));
    assert_eq!(list, ["a/", "a/.ssh/", "a/.ssh/authorized_keys = one"]);
    let (list, _) = unpacked(archive().file(".profile", "one").over(None));
    assert_eq!(list, ["a/", "a/.profile = one"]);
}

#[test]
fn a_name_that_is_taken_is_left_alone() {
    let mut computer = computer(1);
    computer.put(AT, archive().file("notes/a.txt", "new").over(None));
    computer.put("/users/dana/notes/a.txt", file("old"));
    let model = Model::new(computer);
    run(&model, &unpack(), &to(HOME), Choice::Replace);
    let there = list(&model, HOME);
    assert!(there.contains(&"/users/dana/notes/a.txt = old".into()), "{there:?}");
    assert!(there.contains(&"/users/dana/notes (2)/a.txt = new".into()), "{there:?}");
}

#[test]
fn nothing_in_an_archive_leads_out_of_its_folder() {
    let made = archive()
        .file("ok", "1")
        .file("../out", "2")
        .file("a/../../out", "3")
        .file("/users/dana/out", "4")
        .folder("..")
        .link("up", "..")
        .link("abs", "/users/dana")
        .link("a/far", "../../dana")
        .link("a/odd", "b/../../../dana")
        .link("empty", "")
        .link("in", "a")
        .file("in/through", "5")
        .thing("other", Inside::Same("../a.zip".into()))
        .thing("none", Inside::Same("not/there".into()))
        .thing("disk", Inside::Special)
        .over(None);
    let (list, came) = unpacked(made);
    assert_eq!(list, ["a/", "a/a/", "a/in -> a", "a/ok = 1"]);
    let outside = Why::Archive(Bad::Outside);
    let left = bad(&came);
    assert_eq!(left.iter().filter(|(_, why)| *why == outside).count(), 10, "{left:?}");
    for (path, why) in [
        ("/users/dana/a/in/through", Why::Taken),
        ("/users/dana/a/none", Why::Missing),
        ("/users/dana/a/disk", Why::Special),
        ("/users/dana/a/../out", outside.clone()),
        ("/users/dana/a/up", outside),
    ] {
        assert!(left.contains(&(path, why)), "{path} {left:?}");
    }
    assert_eq!(came.ended.left, 13);
}

#[test]
fn a_second_name_of_a_link_leads_no_further_than_the_link() {
    let made = archive()
        .file("ok", "1")
        .link("in/er/link", "../../ok")
        .thing("in/er/same", Inside::Same("in/er/link".into()))
        .thing("in/up", Inside::Same("in/er/link".into()))
        .thing("top", Inside::Same("in/er/link".into()))
        .over(None);
    let (list, came) = unpacked(made);
    let links = ["a/in/er/link -> ../../ok", "a/in/er/same -> ../../ok"];
    assert_eq!(list, ["a/", "a/in/", "a/in/er/", links[0], links[1], "a/ok = 1"]);
    let outside = Why::Archive(Bad::Outside);
    assert_eq!(
        bad(&came),
        [("/users/dana/a/in/up", outside.clone()), ("/users/dana/a/top", outside)]
    );
}

#[test]
fn what_comes_out_says_where_the_archive_came_from() {
    let marks = vec![("user.xdg.origin.url", b"https://example.org/a.zip".to_vec())];
    let mut computer = computer(1);
    let made = archive().file("run", "1").file("in/run", "2").file("plain", "").over(None);
    computer.put(AT, made);
    computer.give_marks(AT, marks.clone());
    let model = Model::new(computer);
    for folder in [HOME, STICK] {
        let came = run(&model, &unpack(), &to(folder), Choice::LeaveOut);
        assert_eq!(bad(&came), []);
    }
    for file in ["run", "in/run", "plain"] {
        let of = |folder| model.now().marks_of(&format!("{folder}/a/{file}"));
        assert_eq!((of(HOME), of(STICK)), (marks.clone(), Vec::new()), "{file}");
    }
}

#[test]
fn a_name_that_no_file_can_have_becomes_one_that_it_can() {
    let long = "x".repeat(3000);
    let made = archive().file("a\0b", "1").file(&long, "2").file("c\0/d", "3").over(None);
    let (list, came) = unpacked(made);
    let cut = format!("a/{} = 2", "x".repeat(255));
    assert_eq!(list, ["a/", "a/a_b = 1", "a/c_/", "a/c_/d = 3", &cut]);
    assert_eq!(bad(&came), []);
    // A path that no program could open, and names of nothing.
    let long = "in/".repeat(1500);
    let made = archive().file("a", "1").file(&long, "2").file(".", "3").link("", "a").over(None);
    let (list, came) = unpacked(made);
    assert_eq!(list, ["a = 1"]);
    let shown = format!("/users/dana/{}", &long[..4096]);
    let left = [(&*shown, Why::Name), ("/users/dana/.", Why::Name), ("/users/dana", Why::Name)];
    assert_eq!(bad(&came), left);
    // Of many such, some are named and all are counted.
    let many = (0..20).fold(archive().file("a", "1"), |made, _| made.file(&long, ""));
    let (_, came) = unpacked(many.over(None));
    assert_eq!((came.left.len(), came.ended.left), (15, 20));
}

#[test]
fn what_comes_twice_is_there_once_as_it_came_last() {
    let made = archive()
        .file("a", "old")
        .file("b", "stays")
        .thing("c", Inside::Same("b".into()))
        .file("b", "new")
        .file("a", "new")
        .folder("d")
        .file("d", "a file")
        .file("a/e", "in a file")
        .thing("a", Inside::Same("a".into()))
        .over(None);
    let (list, came) = unpacked(made);
    assert_eq!(list, ["a/", "a/a = new", "a/b = new", "a/c = stays", "a/d/"]);
    let left = [("/users/dana/a/d", Why::Taken), ("/users/dana/a/a/e", Why::Taken)];
    assert_eq!(bad(&came), left);
}

#[test]
fn a_drive_that_takes_fewer_names_gets_all_files() {
    let model = with(
        archive()
            .file("Read?", "1")
            .file("read_", "2")
            .file("Docs/a", "3")
            .file("docs/b", "4")
            .thing("docs/same", Inside::Same("read_".into()))
            .link("link", "docs/a")
            .over(None),
    );
    let came = run(&model, &unpack(), &to(STICK), Choice::LeaveOut);
    let there = list(&model, "/volumes/STICK/a");
    assert_eq!(
        there,
        [
            "/volumes/STICK/a/Docs/",
            "/volumes/STICK/a/Docs/a = 3",
            "/volumes/STICK/a/Docs/b = 4",
            "/volumes/STICK/a/Docs/same = 2",
            "/volumes/STICK/a/Read_ = 1",
            "/volumes/STICK/a/read_ (2) = 2",
        ]
    );
    assert_eq!(bad(&came), [("/volumes/STICK/a/link", Why::NoLinks)]);
    assert_eq!(came.ended.not_kept, [NotKept::Names]);
}

#[test]
fn a_broken_archive_gives_what_it_has_and_says_so() {
    let some = || archive().file("a", "1").thing("b", Inside::File).bytes(b"half of it");
    let damaged = Why::Archive(Bad::Damaged);
    // One file of it, the rest of it, and the worker.
    let (list, came) = unpacked(some().say(&Out::End(Some(Failed::Damaged))).over(None));
    assert_eq!(list, ["a = 1"]);
    assert_eq!(bad(&came), [("/users/dana/b", damaged.clone())]);
    let over = Some(Failed::Damaged);
    let (list, came) = unpacked(some().say(&Out::End(over)).folder("c").over(over));
    assert_eq!(list, ["a/", "a/a = 1", "a/c/"]);
    assert_eq!(bad(&came), [("/users/dana/a/b", damaged.clone()), (AT, damaged.clone())]);
    let (list, came) = unpacked(What::File(some().0));
    assert_eq!(list, ["a = 1"]);
    assert_eq!(bad(&came), [(AT, damaged)]);
    // Nothing came out: then nothing is there.
    let (list, came) = unpacked(archive().over(Some(Failed::Method)));
    assert_eq!((list.len(), came.steps.len()), (0, 0));
    assert_eq!(bad(&came), [(AT, Why::Archive(Bad::Method))]);
}

#[test]
fn a_locked_archive_asks_until_the_password_is_right() {
    let plan = unpack();
    let asks = |passwords: &[&'static str]| {
        let model = with(archive().file("a", "secret").locked("right"));
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        starter.passwords = passwords.to_vec();
        Job::new(&model, &mut starter, &plan).run(&to(HOME), Vec::new());
        let came = Came::of(starter.said);
        let asked: Vec<bool> = came
            .said
            .iter()
            .filter_map(|said| match said {
                Report::Locked { wrong, .. } => Some(*wrong),
                _ => None,
            })
            .collect();
        (asked, model.now().facts_of("/users/dana/a").is_some(), came.ended.how)
    };
    assert_eq!(asks(&[]), (vec![false], false, How::Stopped));
    assert_eq!(asks(&["right", "wrong"]), (vec![false, true], true, How::Done));
}

#[test]
fn an_archive_that_swells_waits_for_a_yes() {
    let many = (0..150).fold(archive(), |archive, at| archive.folder(&format!("a/{at}")));
    let (list, came) = unpacked(many.over(None));
    assert_eq!((list.len(), came.held()), (151, vec![Why::Archive(Bad::Swells)]));
    // So do the folders that no more than a name tells of.
    let deep = |at: usize| format!("{at}{}/file", "/in".repeat(50));
    let few = (0..3).fold(archive(), |archive, at| archive.file(&deep(at), ""));
    let (list, came) = unpacked(few.over(None));
    assert_eq!((list.len(), came.held()), (157, vec![Why::Archive(Bad::Swells)]));
    // The size of the archive counts, and here its bytes are in it: so many
    // that it is not honest come out where it is all one hard link.
    let (list, came) = unpacked(archive().file("a", &"\0".repeat(5000)).over(None));
    assert_eq!((list.len(), came.held().len()), (1, 0));
}

#[test]
fn files_have_the_rights_and_times_of_the_archive_but_no_more_than_the_person_gives() {
    let thing = |path: &str, what, mode| {
        let changed = Some(1_000_000);
        Out::Thing(Thing { path: path.into(), what, changed, mode: Some(mode), locked: false })
    };
    let model = with(
        archive()
            .say(&thing("in", Inside::Folder, 0o40_555))
            .say(&thing("in/", Inside::Folder, 0o40_000))
            .say(&thing("in/run", Inside::File, 0o106_777))
            .say(&Out::End(None))
            .say(&thing("in/mine", Inside::File, 0o100_400))
            .say(&Out::End(None))
            .file("other", "")
            .over(None),
    );
    run(&model, &unpack(), &to(HOME), Choice::LeaveOut);
    let facts = |path: &str| model.now().facts_of(&format!("/users/dana/a/{path}")).unwrap();
    for (path, kind, mode) in
        [("in", Kind::Folder, 0o700), ("in/run", Kind::File, 0o755), ("in/mine", Kind::File, 0o400)]
    {
        let facts = facts(path);
        assert_eq!((facts.kind, facts.mode), (kind, mode), "{path}");
        assert_eq!(facts.seen.modified, Moment(1_000_000, 0), "{path}");
    }
}

/// The owner of the shared folder said who may use what is in it; whoever
/// packed the archive said only who may use it where they were.
#[test]
fn what_is_unpacked_in_a_shared_folder_is_for_its_people() {
    let packed = archive()
        .say(&Out::Thing(Thing {
            path: "letter".into(),
            what: Inside::File,
            changed: None,
            mode: Some(0o100_600),
            locked: false,
        }))
        .say(&Out::End(None))
        .file("other", "")
        .over(None);
    let model = with(packed);
    let list = super::chance::shared_with(1001);
    let lists = Lists { access: Some(list.clone()), inherited: Some(list) };
    model.now().put(&format!("{SHARED}/ours"), folder());
    model.now().give(&format!("{SHARED}/ours"), (1000, 1000), 0o770);
    model.now().give_lists(&format!("{SHARED}/ours"), lists);
    let came = run(&model, &unpack(), &to(&format!("{SHARED}/ours")), Choice::LeaveOut);
    assert_eq!(came.left, []);
    for (path, mode) in [("", 0o770), ("/letter", 0o660), ("/other", 0o660)] {
        let facts = model.now().facts_of(&format!("{SHARED}/ours/a{path}"));
        assert_eq!(facts.unwrap().mode, mode, "{path}");
    }
}

#[test]
fn holes_stay_holes() {
    let text = format!("start{}end{}", "\0".repeat(21), "\0".repeat(9));
    let (list, _) = unpacked(archive().file("a", &text).over(None));
    assert_eq!(list, [format!("a = {text}")]);
}

/// An archive by chance, honest or not, and what its files hold.
fn by_chance(rng: &mut Rng) -> (Archive, BTreeSet<Vec<u8>>) {
    const NAMES: [&str; 12] =
        ["a", "A", "b", "in/a", "in/b", "in/c/d", "In/a", "x?", "../z", "in", "in/c", "/r"];
    let mut held = BTreeSet::new();
    let mut archive = archive();
    for at in 0..rng.below(9) {
        let name = *rng.of(&NAMES);
        archive = match rng.below(8) {
            0 => archive.folder(name),
            1 => archive.link(name, rng.of(&["a", "../a", "../../a", "b", "/a"])),
            2 => archive.thing(name, Inside::Same((*rng.of(&NAMES)).into())),
            _ => {
                let text = format!("new {at}{}#", "\0".repeat(rng.below(12)));
                held.insert(text.clone().into_bytes());
                archive.file(name, &text)
            }
        };
    }
    (archive, held)
}

/// Unpacks an archive by chance, with `trouble`, and gives how many calls
/// it took.
fn check(seed: u64, trouble: Option<(u64, Trouble)>, says: Option<(u64, Word)>) -> u64 {
    let mut rng = Rng::new(seed ^ 0x2170);
    let mut computer = computer(seed);
    let (archive, held) = by_chance(&mut rng);
    let over = if rng.one_in(5) { Some(Failed::Damaged) } else { None };
    computer.put(AT, archive.over(over));
    let into = *rng.of(&[HOME, STICK, DISK, NAS]);
    for name in ["a", "in"] {
        if rng.one_in(3) {
            computer.put(&file_work::join(into, name), file(name));
        }
    }
    let gone = matches!(trouble, Some((_, Trouble::Gone(_))));
    computer.trouble = trouble;
    let before = computer.everything();
    let known = contents(&before);
    let model = Model::new(computer);
    let plan = unpack();
    let mut starter = Starter::new(&model, Choice::LeaveOut);
    starter.says = says;
    Job::new(&model, &mut starter, &plan).run(&to(into), Vec::new());
    let came = Came::of(starter.said);
    model.now().put_in();
    let calls = model.now().calls;
    let cut = model.cut.lock().unwrap().take();
    for (when, now) in
        [("after", Some(model.now().everything())), ("cut", cut.map(|cut| cut.everything()))]
    {
        let Some(now) = now else { continue };
        for (path, what) in &before {
            // The folder that got it has a new time, and no more.
            let is_same = now.get(path) == Some(what) || matches!(what, What::Folder(_));
            assert!(is_same, "{seed}: {when}: {path}");
        }
        for (path, what) in now.iter().filter(|(path, _)| !before.contains_key(*path)) {
            let part = path.split('/').any(file_work::names::is_part);
            assert!(!part || when == "cut", "{seed}: {path} is left");
            let top =
                path.strip_prefix(into).unwrap_or_else(|| panic!("{seed}: {path} is outside"));
            if let What::File(text) = what {
                let is_whole = held.contains(text) || known.contains(text);
                assert!(part || is_whole, "{seed}: {when}: {top} is not whole");
            }
        }
    }
    if into != NAS && !gone {
        let made = model.now().tree();
        let back = undo(&model, came.steps);
        assert_eq!(back.left, [], "{seed}: undo leaves nothing");
        let tree: BTreeMap<_, _> = model.now().tree();
        let same = |(path, what): (&String, &What)| before.get(path) == Some(what);
        assert!(
            tree.iter().all(|(path, what)| same((path, what)) || matches!(what, What::Folder(_)))
        );
        undo(&model, back.steps);
        assert!(model.now().tree() == made, "{seed}: redo makes the same");
    }
    calls
}

/// Whether nothing that is half done is in `computer`.
pub(super) fn is_clean(computer: &Computer) -> bool {
    !computer.everything().keys().any(|path| path.split('/').any(file_work::names::is_part))
}

/// A call by chance in the job of `seed`.
fn some_call(seed: u64) -> (u64, Rng) {
    let mut rng = Rng::new(seed.wrapping_add(78));
    let calls = check(seed, None, None);
    (1 + rng.next() % calls, rng)
}

#[test]
fn no_archive_and_no_trouble_harms_what_is_there() {
    many(COUNT / 2, |seed| {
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
fn a_cut_off_unpacking_goes_on() {
    many(COUNT / 4, |seed| {
        let (at, mut rng) = some_call(seed);
        let mut computer = computer(seed);
        computer.put(AT, by_chance(&mut Rng::new(seed)).0.over(None));
        let whole = Model::new(computer.clone());
        run(&whole, &unpack(), &to(DISK), Choice::LeaveOut);
        computer.trouble = Some((at, Trouble::Cut));
        let model = Model::new(computer);
        let plan = unpack();
        let mut starter = Starter::new(&model, Choice::LeaveOut);
        Job::new(&model, &mut starter, &plan).run(&to(DISK), Vec::new());
        let Some(cut) = model.cut.lock().unwrap().take() else { return };
        let mut items = to(DISK);
        if let Some((_, to, _)) = starter.named.into_iter().next() {
            items[0] = Item::going(AT, to);
        }
        let model = Model::new(cut);
        let goes_on = !rng.one_in(4);
        run(
            &model,
            &Plan { going_on: goes_on, clearing: !goes_on, ..plan },
            &items,
            Choice::LeaveOut,
        );
        assert!(is_clean(&model.now()), "{seed}");
        assert!(!goes_on || model.now().tree() == whole.now().tree(), "{seed}");
    });
}

/// Whoever puts links in its way: it writes nothing but below the folder
/// that it unpacks into.
#[test]
fn nobody_leads_it_elsewhere_meanwhile() {
    many(COUNT / 2, |seed| {
        let (at, mut rng) = some_call(seed);
        let mut computer = computer(seed);
        computer.put(AT, by_chance(&mut Rng::new(seed ^ 0x2170)).0.over(None));
        computer.put(&file_work::join(ELSEWHERE, "kept"), file("elsewhere"));
        computer.others.in_ = vec![HOME.into()];
        computer.others.parts = rng.one_in(2);
        let elsewhere = |computer: &Computer| {
            let tree = computer.everything().into_iter();
            tree.filter(|(path, _)| file_work::is_in(path, ELSEWHERE)).collect::<Vec<_>>()
        };
        let theirs = elsewhere(&computer);
        computer.trouble = Some((at, Trouble::Others(rng.next())));
        let model = Model::new(computer);
        let came = run(&model, &unpack(), &to(HOME), Choice::LeaveOut);
        assert_eq!(elsewhere(&model.now()), theirs, "{seed}: {:?}", model.now().others.did);
        undo(&model, came.steps);
        assert_eq!(elsewhere(&model.now()), theirs, "{seed}: undo: {:?}", model.now().others.did);
        let now = model.now();
        assert!(now.others.parts || is_clean(&now), "{seed}: {:?}", now.others.did);
    });
}
