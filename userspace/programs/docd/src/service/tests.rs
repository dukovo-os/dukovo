// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service with jobs that are played: no process and no file is there.

mod apps;
mod chance;
mod in_place;
mod sign_ins;
mod versions;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use file_work::allow::Refused;
use file_work::archive::{Format, Pack, Password, Trouble, Unpack};
use file_work::ask::{
    Answer, Ask, Asked, Client, Doing, End, Hello, Items, OPEN_MAX, Refusal, Row, Say, Saying,
    State, VERSION, Went, Work,
};
use file_work::inside;
use file_work::plan::{Act, Item, Moment, Person, Seen, Step, Word};
use file_work::said::{Checked, Ended, Group, How, Left, Limits, Progress, Report, Why};

use super::{Before, Does, Heard, Now, Service};
use crate::desk::Conn;
use crate::jobs::Order;
use crate::records::{Loaded, Note, Record};
use crate::who::{AppKey, Who};

/// The service, with what it wants done taken note of.
struct World {
    service: Service,
    tick: Duration,
    /// Every answer to a connection's request, in turn.
    answers: BTreeMap<(Conn, u32), Vec<Answer>>,
    /// What was to be done but for answers, since a test looked.
    does: Vec<Does>,
    records: BTreeMap<u64, (Record, Arc<Order>, Vec<Note>)>,
    /// Whether no record can be written.
    is_full: bool,
}

const ONE: Conn = Conn(1);
const TWO: Conn = Conn(2);

impl World {
    fn new() -> World {
        World::with(BTreeMap::new())
    }

    fn with(records: BTreeMap<u64, (Record, Arc<Order>, Vec<Note>)>) -> World {
        let person = Person { uid: 1000, home: "/users/dana".into() };
        let cut_off = records.iter().map(|(job, (record, ..))| (*job, record.clone())).collect();
        let before = Before { cut_off, last: records.keys().last().copied().unwrap_or(0) };
        let service = Service::new(person, before, apps::common(), 7, Now::default());
        let (tick, answers, does) = (Duration::ZERO, BTreeMap::new(), Vec::new());
        let mut world = World { service, tick, answers, does, records, is_full: false };
        for conn in [ONE, TWO] {
            world.hears(Heard::Connected { conn, who: Who::Person(10 + conn.0 as u32) });
            world.hears(Heard::Greeted { conn, hello: Hello { version: VERSION } });
        }
        world.does.clear();
        world
    }

    fn hears(&mut self, heard: Heard) {
        let now = Now { tick: self.tick, wall: Moment(self.tick.as_secs() as i64, 0) };
        for does in self.service.hears(heard, now) {
            match does {
                Does::Answer { conn, id, answer } => {
                    self.answers.entry((conn, id)).or_default().push(answer);
                    continue;
                }
                Does::Record { job, ref record, ref order } => {
                    if !self.is_full {
                        self.records.insert(job, ((**record).clone(), order.clone(), Vec::new()));
                    }
                    self.hears(Heard::Recorded { job, written: !self.is_full });
                }
                // Of a job without a record nothing more is written.
                Does::Note { job, ref note } => match self.records.get_mut(&job) {
                    Some(record) => record.2.push(note.clone()),
                    None => assert!(self.is_full, "a record"),
                },
                Does::Forget { job } => {
                    let record = self.records.remove(&job);
                    assert!(record.is_some() || self.is_full, "a record");
                }
                Does::Load { job } => {
                    let loaded = self.records.get(&job).map(|(_, order, notes)| {
                        let mut order = (**order).clone();
                        order.plan.going_on = true;
                        let did = notes.iter().filter_map(|note| match note {
                            Note::Did(steps) => Some(steps.clone()),
                            _ => None,
                        });
                        Box::new(Loaded { order, steps: did.flatten().collect() })
                    });
                    self.hears(Heard::Loaded { job, loaded });
                    continue;
                }
                _ => {}
            }
            self.does.push(does);
        }
    }

    /// Has the time pass, with each tick that the service wants.
    fn pass(&mut self, time: Duration) {
        let until = self.tick + time;
        let mut ticks = 0;
        while let Some(next) = self.service.next_tick().filter(|next| *next <= until) {
            self.tick = next.max(self.tick);
            self.hears(Heard::Ticked);
            ticks += 1;
            assert!(ticks < 1_000, "it does not come to rest");
        }
        self.tick = until;
        self.hears(Heard::Ticked);
    }

    fn asks(&mut self, conn: Conn, id: u32, ask: Ask) {
        self.hears(Heard::Said { conn, asked: Asked { id, ask } });
    }

    fn does_work(&mut self, id: u32, act: Act, items: Vec<Item>) {
        let items = Items { items, more: false };
        self.asks(ONE, id, Ask::Do(Work { act, items, check: false, ledger: None, client: None }));
    }

    /// Copies `/a` to `/b`.
    fn copies(&mut self, id: u32) {
        self.does_work(id, Act::Copy, vec![Item::going("/a", "/b")]);
    }

    fn says(&mut self, job: u64, report: Report) {
        self.hears(Heard::Report { job, report });
    }

    fn says_to(&mut self, job: u64, say: Saying) -> Answer {
        self.asks(TWO, 999, Ask::Say(Say { job, say }));
        self.answers.remove(&(TWO, 999)).unwrap().remove(0)
    }

    fn on(&mut self, job: u64, disk: &str) {
        self.says(job, Report::On(vec![disk.into()]));
    }

    fn answers(&mut self, conn: Conn, id: u32) -> Vec<Answer> {
        self.answers.remove(&(conn, id)).unwrap_or_default()
    }

    fn does(&mut self) -> Vec<Does> {
        std::mem::take(&mut self.does)
    }

    /// The jobs that were started.
    fn started(&mut self) -> Vec<u64> {
        let started = self.does().into_iter().filter_map(|does| match does {
            Does::Start { job, .. } => Some(job),
            _ => None,
        });
        started.collect()
    }

    /// The words that were said to jobs.
    fn told(&mut self) -> Vec<(u64, Word)> {
        let told = self.does().into_iter().filter_map(|does| match does {
            Does::Tell { job, word } => Some((job, word)),
            _ => None,
        });
        told.collect()
    }

    /// The list of jobs as a program sees it that asks now.
    fn rows(&mut self) -> Vec<Row> {
        self.asks(TWO, 998, Ask::Jobs);
        self.asks(TWO, 998, Ask::Close);
        let answers = self.answers(TWO, 998);
        // One that is off the list may be told of after it.
        let [Answer::Jobs(Group { rows, more: false }), ..] = &answers[..] else {
            panic!("{answers:?}")
        };
        rows.clone()
    }

    fn state(&mut self, job: u64) -> Option<State> {
        self.rows().into_iter().find(|row| row.doing.id == job).map(|row| row.state)
    }

    fn undo(&mut self, id: u32, act: u64) {
        self.asks(ONE, id, Ask::Undo { act });
    }
}

fn ended(left: u64) -> Ended {
    Ended {
        how: How::Done,
        done: 1,
        of: 1,
        bytes: 0,
        stayed: 0,
        left,
        not_kept: Vec::new(),
        checked: Checked::No,
    }
}

fn stopped() -> Ended {
    Ended { how: How::Stopped, ..ended(0) }
}

fn made(path: &str) -> Step {
    let then = Moment(1, 0);
    let seen = Seen { dev: 1, ino: 2, folder: false, size: 1, modified: then, changed: then };
    Step::Made { path: path.into(), seen }
}

fn end(answers: &[Answer]) -> &End {
    let Some(Answer::Ended(end)) = answers.last() else { panic!("{answers:?}") };
    end
}

#[test]
fn what_is_done_for_a_client_says_so_while_it_runs_and_in_undo() {
    let mut world = World::new();
    world.asks(TWO, 1, Ask::Jobs);
    world.asks(TWO, 2, Ask::Back);
    let items = Items { items: vec![Item::going("/a", "/b")], more: false };
    let client = Some(helper(None));
    let work = Work { act: Act::Copy, items, check: false, ledger: None, client };
    world.asks(ONE, 1, Ask::Do(work));
    world.on(1, "sda");
    world.says(1, Report::Steps(vec![made("/b")]));
    world.pass(Duration::from_secs(1));
    let jobs = world.answers(TWO, 1);
    let Some(Answer::Row(row)) = jobs.last() else { panic!("{jobs:?}") };
    assert_eq!(row.doing.client.as_deref(), Some("Helper"));
    world.says(1, Report::Ended(ended(0)));
    world.hears(Heard::Over { job: 1 });
    let back = world.answers(TWO, 2);
    let Some(Answer::Back(back)) = back.last() else { panic!("{back:?}") };
    assert_eq!(back.undo.as_ref().unwrap().client.as_deref(), Some("Helper"));
}

/// An AI client that is the app with this ID, or none.
fn helper(app: Option<&str>) -> Client {
    let app = app.map(|id| AppKey { id: id.into(), key: "k".into() });
    Client { name: "Helper".into(), app }
}

#[test]
fn a_client_is_told_from_where_to_where_each_of_its_items_went() {
    let Step::Made { seen, .. } = made("/") else { panic!() };
    let to = |from: &str, to: &str| Went { from: from.into(), to: to.into() };
    let ends = |act: Act, items: &[&str], steps: Vec<Step>, client: bool| {
        let mut world = World::new();
        let to = (act != Act::Trash).then(|| "/x".to_owned());
        let item = |path: &&str| Item { to: to.clone(), ..Item::new(*path) };
        let items = Items { items: items.iter().map(item).collect(), more: false };
        let client = client.then(|| helper(None));
        world.asks(ONE, 1, Ask::Do(Work { act, items, check: false, ledger: None, client }));
        world.on(1, "sda");
        world.says(1, Report::Steps(steps));
        world.says(1, Report::Ended(ended(0)));
        let end = end(&world.answers(ONE, 1)).clone();
        (end.went, end.made)
    };
    let moved = |from: &str, to: &str| Step::Moved { from: from.into(), to: to.into(), seen };
    // One from another drive is there last, though it was the first.
    let steps = vec![moved("/home/b", "/x/b"), moved("/stick/a", "/x/a 2")];
    let items = ["/stick/a", "/home/b"];
    let both = vec![to("/home/b", "/x/b"), to("/stick/a", "/x/a 2")];
    assert_eq!(ends(Act::Move, &items, steps.clone(), true), (both, Vec::new()));
    let paths = vec!["/x/b".to_owned(), "/x/a 2".to_owned()];
    assert_eq!(ends(Act::Move, &items, steps, false), (Vec::new(), paths));
    // The folder that was made for a file that is back is no item, and it is
    // told apart.
    let steps = vec![
        Step::New { path: "/x".into(), seen },
        Step::Back { at: "/home/.local/share/Trash/files/a 3".into(), path: "/x/a".into(), seen },
    ];
    let back = ends(Act::PutBack, &["/home/.local/share/Trash/files/a 3"], steps, true);
    assert_eq!(
        back,
        (vec![to("/home/.local/share/Trash/files/a 3", "/x/a")], vec!["/x".to_owned()])
    );
    let at = |name: &str| format!("/home/.local/share/Trash/files/{name}");
    let thrown = Step::Trashed { from: "/x/a".into(), at: at("a 3"), seen };
    let thrown = ends(Act::Trash, &["/x/a"], vec![thrown], true);
    assert_eq!(thrown, (vec![to("/x/a", &at("a 3"))], Vec::new()));
}

#[test]
fn work_that_is_done_at_once_is_in_no_list() {
    let mut world = World::new();
    world.asks(TWO, 1, Ask::Jobs);
    world.asks(TWO, 2, Ask::Back);
    world.copies(1);
    assert_eq!(world.started(), [1]);
    world.on(1, "sda");
    world.says(1, Report::Steps(vec![made("/b"), made("/b/c")]));
    world.pass(Duration::from_millis(400));
    world.says(1, Report::Ended(ended(0)));
    world.hears(Heard::Over { job: 1 });
    world.pass(Duration::from_mins(1));
    let answers = world.answers(ONE, 1);
    assert_eq!(answers.len(), 1);
    assert_eq!((end(&answers).act, &end(&answers).made), (Some(1), &vec!["/b".to_owned()]));
    assert_eq!(world.answers(TWO, 1).len(), 1);
    let back = world.answers(TWO, 2);
    let Some(Answer::Back(back)) = back.last() else { panic!("{back:?}") };
    let doing = Doing {
        id: 1,
        act: Act::Copy,
        count: 1,
        first: "/a".into(),
        from: Some("/".into()),
        to: Some("/".into()),
        client: None,
    };
    assert_eq!((&back.undo, &back.redo), (&Some(doing), &None));
    assert_eq!(world.does(), []);
}

#[test]
fn work_that_takes_longer_shows_and_goes_when_it_is_done() {
    let mut world = World::new();
    world.asks(TWO, 1, Ask::Jobs);
    world.copies(1);
    world.on(1, "sda");
    world.pass(Duration::from_millis(600));
    assert_eq!(world.answers(ONE, 1), [Answer::Job(1)]);
    world.says(1, Report::Progress(Progress { done: 3, of: 9, ..Progress::default() }));
    world.pass(Duration::from_secs(5));
    assert!(world.records.contains_key(&1));
    world.says(1, Report::Ended(ended(0)));
    assert!(world.records.is_empty());
    assert_eq!(end(&world.answers(ONE, 1)).act, None);
    let rows = world.answers(TWO, 1);
    assert!(
        matches!(&rows[..], [
        Answer::Jobs(_), .., Answer::Row(row), Answer::NoRow(1)
    ] if matches!(row.state, State::Ended(_))),
        "{rows:?}"
    );
    assert_eq!(world.rows(), []);
    // Who asks from now on learns that it was there.
    world.asks(TWO, 2, Ask::Jobs);
    let rows = world.answers(TWO, 2);
    assert!(
        matches!(&rows[..], [Answer::Jobs(group), Answer::NoRow(1)] if group.rows.is_empty()),
        "{rows:?}"
    );
}

#[test]
fn a_ledger_is_in_the_home_and_what_is_tried_again_goes_into_it() {
    let mut world = World::new();
    let item = Item { entry: Some("x".into()), ..Item::going("/a/x", "/b/x") };
    let items = Items { items: vec![item.clone()], more: false };
    let work =
        Work { act: Act::Move, items, check: true, ledger: Some("photos".into()), client: None };
    world.asks(ONE, 1, Ask::Do(work));
    let ledger = Some(file_work::ledger::path(&world.service.person.home, "photos"));
    let does = world.does();
    let [Does::Start { job: 1, order }] = &does[..] else { panic!("{does:?}") };
    assert_eq!((&order.plan.ledger, &order.items), (&ledger, &vec![item.clone()]));
    let (path, to, entry) = (item.path.clone(), item.to.clone(), item.entry.clone());
    world.says(1, Report::Left(vec![Left { path, to, why: Why::Denied, entry }]));
    world.says(1, Report::Ended(ended(1)));
    for (id, administrator) in [(2, true), (3, false)] {
        world.does();
        world.asks(ONE, id, Ask::Say(Say { job: 1, say: Saying::Again { administrator } }));
        match &world.does()[..] {
            [Does::Allow { job, order, .. }] if administrator => {
                assert_eq!(order.plan.ledger, None);
                world.hears(Heard::Allowed { job: *job, allowed: Err(Refused::Canceled) });
            }
            [Does::Start { order, .. }] if !administrator => {
                assert_eq!((&order.plan.ledger, &order.items), (&ledger, &vec![item.clone()]));
            }
            does => panic!("{does:?}"),
        }
    }
}

#[test]
fn what_is_left_out_stays_until_it_was_seen() {
    let mut world = World::new();
    world.copies(1);
    let left = Left { path: "/a/x".into(), to: Some("/b/x".into()), why: Why::Denied, entry: None };
    world.says(1, Report::Left(vec![left.clone()]));
    world.says(1, Report::Ended(ended(1)));
    let answers = world.answers(ONE, 1);
    assert_eq!((&answers[0], &end(&answers).left), (&Answer::Job(1), &vec![left.clone()]));
    world.asks(TWO, 1, Ask::Left { job: 1 });
    assert_eq!(world.answers(TWO, 1), [Answer::Left(Group { rows: vec![left], more: false })]);

    // An administrator says no: the row stays. Then one says yes.
    let again = Saying::Again { administrator: true };
    world.does();
    for (id, allowed) in [(2, Err(Refused::Canceled)), (3, Ok(()))] {
        world.asks(ONE, id, Ask::Say(Say { job: 1, say: again.clone() }));
        let does = world.does();
        let [Does::Allow { job, program: 11, order }] = &does[..] else { panic!("{does:?}") };
        assert_eq!(order.items, [Item::going("/a/x", "/b/x")]);
        assert!(world.state(1).is_some());
        world.hears(Heard::Allowed { job: *job, allowed });
    }
    assert_eq!(world.answers(ONE, 2), [Answer::Refused(Refusal::NotAllowed(Refused::Canceled))]);
    assert_eq!(world.state(1), None);
    world.says(3, Report::Steps(vec![made("/b/x")]));
    world.says(3, Report::Ended(ended(0)));
    assert_eq!(end(&world.answers(ONE, 3)).act, Some(3));

    // What an administrator allowed, one undoes too.
    world.undo(4, 3);
    assert!(matches!(&world.does()[..], [Does::Allow { job: 4, .. }]));
    world.hears(Heard::Allowed { job: 4, allowed: Err(Refused::Canceled) });
    world.undo(5, 3);
    assert!(matches!(&world.does()[..], [Does::Allow { job: 5, .. }]));
}

#[test]
fn what_is_tried_again_already_is_not_tried_twice() {
    let mut world = World::new();
    world.copies(1);
    let left = Left { path: "/a/x".into(), to: Some("/b/x".into()), why: Why::Denied, entry: None };
    world.says(1, Report::Left(vec![left]));
    world.says(1, Report::Ended(ended(1)));
    // An administrator is asked, and the row stays until they answered.
    let again = |administrator| Ask::Say(Say { job: 1, say: Saying::Again { administrator } });
    world.does();
    world.asks(ONE, 2, again(true));
    assert!(matches!(&world.does()[..], [Does::Allow { job: 2, .. }]));
    world.asks(TWO, 2, again(false));
    assert_eq!(world.answers(TWO, 2), [Answer::Refused(Refusal::NoJob)]);
    assert_eq!(world.does(), []);
}

#[test]
fn a_disk_is_one_jobs_at_a_time() {
    let mut world = World::new();
    for id in 1..=3 {
        world.copies(id);
    }
    assert_eq!(world.started(), [1, 2, 3]);
    world.on(1, "sda");
    world.on(2, "sda");
    world.on(3, "sdb");
    world.pass(Duration::from_millis(900));
    assert_eq!(world.told(), []);
    world.pass(Duration::from_millis(200));
    assert_eq!(world.told(), [(2, Word::Pause)]);
    assert_eq!(world.state(2), Some(State::Waiting));
    assert_eq!(world.state(3), Some(State::Running));

    assert_eq!(world.says_to(2, Saying::First), Answer::Ok);
    world.pass(Duration::ZERO);
    assert_eq!(world.told(), [(1, Word::Pause), (2, Word::Go)]);
    // Whoever holds still gives the disk to the next.
    let why = Report::Held { why: Why::Full, path: "/b".into(), by_itself: false };
    world.says(2, why);
    assert_eq!(world.told(), [(1, Word::Go)]);
    assert_eq!(world.says_to(2, Saying::Go), Answer::Ok);
    assert_eq!(world.told(), [(2, Word::Go)]);
    assert!(matches!(world.state(2), Some(State::Held { .. })), "it does not go on yet");
    world.says(2, Report::Going);
    world.pass(Duration::from_secs(2));
    assert_eq!(world.told(), [(2, Word::Pause)]);
    world.says(1, Report::Ended(ended(0)));
    assert_eq!(world.told(), [(2, Word::Go)]);
}

#[test]
fn a_delete_makes_room_for_who_waits_for_it() {
    let mut world = World::new();
    world.copies(1);
    world.on(1, "sda");
    world.says(1, Report::Held { why: Why::Full, path: "/b".into(), by_itself: false });
    assert_eq!(world.answers(ONE, 1), [Answer::Job(1)]);
    world.asks(ONE, 2, Ask::Empty { drive: None });
    world.on(2, "sda");
    world.does();
    world.says(2, Report::Ended(ended(0)));
    assert_eq!(world.told(), [(1, Word::Go)]);
}

#[test]
fn a_person_pauses_and_answers_a_job() {
    let mut world = World::new();
    world.copies(1);
    world.on(1, "sda");
    world.pass(Duration::from_secs(1));
    world.does();
    assert_eq!(world.says_to(1, Saying::Pause), Answer::Ok);
    assert_eq!((world.told(), world.state(1)), (vec![(1, Word::Pause)], Some(State::Paused)));
    assert_eq!(world.says_to(1, Saying::Go), Answer::Ok);
    assert_eq!(world.told(), [(1, Word::Go)]);
    let limits = Limits { room: Some((2, 1)), ..Limits::default() };
    world.says(1, Report::Before(limits.clone()));
    assert_eq!(world.state(1), Some(State::Before(Box::new(limits))));
    assert_eq!(world.says_to(1, Saying::Pause), Answer::Refused(Refusal::NoJob));
    world.says_to(1, Saying::Go);
    world.says(1, Report::Going);
    assert_eq!(world.says_to(1, Saying::Check(true)), Answer::Ok);
    assert_eq!(world.told(), [(1, Word::Go), (1, Word::Check(true))]);
    assert!(world.rows()[0].check);
    assert_eq!(world.says_to(1, Saying::Stop), Answer::Ok);
    assert_eq!(world.state(1), Some(State::Stopping));
    assert_eq!(world.says_to(1, Saying::Pause), Answer::Refused(Refusal::NoJob));
    world.says(1, Report::Ended(stopped()));
    assert_eq!(world.rows(), []);
}

#[test]
fn a_password_goes_to_the_job_and_nowhere_else() {
    let secret = || Password("open".into());
    for (known, asked) in [(None, false), (Some(secret()), false), (Some(secret()), true)] {
        let mut world = World::new();
        let act = Act::Unpack(Unpack { names: None, password: known.clone() });
        world.does_work(1, act, vec![Item::going("/a.zip", "/a"), Item::going("/b.zip", "/b")]);
        let does = world.does();
        let Some(Does::Start { order, .. }) = does.last() else { panic!("{does:?}") };
        assert_eq!(order.plan.act, Act::Unpack(Unpack::default()));
        assert_eq!(world.says_to(1, Saying::Password(secret())), Answer::Refused(Refusal::NoJob));
        world.says(1, Report::Locked { path: "/a.zip".into(), wrong: asked });
        if known.is_none() || asked {
            let state = State::Locked { path: "/a.zip".into(), wrong: asked };
            assert_eq!((world.told(), world.state(1)), (vec![], Some(state)));
            assert_eq!(world.says_to(1, Saying::Go), Answer::Refused(Refusal::NoJob));
            assert_eq!(world.says_to(1, Saying::Password(secret())), Answer::Ok);
        }
        assert_eq!(world.told(), [(1, Word::Password(secret()))]);
        world.says(1, Report::Going);
        // It is tried with the next one too.
        world.says(1, Report::Locked { path: "/b.zip".into(), wrong: false });
        assert_eq!(world.told(), [(1, Word::Password(secret()))]);
        assert!(!format!("{:?}", world.records).contains("open"));
    }
}

#[test]
fn an_archive_that_was_left_out_is_tried_again_but_not_what_was_in_it() {
    let mut world = World::new();
    let act = || Act::Unpack(Unpack::default());
    world.does_work(1, act(), vec![Item { free: true, ..Item::going("/a.zip", "/b/a") }]);
    let inner =
        Left { path: "/b/a/x".into(), to: None, why: Why::Archive(Trouble::Outside), entry: None };
    let whole =
        Left { path: "/a.zip".into(), to: Some("/b/a".into()), why: Why::Denied, entry: None };
    world.says(1, Report::Left(vec![inner, whole]));
    world.says(1, Report::Ended(ended(2)));
    world.does();
    let again = |administrator| Saying::Again { administrator };
    assert_eq!(world.says_to(1, again(true)), Answer::Refused(Refusal::NoJob));
    world.asks(ONE, 2, Ask::Say(Say { job: 1, say: again(false) }));
    let does = world.does();
    let Some(Does::Start { order, .. }) = does.last() else { panic!("{does:?}") };
    assert_eq!(order.items, [Item { free: true, ..Item::going("/a.zip", "/b/a") }]);
}

#[test]
fn undos_go_one_after_the_other() {
    let mut world = World::new();
    for id in 1..=2 {
        world.copies(id);
        world.says(u64::from(id), Report::Steps(vec![made(&format!("/b{id}"))]));
        world.says(u64::from(id), Report::Ended(ended(0)));
    }
    world.undo(3, 1);
    assert_eq!(world.answers(ONE, 3), [Answer::Refused(Refusal::NotLast)]);
    world.does();
    world.undo(4, 2);
    world.undo(5, 1);
    assert_eq!(world.started(), [3]);
    world.says(3, Report::Steps(vec![made("/x")]));
    world.says(3, Report::Ended(ended(0)));
    // Nothing that the first act left is where something was put back.
    assert_eq!(world.started(), [4]);
    world.says(4, Report::Steps(vec![made("/x"), made("/y")]));
    world.says(4, Report::Ended(ended(0)));
    // The redo of the second left `/x` too, which has another number now.
    let does = world.does();
    let [Does::Renew(files)] = &does[..] else { panic!("{does:?}") };
    let (path, then) = files[0].clone();
    assert_eq!(path, "/x");
    world.asks(ONE, 6, Ask::Redo { act: 1 });
    assert_eq!(world.started(), [0; 0], "it waits for what is there now");
    let now = Seen { ino: 77, ..then };
    world.hears(Heard::Renewed(vec![(path, then, now)]));
    assert_eq!(world.started(), [5]);
    world.says(5, Report::Steps(vec![made("/b1")]));
    world.says(5, Report::Ended(ended(0)));
    world.asks(ONE, 7, Ask::Redo { act: 2 });
    let does = world.does();
    let [Does::Start { job: 6, order }] = &does[..] else { panic!("{does:?}") };
    assert_eq!(order.steps[0].seen(), Some(&now));
}

#[test]
fn what_a_redo_did_is_undone_by_the_number_that_its_end_gives() {
    let mut world = World::new();
    world.copies(1);
    let does_one = |world: &mut World, id: u32, job: u64| {
        world.says(job, Report::Steps(vec![made("/b")]));
        world.says(job, Report::Ended(ended(0)));
        // What was put back is looked at before the next goes on.
        world.hears(Heard::Renewed(Vec::new()));
        end(&world.answers(ONE, id)).act
    };
    assert_eq!(does_one(&mut world, 1, 1), Some(1));
    world.undo(2, 1);
    // What an undo did is done again, and not undone.
    assert_eq!(does_one(&mut world, 2, 2), None);
    world.asks(ONE, 3, Ask::Redo { act: 1 });
    let act = does_one(&mut world, 3, 3).unwrap();
    world.does();
    world.undo(4, act);
    assert_eq!(world.started(), [4]);
}

#[test]
fn a_drive_that_does_not_answer_holds_no_undo_up() {
    let mut world = World::new();
    for id in 1..=2 {
        world.copies(id);
        world.says(u64::from(id), Report::Steps(vec![made("/b")]));
        world.says(u64::from(id), Report::Ended(ended(0)));
    }
    world.undo(3, 2);
    world.says(3, Report::Steps(vec![made("/b")]));
    world.says(3, Report::Ended(ended(0)));
    world.does();
    world.undo(4, 1);
    world.pass(Duration::from_secs(1));
    assert_eq!(world.started(), [0; 0]);
    world.pass(Duration::from_secs(2));
    assert_eq!(world.started(), [4]);
}

#[test]
fn an_undo_that_is_stopped_can_be_finished_or_taken_back() {
    let mut world = World::new();
    world.copies(1);
    world.says(1, Report::Steps(vec![made("/b"), made("/c")]));
    world.says(1, Report::Ended(ended(0)));
    world.undo(2, 1);
    world.says(2, Report::Steps(vec![made("/z")]));
    world.says(2, Report::Rest(vec![made("/b")]));
    world.says(2, Report::Ended(stopped()));
    world.does();
    world.undo(3, 1);
    let does = world.does();
    let [Does::Start { job: 3, order }] = &does[..] else { panic!("{does:?}") };
    assert!(order.plan.going_on);
    assert_eq!(order.steps, [made("/b")]);
    world.says(3, Report::Steps(vec![made("/y")]));
    world.says(3, Report::Ended(ended(0)));
    world.asks(ONE, 4, Ask::Redo { act: 1 });
    let does = world.does();
    let [Does::Start { job: 4, order }] = &does[..] else { panic!("{does:?}") };
    assert_eq!(order.steps, [made("/z"), made("/y")]);
}

#[test]
fn a_job_that_was_cut_off_goes_on_or_is_left() {
    for goes_on in [true, false] {
        let mut world = World::new();
        world.copies(1);
        world.says(1, Report::Steps(vec![made("/b")]));
        world.hears(Heard::Over { job: 1 });
        assert_eq!(world.state(1), Some(State::CutOff));
        world.does();
        if goes_on {
            assert_eq!(world.says_to(1, Saying::Go), Answer::Ok);
            let does = world.does();
            let [Does::Start { job: 1, order }] = &does[..] else { panic!("{does:?}") };
            assert!(order.plan.going_on);
            world.says(1, Report::Steps(vec![made("/c")]));
            world.says(1, Report::Ended(ended(0)));
        } else {
            assert_eq!(world.says_to(1, Saying::Seen), Answer::Ok);
            let does = world.does();
            let [Does::Forget { job: 1 }, Does::Start { job: 2, order }] = &does[..] else {
                panic!("{does:?}")
            };
            assert!(order.plan.clearing);
            world.says(2, Report::Ended(ended(0)));
        }
        assert_eq!((world.rows().len(), world.records.len()), (0, 0));
        assert_eq!(end(&world.answers(ONE, 1)).act, Some(1));
        world.undo(9, 1);
        let does = world.does();
        let Some(Does::Start { order, .. }) = does.last() else { panic!("{does:?}") };
        assert_eq!(order.steps.len(), if goes_on { 2 } else { 1 });
    }
}

#[test]
fn how_far_a_job_is_is_written_down_only_when_it_went_on() {
    let mut world = World::new();
    world.copies(1);
    world.on(1, "sda");
    let far = |done| Report::Progress(Progress { done, of: 9, ..Progress::default() });
    world.says(1, far(1));
    world.pass(Duration::from_mins(1));
    world.says_to(1, Saying::Pause);
    world.pass(Duration::from_hours(9));
    let notes = |world: &World| world.records[&1].2.len();
    assert_eq!((notes(&world), world.records[&1].0.progress.done), (0, 1));
    world.says_to(1, Saying::Go);
    world.says(1, far(2));
    world.pass(Duration::from_hours(9));
    assert_eq!(notes(&world), 1);
    assert!(matches!(&world.records[&1].2[0], Note::At(progress) if progress.done == 2));
}

#[test]
fn a_job_whose_record_cannot_be_written_goes_on_by_what_docd_knows() {
    for goes_on in [true, false] {
        let mut world = World::new();
        world.is_full = true;
        let item = Item { free: true, ..Item::going("/a", "/b") };
        world.does_work(1, Act::Copy, vec![item]);
        world.on(1, "sda");
        world.pass(Duration::from_secs(20));
        world.says(1, Report::Named { path: "/a".into(), to: "/b 2".into(), sum: None });
        world.says(1, Report::Steps(vec![made("/b 2")]));
        world.hears(Heard::Over { job: 1 });
        assert_eq!(world.state(1), Some(State::CutOff));
        world.does();
        world.says_to(1, if goes_on { Saying::Go } else { Saying::Seen });
        let does = world.does();
        let (job, order) = does
            .iter()
            .find_map(|does| match does {
                Does::Start { job, order } => Some((*job, order)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{does:?}"));
        assert_eq!((order.plan.going_on, order.plan.clearing), (goes_on, !goes_on));
        assert_eq!(order.items, [Item::going("/a", "/b 2")]);
        world.says(job, Report::Ended(ended(0)));
        world.does();
        world.undo(9, 1);
        assert_eq!(world.started().len(), 1, "what it did is known");
    }
}

#[test]
fn a_record_is_written_once_there_is_room_for_it() {
    let mut world = World::new();
    world.is_full = true;
    world.copies(1);
    world.on(1, "sda");
    world.says(1, Report::Named { path: "/a".into(), to: "/b 2".into(), sum: None });
    world.pass(Duration::from_secs(6));
    world.says(1, Report::Steps(vec![made("/b 2")]));
    world.is_full = false;
    world.pass(Duration::from_mins(2));
    let (_, order, notes) = &world.records[&1];
    assert_eq!(order.items, [Item::going("/a", "/b")]);
    assert!(
        matches!(&notes[..], [Note::Named { .. }, Note::Did(steps)] if steps.len() == 1),
        "{notes:?}"
    );
}

#[test]
fn a_sign_out_ends_all_and_the_next_docd_offers_to_go_on() {
    let mut world = World::new();
    world.copies(1);
    world.copies(2);
    world.pass(Duration::from_secs(1));
    let runs = |does: &Does| matches!(does, Does::Running(Some(running)) if running.more == 1);
    assert!(world.does().iter().any(runs));
    world.says_to(2, Saying::Stop);
    world.hears(Heard::End);
    assert_eq!(world.told(), [(2, Word::Stop), (1, Word::Stop)]);
    world.says(2, Report::Ended(stopped()));
    assert!(!world.does().contains(&Does::End));
    world.says(1, Report::Ended(stopped()));
    assert!(world.does().contains(&Does::End));

    let mut world = World::with(world.records);
    assert_eq!(world.rows().len(), 1);
    assert_eq!(world.state(1), Some(State::CutOff));
    world.copies(1);
    assert_eq!(world.started(), [2], "no number is given twice");
    world.says_to(1, Saying::Go);
    assert_eq!(world.started(), [1]);
}

#[test]
fn docd_ends_though_a_job_hangs() {
    let mut world = World::new();
    world.copies(1);
    world.hears(Heard::End);
    world.pass(Duration::from_secs(9));
    assert!(world.does().contains(&Does::End));
    assert!(world.records.contains_key(&1));
}

#[test]
fn a_folder_is_looked_into_after_one_prompt() {
    let mut world = World::new();
    let look = |world: &mut World, conn, id, folder: &str| {
        world.asks(conn, id, Ask::Look { folder: folder.into() });
        world.hears(Heard::Real { conn, id, folder: folder.into() });
    };
    look(&mut world, ONE, 1, "/users/kim");
    let does = world.does();
    assert!(matches!(&does[..], [Does::Real { .. }, Does::Allow { job: 1, .. }]), "{does:?}");
    look(&mut world, ONE, 2, "/users/kim/a");
    look(&mut world, ONE, 3, "/users/kim/b");
    world.asks(ONE, 2, Ask::Close);
    world.hears(Heard::Allowed { job: 1, allowed: Ok(()) });
    let words = ["/users/kim/a", "/users/kim/b"].map(|folder| (1, Word::Look(folder.into())));
    assert_eq!(world.told(), words);
    let rows = |more| Group { rows: Vec::new(), more };
    for more in [true, false, false] {
        world.says(1, Report::Folder { path: "/".into(), rows: rows(more) });
    }
    world.says(1, Report::NoFolder { path: "/".into(), why: Why::Missing });
    assert_eq!(world.answers(ONE, 1), [Answer::Folder(rows(true)), Answer::Folder(rows(false))]);
    assert_eq!(world.answers(ONE, 2), []);
    assert_eq!(world.answers(ONE, 3), [Answer::NoFolder(Why::Missing)]);
    assert_eq!(world.rows(), []);

    // Another connection has a prompt of its own, and so has another
    // folder.
    look(&mut world, TWO, 1, "/users/kim/a");
    look(&mut world, ONE, 4, "/users/kimberly");
    let asks = |does: &Does| matches!(does, Does::Allow { .. });
    assert_eq!(world.does().iter().filter(|does| asks(does)).count(), 1, "one at a time");
    world.hears(Heard::Left { conn: TWO });
    let does = world.does();
    assert!(matches!(does[..], [Does::Cancel { job: 2 }, Does::Allow { job: 3, .. }]), "{does:?}");
    world.hears(Heard::Left { conn: ONE });
    assert_eq!(world.does(), [Does::Tell { job: 1, word: Word::Stop }, Does::Cancel { job: 3 },]);
}

#[test]
fn a_look_ends_when_the_person_looks_elsewhere() {
    let mut world = World::new();
    let look = |world: &mut World, id, folder: &str| {
        world.asks(ONE, id, Ask::Look { folder: folder.into() });
        world.hears(Heard::Real { conn: ONE, id, folder: folder.into() });
    };
    // Nobody waits for the prompt any more.
    look(&mut world, 1, "/users/kim");
    look(&mut world, 2, "/users/kim/a");
    world.does();
    world.asks(ONE, 1, Ask::Close);
    assert_eq!(world.does(), []);
    world.asks(ONE, 2, Ask::Close);
    assert_eq!(world.does(), [Does::Cancel { job: 1 }]);

    look(&mut world, 3, "/users/kim");
    world.hears(Heard::Allowed { job: 2, allowed: Ok(()) });
    world.does();
    world.asks(ONE, 4, Ask::EndLook { folder: "/users/dana".into() });
    assert_eq!(world.answers(ONE, 4), [Answer::Ok]);
    assert_eq!(world.does(), []);
    world.asks(ONE, 5, Ask::EndLook { folder: "/users/kim/a".into() });
    assert_eq!(world.answers(ONE, 5), [Answer::Ok]);
    assert_eq!(world.does(), [Does::Tell { job: 2, word: Word::Stop }]);
    // The next one has a prompt of its own.
    look(&mut world, 6, "/users/kim/a");
    let does = world.does();
    assert!(matches!(&does[..], [Does::Real { .. }, Does::Allow { job: 3, .. }]), "{does:?}");
}

#[test]
fn a_job_goes_on_when_its_window_closes() {
    let mut world = World::new();
    world.copies(1);
    world.hears(Heard::Left { conn: ONE });
    world.pass(Duration::from_secs(1));
    assert_eq!(world.state(1), Some(State::Running));
    world.says(1, Report::Ended(ended(0)));
    assert!(world.answers.is_empty());
}

#[test]
fn work_for_a_client_ends_with_the_program_that_asked_for_it() {
    let asks = |id, world: &mut World| {
        let items = Items { items: vec![Item::going("/a", format!("/b/{id}"))], more: false };
        let client = Some(helper(None));
        let work = Work { act: Act::Copy, items, check: false, ledger: None, client };
        world.asks(ONE, id, Ask::Do(work));
    };
    let mut world = World::new();
    asks(1, &mut world);
    world.copies(2);
    world.on(1, "sda");
    world.does();
    world.hears(Heard::Left { conn: ONE });
    // Nobody could tell the client what became of it, which would ask again.
    assert_eq!(world.does(), [Does::Tell { job: 1, word: Word::Stop }]);
    world.says(1, Report::Ended(Ended { how: How::Stopped, ..ended(0) }));
    world.pass(Duration::from_secs(1));
    assert_eq!((world.state(1), world.state(2)), (None, Some(State::Running)));
}

#[test]
fn work_for_a_client_that_was_cut_off_stays_when_the_program_leaves() {
    let mut world = World::new();
    let items = Items { items: vec![Item::going("/a", "/b")], more: false };
    let client = Some(helper(None));
    let work = Work { act: Act::Copy, items, check: false, ledger: None, client };
    world.asks(ONE, 1, Ask::Do(work));
    world.on(1, "sda");
    world.says(1, Report::Steps(vec![made("/b")]));
    world.hears(Heard::Over { job: 1 });
    world.does();
    world.hears(Heard::Left { conn: ONE });
    assert_eq!((world.does(), world.state(1)), (vec![], Some(State::CutOff)));
    assert_eq!(world.says_to(1, Saying::Seen), Answer::Ok);
}

#[test]
fn whoever_makes_no_sense_is_refused() {
    let mut world = World::new();
    let words = Answer::Refused(Refusal::Words);
    world.does_work(1, Act::Copy, vec![Item::new("/a")]);
    world.hears(Heard::Nonsense { conn: ONE, id: 2 });
    assert_eq!((world.answers(ONE, 1), world.answers(ONE, 2)), (vec![words.clone()], vec![words]));
    world.asks(ONE, 3, Ask::Back);
    world.asks(ONE, 3, Ask::Back);
    world.asks(ONE, 3, Ask::Back);
    assert_eq!(world.does(), []);
    world.asks(ONE, 3, Ask::Undo { act: 1 });
    assert_eq!(world.does(), [Does::Close { conn: ONE }]);

    // Nobody starts without a greeting.
    let three = Conn(3);
    world.hears(Heard::Connected { conn: three, who: Who::Person(1) });
    world.asks(three, 1, Ask::Back);
    assert_eq!(world.answers(three, 1), [Answer::Refused(Refusal::Words)]);
    world.hears(Heard::Greeted { conn: three, hello: Hello { version: 2 } });
    assert_eq!(world.does(), [Does::Greet { conn: three }, Does::Close { conn: three }]);

    for id in 0..=OPEN_MAX as u32 {
        world.asks(TWO, id, Ask::Back);
        world.answers(TWO, id - id / OPEN_MAX as u32);
    }
    assert_eq!(world.answers(TWO, OPEN_MAX as u32), [Answer::Refused(Refusal::TooMany)]);
}

#[test]
fn items_come_in_lines_of_their_own() {
    let mut world = World::new();
    let items = |path: &str, more| Items { items: vec![Item::new(path)], more };
    let work = Work {
        act: Act::Trash,
        items: items("/a", true),
        check: false,
        ledger: None,
        client: None,
    };
    world.asks(ONE, 1, Ask::Do(work.clone()));
    world.asks(ONE, 1, Ask::Items(items("/b", true)));
    assert_eq!(world.does(), []);
    world.asks(ONE, 1, Ask::Items(items("/c", false)));
    let does = world.does();
    let [Does::Start { job: 1, order }] = &does[..] else { panic!("{does:?}") };
    assert_eq!(order.items, ["/a", "/b", "/c"].map(Item::new));
    world.asks(ONE, 2, Ask::Do(work));
    world.asks(ONE, 2, Ask::Items(items("b", true)));
    world.asks(ONE, 2, Ask::Items(items("/c", true)));
    assert_eq!(world.answers(ONE, 2), [Answer::Refused(Refusal::Words)]);
}

#[test]
fn what_is_in_a_file_is_asked_and_unasked() {
    let mut world = World::new();
    let ask = |file: &str, side| inside::Ask::Preview { file: file.into(), side };
    for (file, side) in [("a", 1), ("/a/../b", 1), ("/a", 0), ("/a", inside::SIDE_MAX + 1)] {
        world.asks(ONE, 1, Ask::Inside(ask(file, side)));
        assert_eq!(world.answers(ONE, 1), [Answer::Refused(Refusal::Words)]);
        world.asks(ONE, 1, Ask::Jobs);
        world.answers(ONE, 1);
        world.asks(ONE, 1, Ask::Close);
    }
    assert_eq!(world.does(), []);
    let ask = ask("/a", 1);
    world.asks(ONE, 2, Ask::Inside(ask.clone()));
    assert_eq!(world.does(), [Does::Inside { conn: ONE, id: 2, ask: ask.clone() }]);
    world.asks(ONE, 2, Ask::Close);
    assert_eq!(world.does(), [Does::Unwanted { conn: ONE, id: 2 }]);
    // One that was answered is over.
    world.asks(ONE, 3, Ask::Inside(ask));
    world.hears(Heard::Listed { conn: ONE, id: 3 });
    world.does();
    world.asks(ONE, 3, Ask::Close);
    assert_eq!(world.does(), []);
}

#[test]
fn what_is_the_systems_is_refused() {
    let mut world = World::new();
    world.copies(1);
    world.says(1, Report::Kept("/b".into()));
    assert_eq!(world.answers(ONE, 1), [Answer::Refused(Refusal::Kept("/b".into()))]);
    world.hears(Heard::Over { job: 1 });
    assert_eq!(world.rows(), []);
}
