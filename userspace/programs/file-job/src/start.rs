// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A job in a process of its own: how its plan comes, and from whom it
//! hears while it runs.

use std::io::{BufRead, Write};

use file_work::ask::ITEMS_MAX;
use file_work::lines;
use file_work::plan::{Act, Item, Plan, Step, VERSION, Word};

use crate::engine::Job;
use crate::files::Files;
use crate::talk::Lines;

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
    let Asked { plan, items, steps } = read(&mut from)?;
    if plan.as_of.is_some() && words.is_none() {
        return Err("a plan that an administrator allowed comes from another than its words".into());
    }
    let mut talk = Lines::new(words.unwrap_or(from), to);
    Job::new(files, &mut talk, &plan).run(&items, steps);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Cursor;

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
    fn root_hears_the_person_on_another_descriptor() {
        let plan = Plan { as_of: Some(Moment(1, 0)), ..Plan::new(Act::Delete, dana()) };
        let from = Box::new(lines(&plan, &[Word::Begin]));
        let model = Model::new(Computer::new(1));
        assert!(run(&model, from, None, Vec::new()).is_err());
    }
}
