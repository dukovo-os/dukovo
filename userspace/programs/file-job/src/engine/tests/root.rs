// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Jobs that run as root after an administrator's yes: that is for the
//! files as they were at that moment, and what is made belongs to whoever
//! has the folder it is in.

use file_work::plan::Moment;
use file_work::split;

use super::super::make::give_folder;
use super::chance::{COUNT, Case, case, contents, folders_of, many};
use super::*;
use crate::files::{Files, Lists, reach};

/// The plan with the yes given now, and the clock two seconds on: FAT keeps
/// its times no finer.
pub(super) fn as_root(model: &Model, act: Act) -> Plan {
    let mut now = model.now();
    let yes = now.tick();
    now.tick();
    now.tick();
    Plan { as_of: Some(yes), ..plan(act) }
}

const ERIN: (u32, u32) = (1001, 1001);

#[test]
fn what_is_made_belongs_to_whoever_has_the_folder() {
    let mut computer = computer(1);
    computer.put("/users/dana/src/tool", file("tool"));
    computer.give("/users/dana/src/tool", (1000, 1000), 0o4755);
    computer.put("/users/dana/src/link", What::Link("tool".into()));
    computer.put("/users/erin/in", folder());
    computer.give("/users/erin/in", ERIN, 0o700);
    let model = Model::new(computer);
    let made = [
        (Act::Copy, Item::going("/users/dana/src", "/users/erin/in/src")),
        (Act::MakeFolder, Item::going("", "/users/erin/in/new")),
        (Act::MakeFile, Item::going("", "/users/erin/in/empty")),
        (Act::Link, Item::going("/users/dana/src", "/users/erin/in/link")),
    ];
    for (act, item) in made {
        let came = run(&model, &as_root(&model, act), &[item], Choice::LeaveOut);
        assert_eq!(came.left, []);
    }
    let computer = model.now();
    for name in ["src", "src/tool", "src/link", "new", "empty", "link"] {
        let facts = computer.facts_of(&format!("/users/erin/in/{name}")).unwrap();
        assert_eq!(facts.owner, ERIN, "{name}");
        assert_eq!(facts.mode & 0o7000, 0, "{name} runs as nobody else");
    }
}

/// A program that knows what will be copied can give anyone the right to
/// write to it first.
#[test]
fn nobody_else_writes_to_what_root_copied() {
    let mut computer = computer(1);
    let list = Some(chance::shared_with(1001));
    let lists = Lists { access: list.clone(), inherited: list };
    let text = file("anyone's to write");
    for (path, what) in [
        ("/users/dana/open.toml", text.clone()),
        ("/users/dana/open.d", folder()),
        ("/users/dana/open.d/a.toml", text),
    ] {
        computer.put(path, what);
        computer.give(path, (1000, 1000), 0o777);
        computer.give_lists(path, lists.clone());
    }
    computer.put("/system/settings/app", folder());
    let model = Model::new(computer);
    for act in [Act::Copy, Act::Move] {
        let into = format!("/system/settings/app/{act:?}");
        model.now().put(&into, folder());
        model.now().give(&into, (0, 0), 0o755);
        let items = ["open.toml", "open.d"]
            .map(|name| Item::going(format!("/users/dana/{name}"), format!("{into}/{name}")));
        let came = run(&model, &as_root(&model, act), &items, Choice::LeaveOut);
        assert_eq!(came.left, []);
        for name in ["open.toml", "open.d", "open.d/a.toml"] {
            let path = format!("{into}/{name}");
            let facts = model.now().facts_of(&path).unwrap();
            assert_eq!((facts.owner, facts.mode & 0o777), ((0, 0), 0o755), "{path}");
            assert_eq!(model.now().lists_of(&path), Some(Lists::default()), "{path}");
        }
    }
}

/// Whoever has a file open can write to it whatever its rights become, and
/// so can whoever has another name of it. So what goes to the settings is
/// always another file.
#[test]
fn what_root_moves_to_the_settings_is_a_new_file() {
    let settings = "/system/settings/app.toml";
    for from in ["/users/dana/app.toml", "/shared/team/app.toml"] {
        let mut computer = computer(1);
        computer.put(from, file("one"));
        computer.give(from, (1000, 1000), 0o666);
        computer.put("/system/settings", folder());
        computer.give("/system/settings", (0, 0), 0o755);
        let model = Model::new(computer);
        let (above, name) = split(from).unwrap();
        let held = model.open(&reach(&model, above).unwrap(), name).unwrap();
        let plan = as_root(&model, Act::Move);
        let came = run(&model, &plan, &[Item::going(from, settings)], Choice::LeaveOut);
        assert_eq!(came.left, []);
        // Its old owner still has it open.
        let _ = model.write(&held, 0, b"two");
        assert_eq!(
            list(&model, "/system"),
            ["/system/settings/", "/system/settings/app.toml = one"]
        );
        let computer = model.now();
        assert!(computer.look(from).is_none(), "{from}");
        let facts = computer.facts_of(settings).unwrap();
        assert_eq!((facts.owner, facts.mode & 0o777), ((0, 0), 0o644), "{from}");
        assert!(matches!(&came.steps[..], [Step::Moved { .. }]), "{:?}", came.steps);
    }
}

/// A move takes no time where it gives nobody a right that they had not.
#[test]
fn what_root_moves_among_one_owners_folders_stays_as_it_is() {
    const BEN: (u32, u32) = (1002, 1002);
    for (from, into, mode, stays) in [
        // Within one home.
        (("/users/erin/a", ERIN, 0o755), ("/users/erin/b", ERIN), 0o755, true),
        // Between folders of root's, and to one that everyone writes in.
        (("/shared/a", (0, 0), 0o755), ("/shared/b", (0, 0)), 0o755, true),
        (("/users/erin/a", ERIN, 0o777), ("/shared/b", (0, 0)), 0o1777, true),
        // From where others put things to where they do not.
        (("/shared/a", (0, 0), 0o1777), ("/shared/b", (0, 0)), 0o755, false),
        (("/shared/a", (0, 0), 0o775), ("/shared/b", (0, 0)), 0o755, false),
        (("/users/erin/a", ERIN, 0o755), ("/shared/b", (0, 0)), 0o755, false),
    ] {
        let mut computer = computer(1);
        for (path, owner, mode) in [from, (into.0, into.1, mode)] {
            computer.put(path, folder());
            computer.give(path, owner, mode);
        }
        let (old, new) = (format!("{}/file", from.0), format!("{}/file", into.0));
        computer.put(&old, file("ben's"));
        computer.give(&old, BEN, 0o664);
        let model = Model::new(computer);
        let plan = as_root(&model, Act::Move);
        let came = run(&model, &plan, &[Item::going(&*old, &*new)], Choice::LeaveOut);
        assert_eq!(came.left, []);
        let facts = model.now().facts_of(&new).unwrap();
        let (whose, rights) = if stays { (BEN, 0o664) } else { (into.1, 0o644) };
        assert_eq!((facts.owner, facts.mode & 0o777), (whose, rights), "{old} to {new}");
        assert!(model.now().look(&old).is_none(), "{old}");
    }
}

#[test]
fn a_yes_is_for_the_files_as_they_were() {
    let mut computer = computer(1);
    for name in ["same", "written", "replaced", "deep/same", "deep/new"] {
        computer.put(&format!("/shared/from/{name}"), file(name));
    }
    let model = Model::new(computer);
    let seen = |path: &str| Some(model.now().facts_of(path).unwrap().seen);
    let items = ["same", "written", "replaced", "deep"].map(|name| {
        let path = format!("/shared/from/{name}");
        Item { seen: seen(&path), ..Item::new(path) }
    });
    let plan = as_root(&model, Act::Delete);
    {
        let mut computer = model.now();
        computer.write_new("/shared/from/written", b"later".to_vec());
        computer.take("/shared/from/replaced");
        computer.put("/shared/from/replaced", file("another"));
        computer.write_new("/shared/from/deep/new", b"later too".to_vec());
    }
    let came = run(&model, &plan, &items, Choice::LeaveOut);
    let stay = [
        "/shared/from/",
        "/shared/from/deep/",
        "/shared/from/deep/new = later too",
        "/shared/from/replaced = another",
        "/shared/from/written = later",
    ];
    assert_eq!(list(&model, SHARED), stay);
    let left: BTreeSet<_> = came.left.iter().map(|left| left.path.clone()).collect();
    let changed = ["deep/new", "replaced", "written"].map(|name| format!("/shared/from/{name}"));
    assert_eq!(left, changed.into());
    assert!(came.left.iter().all(|left| left.why == Why::Changed), "{:?}", came.left);
}

/// A link of somebody's stays theirs, and one that came after the yes, or a
/// file in its place, is not touched.
#[test]
fn a_link_is_pointed_elsewhere_for_its_owner() {
    let link = "/users/dana/link";
    for (then, leads) in [(None, "/b"), (Some(What::Link("/c".into())), "/c")] {
        let mut computer = computer(1);
        computer.put(link, What::Link("/a".into()));
        let owner = computer.facts_of(link).unwrap().owner;
        let model = Model::new(computer);
        let plan = as_root(&model, Act::Point("/b".into()));
        let item = Item { seen: Some(model.now().facts_of(link).unwrap().seen), ..Item::new(link) };
        if let Some(then) = &then {
            let mut computer = model.now();
            computer.take(link);
            computer.put(link, then.clone());
        }
        let came = run(&model, &plan, &[item], Choice::LeaveOut);
        assert_eq!(model.now().what(link), Some(&What::Link(leads.into())));
        assert_eq!(model.now().facts_of(link).unwrap().owner, owner);
        assert_eq!(came.left.len(), usize::from(then.is_some()));
    }
}

/// The folder it goes into is the one of the yes too.
#[test]
fn another_folder_in_the_place_of_the_goal_gets_nothing() {
    let mut computer = computer(1);
    computer.put("/users/dana/a", file("one"));
    computer.put("/users/dana/in", folder());
    let into = computer.facts_of("/users/dana/in").unwrap().id();
    computer.take("/users/dana/in");
    computer.put("/users/dana/in", folder());
    let model = Model::new(computer);
    let item = Item { into: Some(into), ..Item::going("/users/dana/a", "/users/dana/in/a") };
    let plan = as_root(&model, Act::Copy);
    let came = run(&model, &plan, std::slice::from_ref(&item), Choice::LeaveOut);
    assert_eq!(came.left, [Left { path: item.path, to: item.to, why: Why::Changed, entry: None }]);
    assert!(model.now().look("/users/dana/in/a").is_none());
}

/// What somebody writes after the yes, at whatever moment, is neither copied
/// nor moved nor deleted.
#[test]
fn nothing_that_came_after_the_yes_is_touched() {
    many(COUNT, |seed| {
        let mut rng = Rng::new(seed.wrapping_add(78));
        let Case { mut computer, plan, mut items, choice } = case(seed);
        computer.others.in_ = folders_of(&items[0]);
        let act = rng.of(&[plan.act.clone(), Act::Delete, Act::Trash]).clone();
        if matches!(act, Act::Delete | Act::Trash) {
            items.iter_mut().for_each(|item| item.to = None);
        }
        let model = Model::new(computer);
        let plan = as_root(&model, act);
        let twin = Model::new(model.now().clone());
        run(&twin, &plan, &items, choice);
        let calls = twin.now().calls;
        model.now().trouble = Some((1 + rng.next() % calls, Trouble::Others(rng.next())));
        let before = contents(&model.now().everything());
        let came = run(&model, &plan, &items, choice);
        let now = model.now();
        let did = &now.others.did;
        for text in &now.others.wrote {
            let all = now.everything().into_values();
            let count = all.filter(|what| *what == What::File(text.clone())).count();
            assert_eq!(count, 1, "{seed}: {:?} {:?}: {did:?}", plan.act, came.left);
        }
        if plan.act != Act::Delete && !chance::may_lose(&came.said, choice) {
            let kept = contents(&now.everything());
            let lost = before.difference(&kept).filter(|text| !now.others.took.contains(*text));
            assert_eq!(lost.count(), 0, "{seed}: {:?}: {did:?}", plan.act);
        }
    });
}

/// What was left out, and why.
fn left_of(came: &Came) -> Vec<(String, Why)> {
    came.left.iter().map(|left| (left.path.clone(), left.why.clone())).collect()
}

/// A computer or camera whose clock is ahead of this one writes files that
/// have a time after the yes.
#[test]
fn what_was_shown_is_taken_though_its_time_is_ahead() {
    for act in [Act::Copy, Act::Move, Act::Trash, Act::Delete] {
        // Of what is in a folder nothing was shown, so there the time has to
        // be ahead of the clock as it is now.
        for (top, has_all) in [(STICK, true), (DISK, false)] {
            let mut computer = computer(1);
            let at = |name: &str| format!("{top}/{name}");
            computer.put(&at("one"), file("one"));
            computer.put(&at("day"), folder());
            computer.put(&at("day/two"), file("two"));
            computer.set_modified(&at("day/two"), Moment(4_000_000_000, 0));
            let model = Model::new(computer);
            let shown = |name: &str| {
                let seen = model.now().facts_of(&at(name)).map(|facts| facts.seen);
                let goes = matches!(act, Act::Copy | Act::Move);
                let to = goes.then(|| format!("{HOME}/{name}"));
                Item { seen, to, ..Item::new(at(name)) }
            };
            let items = [shown("one"), shown("day")];
            let plan = Plan { as_of: Some(Moment(1, 0)), ..plan(act.clone()) };
            let came = run(&model, &plan, &items, Choice::LeaveOut);
            // Only what is copied or deleted has its files looked at one by
            // one.
            let whole = has_all || act == Act::Trash;
            let two = [(at("day/two"), Why::Changed)];
            assert_eq!(left_of(&came), if whole { &[][..] } else { &two }, "{act:?} {top}");
            assert_eq!(model.now().look(&at("one")).is_some(), act == Act::Copy, "{act:?} {top}");
        }
    }
}

#[test]
fn what_was_not_shown_as_it_is_stays_whatever_its_time_says() {
    for top in [STICK, DISK] {
        let mut computer = computer(1);
        let path = format!("{top}/one");
        computer.put(&path, file("one"));
        let model = Model::new(computer);
        let seen = model.now().facts_of(&path).map(|facts| facts.seen);
        let plan = Plan { as_of: Some(Moment(1, 0)), ..plan(Act::Delete) };
        // There was nothing when the administrator was asked.
        let came = run(&model, &plan, &[Item::new(&path)], Choice::LeaveOut);
        assert_eq!(left_of(&came), [(path.clone(), Why::Changed)]);
        let held = model.open(&reach(&model, top).unwrap(), "one").unwrap();
        model.write(&held, 3, b" and more").unwrap();
        let came = run(&model, &plan, &[Item { seen, ..Item::new(&path) }], Choice::LeaveOut);
        assert_eq!(left_of(&came), [(path.clone(), Why::Changed)]);
        assert!(model.now().look(&path).is_some());
    }
}

/// Whoever has a folder can put something else in it in place of what root
/// has just made there.
#[test]
fn only_an_empty_folder_is_given_away_as_a_new_one() {
    let mut computer = computer(1);
    for (path, owner) in [("/shared/made", (0, 0)), ("/shared/work", ERIN)] {
        computer.put(path, folder());
        computer.give(path, owner, 0o700);
    }
    computer.put("/shared/work/plan", file("text"));
    let model = Model::new(computer);
    let shared = reach(&model, SHARED).unwrap();
    let give = |name| give_folder(&model, &shared, name, Some(0o755), Some((1000, 1000)));
    let is = |path: &str| {
        let facts = model.now().facts_of(path).unwrap();
        (facts.owner, facts.mode & 0o777)
    };
    give("made").unwrap();
    assert_eq!(is("/shared/made"), ((1000, 1000), 0o755));
    assert!(give("work").is_err());
    assert_eq!(is("/shared/work"), (ERIN, 0o700));
}
