// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A job in a process of its own: how its plan comes, and from whom it
//! hears while it runs.

use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, Write};

use file_work::ask::ITEMS_MAX;
use file_work::plan::{Act, Item, Plan, Step, VERSION, Word};
use file_work::said::Report;
use file_work::{join, lines, places, split};

use crate::bins;
use crate::engine::Job;
use crate::files::Files;
use crate::talk::{Lines, Talk};

/// All that a job is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The plan.
    pub plan: Plan,
    /// What it is about.
    pub items: Vec<Item>,
    /// The steps to undo.
    pub steps: Vec<Step>,
}

/// Reads a plan and what it is about, up to [`Word::Begin`].
///
/// # Errors
///
/// What is wrong with it, in words for whoever started the job.
pub fn read(from: &mut impl BufRead) -> Result<Asked, String> {
    let wrong = |e: std::io::Error| format!("the plan cannot be read: {e}");
    let plan: Plan = lines::read(from).map_err(wrong)?.ok_or("there is no plan")?;
    if plan.version != VERSION {
        return Err(format!("the plan is of version {}, this is {VERSION}", plan.version));
    }
    let mut asked = Asked { plan, items: Vec::new(), steps: Vec::new() };
    loop {
        match lines::read(from).map_err(wrong)?.ok_or("the plan has no end")? {
            Word::Items(more) if asked.plan.act != Act::Undo => asked.items.extend(more),
            Word::Steps(more) if asked.plan.act == Act::Undo => asked.steps.extend(more),
            Word::Begin => return Ok(asked),
            _ => return Err("the plan has a word that belongs in none".into()),
        }
        if asked.items.len() > ITEMS_MAX {
            return Err(format!("the plan has more than {ITEMS_MAX} items"));
        }
    }
}

/// Does the work that is asked for on `from`, and says how it goes to `to`.
/// What is said to it while it runs comes on `words`: from whoever asked for
/// the work, which for a job as root is not who wrote its plan. Without
/// them it comes on `from`.
///
/// # Errors
///
/// As [`read`]'s. Then nothing was done.
pub fn run<F: Files>(
    files: &F,
    mut from: Box<dyn BufRead + Send>,
    words: Option<Box<dyn BufRead + Send>>,
    to: impl Write,
) -> Result<(), String> {
    let mut asked = read(&mut from)?;
    let as_root = asked.plan.as_of.is_some();
    if as_root && words.is_none() {
        return Err("a plan that an administrator allowed comes from another than its words".into());
    }
    let mut talk = Lines::new(words.unwrap_or(from), to);
    // authd(8) did the same before it asked the administrator.
    if !as_root {
        // An app has what it was handed, and nothing that a link on the way
        // leads to.
        if !asked.plan.through_none {
            asked.follow_links(files);
        }
        if let Some(kept) = asked.kept() {
            talk.say(Report::Kept(kept.to_owned()));
            return Ok(());
        }
    }
    talk.say(Report::On(asked.disks(files).into_iter().collect()));
    let Asked { plan, items, steps } = asked;
    Job::new(files, &mut talk, &plan).run(&items, steps);
    Ok(())
}

impl Asked {
    /// Has each path go through no link: a job goes through none. A person
    /// may have come to a folder by one.
    fn follow_links<F: Files>(&mut self, files: &F) {
        let mut known: HashMap<String, Option<String>> = HashMap::new();
        let mut follow = |path: &mut String| {
            let Some((folder, name)) = split(path) else { return };
            if !known.contains_key(folder) {
                // One that is not there is missed when its item is done.
                let real = files.real(folder).ok().filter(|real| real != folder);
                known.insert(folder.to_owned(), real);
            }
            if let Some(Some(real)) = known.get(folder) {
                *path = join(real, name);
            }
        };
        for item in &mut self.items {
            follow(&mut item.path);
            item.to.as_mut().map(&mut follow);
        }
    }

    /// The first item that nobody changes by hand.
    fn kept(&self) -> Option<&str> {
        let Plan { act, person, .. } = &self.plan;
        let kept = |item: &&Item| places::in_the_way(act, item, &person.home).is_some();
        let item = self.items.iter().find(kept)?;
        let away = places::in_the_way(act, &Item { to: None, ..item.clone() }, &person.home);
        Some(if away.is_some() { &item.path } else { item.to.as_deref().unwrap_or(&item.path) })
    }

    /// The disks the work is on.
    fn disks<F: Files>(&self, files: &F) -> BTreeSet<String> {
        if self.plan.act == Act::Empty {
            let bins = bins::all(files, &self.plan.person);
            let paths: Vec<String> = bins.into_iter().map(|bin| bin.path).collect();
            return files.disks(&paths);
        }
        let items = self.items.iter().flat_map(|item| [Some(&*item.path), item.to.as_deref()]);
        let steps = self.steps.iter().flat_map(|step| {
            let (path, other) = step.paths();
            [Some(path), other]
        });
        let folders = items.chain(steps).flatten().filter_map(split).map(|(folder, _)| folder);
        let folders: BTreeSet<&str> = folders.collect();
        files.disks(&folders.into_iter().map(str::to_owned).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{BufReader, Cursor, PipeWriter, Write};

    use file_work::plan::{Act, Item, Moment, Person, Plan, Word};
    use file_work::said::Report;

    use super::{read, run};
    use crate::model::{Computer, DiskKind, Model, What};

    fn lines(plan: &Plan, words: &[Word]) -> Cursor<Vec<u8>> {
        let mut to = Vec::new();
        file_work::lines::write(&mut to, plan).unwrap();
        for word in words {
            file_work::lines::write(&mut to, word).unwrap();
        }
        Cursor::new(to)
    }

    fn dana() -> Person {
        Person { uid: 1000, home: "/users/dana".into() }
    }

    /// Whoever asked for a job, and stops it at the first question it has.
    struct Asks {
        said: Vec<u8>,
        waits: Option<PipeWriter>,
    }

    impl Write for Asks {
        fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
            self.said.extend(line);
            let last = self.said.split_inclusive(|&byte| byte == b'\n').next_back();
            let report = last.and_then(|line| serde_json::from_slice(line).ok());
            if let Some(Report::Held { .. } | Report::Clashes { .. }) = report {
                self.waits = None;
            }
            Ok(line.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_plan_ends_with_begin_and_holds_nothing_else() {
        let plan = Plan::new(Act::Delete, dana());
        let items = || Word::Items(vec![Item::new("/a")]);
        let asked = read(&mut lines(&plan, &[items(), items(), Word::Begin])).unwrap();
        assert_eq!((asked.items.len(), asked.steps.len()), (2, 0));
        for (words, why) in [
            (vec![items()], "the plan has no end"),
            (vec![Word::Go, Word::Begin], "the plan has a word that belongs in none"),
            (
                vec![Word::Steps(Vec::new()), Word::Begin],
                "the plan has a word that belongs in none",
            ),
        ] {
            assert_eq!(read(&mut lines(&plan, &words)), Err(why.into()));
        }
        let old = Plan { version: 0, ..plan };
        assert_eq!(
            read(&mut lines(&old, &[Word::Begin])),
            Err("the plan is of version 0, this is 1".into())
        );
    }

    #[test]
    fn a_job_reads_its_plan_works_and_says_so() {
        let mut computer = Computer::new(1);
        computer.attach("/", "system", DiskKind::default());
        computer.put("/home", What::Folder(BTreeMap::new()));
        computer.put("/home/a", What::File(b"text".to_vec()));
        let model = Model::new(computer);
        let plan = Plan::new(Act::Delete, dana());
        let from = lines(&plan, &[Word::Items(vec![Item::new("/home/a")]), Word::Begin]);
        let mut said = Vec::new();
        run(&model, Box::new(from), None, &mut said).unwrap();
        let last = said.split_inclusive(|&byte| byte == b'\n').next_back().unwrap();
        let Report::Ended(ended) = serde_json::from_slice(last).unwrap() else { panic!() };
        // Its words ended with the plan, so that nobody hears of it any
        // more: it may stop before the file.
        assert_eq!(ended.done == 1, model.now().look("/home/a").is_none());
    }

    #[test]
    fn a_job_says_first_where_it_works_and_leaves_what_is_the_systems() {
        let mut computer = Computer::new(1);
        computer.attach("/", "system", DiskKind::default());
        computer.attach(
            "/volumes/STICK",
            "sdb1",
            DiskKind { removable: true, ..Default::default() },
        );
        for folder in ["/users", "/users/dana", "/applications", "/applications/meander"] {
            computer.put(folder, What::Folder(BTreeMap::new()));
        }
        computer.put("/users/dana/a", What::File(b"text".to_vec()));
        let model = Model::new(computer);
        let first = |act: Act, item: Item| {
            let mut said = Vec::new();
            let from = lines(&Plan::new(act, dana()), &[Word::Items(vec![item]), Word::Begin]);
            run(&model, Box::new(from), None, &mut said).unwrap();
            let line = said.split_inclusive(|&byte| byte == b'\n').next().unwrap();
            serde_json::from_slice::<Report>(line).unwrap()
        };
        let going = Item::going("/users/dana/a", "/volumes/STICK/a");
        assert_eq!(first(Act::Copy, going), Report::On(vec!["sdb1".into(), "system".into()]));
        let app = Item::new("/applications/meander");
        assert_eq!(first(Act::Delete, app), Report::Kept("/applications/meander".into()));
        let into = Item::going("/users/dana/a", "/system/a");
        assert_eq!(first(Act::Copy, into), Report::Kept("/system/a".into()));
        assert!(model.now().look("/applications/meander").is_some());
    }

    #[test]
    fn a_job_for_an_app_does_nothing_where_a_link_is_on_the_way() {
        let files = || {
            let mut computer = Computer::new(1);
            computer.attach("/", "system", DiskKind::default());
            for file in ["/users/dana/work/a", "/users/dana/else/key"] {
                computer.put(file, What::File(b"text".to_vec()));
            }
            computer.put("/users/dana/work/sub", What::Link("/users/dana/else".into()));
            Model::new(computer)
        };
        let runs = |model: &Model, act: Act, item: Item, through_none: bool| {
            let plan = Plan { through_none, ..Plan::new(act, dana()) };
            let (words, waits) = std::io::pipe().unwrap();
            let mut asks = Asks { said: Vec::new(), waits: Some(waits) };
            let from = lines(&plan, &[Word::Items(vec![item]), Word::Begin]);
            run(model, Box::new(from), Some(Box::new(BufReader::new(words))), &mut asks).unwrap();
            let last = asks.said.split_inclusive(|&byte| byte == b'\n').next_back().unwrap();
            let Report::Ended(ended) = serde_json::from_slice(last).unwrap() else { panic!() };
            ended.done
        };
        let out = || Item::going("/users/dana/work/sub/key", "/users/dana/work/x");
        let into = || Item::going("/users/dana/work/a", "/users/dana/work/sub/a");
        let away = || Item::new("/users/dana/work/sub/key");
        for (act, item) in [(Act::Move, out()), (Act::Move, into()), (Act::Trash, away())] {
            let model = files();
            assert_eq!(runs(&model, act.clone(), item, true), 0, "{act:?}");
            for path in ["/users/dana/work/a", "/users/dana/else/key"] {
                assert!(model.now().look(path).is_some(), "{act:?}: {path}");
            }
        }
        // A person may have come to a folder by a link.
        let model = files();
        assert_eq!(runs(&model, Act::Move, out(), false), 1);
        assert!(model.now().look("/users/dana/work/x").is_some());
    }

    #[test]
    fn root_hears_the_person_on_another_descriptor() {
        let plan = Plan { as_of: Some(Moment(1, 0)), ..Plan::new(Act::Delete, dana()) };
        let from = Box::new(lines(&plan, &[Word::Begin]));
        let model = Model::new(Computer::new(1));
        assert!(run(&model, from, None, Vec::new()).is_err());
    }
}
