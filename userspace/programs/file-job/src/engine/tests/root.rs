// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Jobs that run as root after an administrator's yes: that is for the
//! files as they were at that moment, and what is made belongs to whoever
//! has the folder it is in.

use super::chance::{COUNT, Case, case, contents, folders_of, many};
use super::*;

/// The plan with the yes given now, and the clock two seconds on: FAT keeps
/// its times no finer.
fn as_root(model: &Model, act: Act) -> Plan {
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
    assert_eq!(came.left, [Left { path: item.path, to: item.to, why: Why::Changed }]);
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
