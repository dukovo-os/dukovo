// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs ask.

use std::collections::VecDeque;

use file_work::allow::Refused;
use file_work::apps;
use file_work::ask::{
    Answer, Ask, Asked, End, Hello, ITEMS_MAX, Items, Refusal, Row, Say, Saying, VERSION, Work,
};
use file_work::lines::grouped;
use file_work::plan::{Act, Item, Word};
use file_work::said::{Checked, Clash, Ended, Group, How, Left};
use file_work::{is_plain, ledger};

use super::{Does, JOBS_MAX, Service};
use crate::desk::{Conn, Desk, Open, check};
use crate::jobs::{For, Halted, Job, Order, Stage};
use crate::who::AppKey;

impl Service {
    pub(super) fn greeted(&mut self, conn: Conn, hello: Hello) {
        let Some(desk) = self.desks.get_mut(&conn) else { return };
        desk.greeted = true;
        self.does.push(Does::Greet { conn });
        if hello.version != VERSION {
            self.let_go(conn);
        }
    }

    /// Refuses the request `id`, which is over by that.
    pub(super) fn refuse(&mut self, conn: Conn, id: u32, why: Refusal) {
        let sense = why != Refusal::Words;
        self.answer(conn, id, Answer::Refused(why));
        if sense {
            self.desks.get_mut(&conn).map(|desk| desk.made_sense(true));
        } else {
            self.made_no_sense(conn);
        }
    }

    /// Takes that a line made no sense: a few in a row end the connection.
    fn made_no_sense(&mut self, conn: Conn) {
        if self.desks.get_mut(&conn).is_some_and(|desk| !desk.made_sense(false)) {
            self.let_go(conn);
        }
    }

    /// Ends a connection. Whatever it still says is not heard.
    fn let_go(&mut self, conn: Conn) {
        self.does.push(Does::Close { conn });
        self.left(conn);
    }

    pub(super) fn said(&mut self, conn: Conn, asked: Asked) {
        let Asked { id, ask } = asked;
        let Some(desk) = self.desks.get_mut(&conn) else { return };
        let is_open = desk.opened(id).is_some();
        let goes_on = matches!(ask, Ask::Items(_) | Ask::Close);
        if desk.greeted && goes_on && !is_open {
            // It was said before they heard that the request is over.
            return;
        }
        let may = desk.who.may(&ask);
        if let (true, Err(why)) = (desk.greeted, may) {
            // It learns nothing by asking on, and is let go.
            self.answer(conn, id, Answer::App(apps::Answer::Refused(why)));
            return self.made_no_sense(conn);
        }
        let asked = if desk.greeted && goes_on == is_open {
            self.ask(conn, id, ask)
        } else {
            Err(Refusal::Words)
        };
        match asked {
            Ok(()) => {
                self.desks.get_mut(&conn).map(|desk| desk.made_sense(true));
            }
            Err(why) => self.refuse(conn, id, why),
        }
    }

    fn ask(&mut self, conn: Conn, id: u32, ask: Ask) -> Result<(), Refusal> {
        match ask {
            Ask::Do(work) => {
                check(&work)?;
                if work.items.more {
                    return self.open(conn, id, Open::Gathers(Box::new(work)));
                }
                self.begin(conn, id, work)?;
            }
            Ask::Items(items) => self.gather(conn, id, items)?,
            Ask::Say(Say { job, say }) => self.say(conn, id, job, say)?,
            Ask::Jobs => {
                self.open(conn, id, Open::Jobs)?;
                let rows = self.jobs.iter().filter(|job| job.shown).map(Job::row).collect();
                let size = |row: &Row| serde_json::to_vec(row).map_or(0, |line| line.len());
                self.answer_rows(conn, id, rows, size, Answer::Jobs);
                // Who opened something for a job that was over by now learns it.
                if let Some(job) = self.gone {
                    self.answer(conn, id, Answer::NoRow(job));
                }
            }
            Ask::Clashes { job } => {
                let job = self.jobs.get(job).filter(|job| job.halted == Some(Halted::Clashes));
                let rows = job.ok_or(Refusal::NoJob)?.clashes.clone();
                self.answer_rows(conn, id, rows, Clash::size, Answer::Clashes);
            }
            Ask::Left { job } => {
                let rows = self.jobs.get(job).ok_or(Refusal::NoJob)?.left.clone();
                self.answer_rows(conn, id, rows, Left::size, Answer::Left);
            }
            Ask::Undo { act } => {
                self.has_room()?;
                let mut done = self.history.undo(act).ok_or(Refusal::NotLast)?;
                let steps = std::mem::take(&mut done.steps);
                let order = self.steps(steps, done.partly);
                self.work((conn, id), order, For::Undo(Box::new(done)))?;
                self.back_changed = true;
            }
            Ask::Redo { act } => {
                self.has_room()?;
                let mut done = self.history.redo(act).ok_or(Refusal::NotLast)?;
                let steps = std::mem::take(&mut done.steps);
                let order = self.steps(steps, done.partly);
                self.work((conn, id), order, For::Redo(Box::new(done)))?;
                self.back_changed = true;
            }
            Ask::Back => {
                self.open(conn, id, Open::Back)?;
                self.answer(conn, id, Answer::Back(Box::new(self.history.back())));
            }
            Ask::Trash => {
                self.open(conn, id, Open::Looks)?;
                self.does.push(Does::List { conn, id });
            }
            Ask::Empty { drive } => {
                if drive.as_deref().is_some_and(|drive| !is_plain(drive)) {
                    return Err(Refusal::Words);
                }
                self.has_room()?;
                let order = self.items(Act::Empty, drive.map(Item::new).into_iter().collect());
                self.work((conn, id), order, For::New)?;
            }
            Ask::Look { folder } => {
                if !is_plain(&folder) {
                    return Err(Refusal::Words);
                }
                self.has_room()?;
                self.open(conn, id, Open::Looks)?;
                self.does.push(Does::Real { conn, id, folder });
            }
            Ask::EndLook { folder } => {
                if let Some(job) = self.jobs.look_at(conn, &folder) {
                    let number = job.doing.id;
                    self.end_job(number);
                }
                self.answer(conn, id, Answer::Ok);
            }
            Ask::Close => self.closed(conn, id),
            Ask::App(ask) => self.ask_app(conn, id, ask)?,
            Ask::Manage(ask) => self.manage(conn, id, ask)?,
            Ask::Inside(ask) => self.inside(conn, id, ask)?,
        }
        Ok(())
    }

    pub(super) fn open(&mut self, conn: Conn, id: u32, open: Open) -> Result<(), Refusal> {
        self.desks.get_mut(&conn).map_or(Ok(()), |desk| desk.open(id, open))
    }

    pub(super) fn has_room(&self) -> Result<(), Refusal> {
        if self.jobs.iter().count() < JOBS_MAX { Ok(()) } else { Err(Refusal::TooMany) }
    }

    /// Answers with `rows` in groups: one of them, though it is empty, when
    /// there is none.
    pub(super) fn answer_rows<T>(
        &mut self,
        conn: Conn,
        id: u32,
        rows: Vec<T>,
        size: impl Fn(&T) -> usize,
        answer: impl Fn(Group<T>) -> Answer,
    ) {
        let mut groups = grouped(rows, size).into_iter().peekable();
        loop {
            let rows = groups.next().unwrap_or_default();
            let more = groups.peek().is_some();
            self.answer(conn, id, answer(Group { rows, more }));
            if !more {
                break;
            }
        }
    }

    // Work.

    fn gather(&mut self, conn: Conn, id: u32, items: Items) -> Result<(), Refusal> {
        let Some(desk) = self.desks.get_mut(&conn) else { return Ok(()) };
        let Some(Open::Gathers(work)) = desk.opened(id) else { return Err(Refusal::Words) };
        let (act, ledger) = (work.act.clone(), work.ledger.clone());
        let further = Work { act, items, check: false, ledger, client: None };
        let is_long = work.items.items.len() + further.items.items.len() > ITEMS_MAX;
        let sound = if is_long { Err(Refusal::TooLong) } else { check(&further) };
        let more = further.items.more;
        if sound.is_ok() {
            work.items.items.extend(further.items.items);
            if more {
                return Ok(());
            }
        }
        let Some(Open::Gathers(work)) = desk.close(id) else { return Ok(()) };
        sound?;
        self.begin(conn, id, *work)
    }

    fn begin(&mut self, conn: Conn, id: u32, mut work: Work) -> Result<(), Refusal> {
        self.has_room()?;
        if let Some(app) = work.client.as_ref().and_then(|client| client.app.as_ref()) {
            self.keeps_out_of_hands(app, &work)?;
        }
        // The plan is written down, and what the job does is seen by others.
        let password = work.act.take_password();
        let mut order = self.items(work.act, work.items.items);
        order.plan.check = work.check;
        order.client = work.client.map(|client| client.name);
        order.plan.ledger = work.ledger.map(|name| ledger::path(&self.person.home, &name));
        let number = self.work((conn, id), order, For::New)?;
        if let Some(job) = self.jobs.get_mut(number) {
            job.password = password;
        }
        Ok(())
    }

    /// Refuses `work` that is done for `app` if it puts something where that
    /// app has files: what an app has done through another program is held to
    /// what is in its own hands.
    fn keeps_out_of_hands(&self, app: &AppKey, work: &Work) -> Result<(), Refusal> {
        let hands = &self.apps.common.hands;
        for Item { path, to, .. } in &work.items.items {
            let place = match to {
                Some(to) if hands.would_have(app, to) => to,
                // Only the Trash knows where it goes.
                None if work.act == Act::PutBack => path,
                _ => continue,
            };
            return Err(Refusal::Handed(place.clone()));
        }
        Ok(())
    }

    /// Has a job do `order`, which answers `asker` when it ends, and gives
    /// its number.
    pub(super) fn work(
        &mut self,
        asker: (Conn, u32),
        order: Order,
        is_for: For,
    ) -> Result<u64, Refusal> {
        let number = self.add(order, is_for, Some(asker));
        if let Err(why) = self.open(asker.0, asker.1, Open::Job(number)) {
            self.drop_job(number);
            return Err(why);
        }
        Ok(number)
    }

    /// Takes that nobody waits for the request `id` any more. Work goes on
    /// without it. A prompt for a look that nobody waits for closes.
    fn closed(&mut self, conn: Conn, id: u32) {
        self.apps_closed(|asker| asker == (conn, id));
        if let Some(Open::Inside | Open::Watches) = self.close(conn, id) {
            self.does.push(Does::Unwanted { conn, id });
            return;
        }
        let mut in_vain = None;
        for job in self.jobs.iter_mut() {
            job.asker = job.asker.filter(|asker| *asker != (conn, id));
            if let For::Look { conn: whose, waits, .. } = &mut job.is_for
                && *whose == conn
            {
                // Its answer still comes, before those to others.
                let of = waits.iter_mut().filter(|(wait, _)| *wait == Some(id));
                of.for_each(|(wait, _)| *wait = None);
                if job.stage != Stage::Alive && waits.iter().all(|(wait, _)| wait.is_none()) {
                    in_vain = Some(job.doing.id);
                }
            }
        }
        if let Some(job) = in_vain {
            self.give_up(job);
        }
    }

    /// Ends the job `number`, wherever it is. One that was cut off runs no
    /// more, and is the person's to go on with or to leave.
    fn end_job(&mut self, number: u64) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        if matches!(job.stage, Stage::New | Stage::Asking) {
            self.give_up(number);
        } else if job.stage == Stage::Alive && !job.stopping {
            job.stopping = true;
            self.does.push(Does::Tell { job: number, word: Word::Stop });
        }
    }

    /// Takes that a connection ended. What it asked for goes on, but for
    /// what an administrator has not allowed yet: a prompt whose window is
    /// gone would puzzle whoever sees it. Nor does work for an AI client,
    /// which nobody can tell what became of it: it would ask for it again.
    pub(super) fn left(&mut self, conn: Conn) {
        self.desks.remove(&conn);
        self.apps_closed(|asker| asker.0 == conn);
        let (mut given_up, mut ends) = (Vec::new(), Vec::new());
        for job in self.jobs.iter_mut() {
            if matches!(&job.is_for, For::Look { conn: whose, .. } if *whose == conn) {
                ends.push(job.doing.id);
            } else if job.asker.is_some_and(|(whose, _)| whose == conn) {
                job.asker = None;
                if job.doing.client.is_some() {
                    ends.push(job.doing.id);
                } else if job.administrator && matches!(job.stage, Stage::New | Stage::Asking) {
                    given_up.push(job.doing.id);
                }
            }
        }
        for job in ends {
            self.end_job(job);
        }
        for job in given_up {
            self.give_up(job);
        }
    }

    /// Takes a job off before it began, and closes the prompt for it.
    fn give_up(&mut self, number: u64) -> Option<Job> {
        if self.jobs.get(number)?.stage == Stage::Asking {
            self.does.push(Does::Cancel { job: number });
        }
        self.drop_job(number)
    }

    // What is said to a job.

    fn say(&mut self, conn: Conn, id: u32, number: u64, say: Saying) -> Result<(), Refusal> {
        let now = self.now.tick;
        let job = self.jobs.get_mut(number).filter(|job| job.shown && !job.stopping);
        let job = job.ok_or(Refusal::NoJob)?;
        let mut word = None;
        match (say, &job.stage) {
            (Saying::Again { administrator }, Stage::Ended(_)) => {
                return self.again(conn, id, number, administrator);
            }
            (Saying::Pause, Stage::New | Stage::Alive) if job.halted.is_none() => {
                job.paused = true;
            }
            (Saying::Go, Stage::Alive)
                if matches!(job.halted, Some(Halted::Before(_) | Halted::Held { .. })) =>
            {
                (job.paused, job.holds) = (false, false);
                word = Some(Word::Go);
            }
            (Saying::Answer(answer), Stage::Alive) if job.halted == Some(Halted::Clashes) => {
                (job.paused, job.holds) = (false, false);
                word = Some(Word::Answer(answer));
            }
            (Saying::Password(password), Stage::Alive)
                if matches!(job.halted, Some(Halted::Locked { .. })) =>
            {
                (job.paused, job.holds) = (false, false);
                // The next archive may have the same.
                job.password = Some(password.clone());
                word = Some(Word::Password(password));
            }
            (Saying::Go, Stage::New | Stage::Alive) if job.halted.is_none() => job.paused = false,
            (Saying::Check(check), Stage::New | Stage::Asking | Stage::Alive) => {
                job.check = check;
                word = (job.stage == Stage::Alive).then_some(Word::Check(check));
            }
            (Saying::Stop, Stage::Alive) => {
                job.stopping = true;
                word = Some(Word::Stop);
            }
            (Saying::Stop, Stage::New | Stage::Asking) => {
                if let Some(job) = self.give_up(number) {
                    self.answer_last(job.asker, Answer::Ended(Box::new(nothing_done(&job))));
                } else {
                    self.leaves.insert(number);
                    self.does.push(Does::Load { job: number });
                }
            }
            (Saying::First, Stage::New | Stage::Alive) => self.jobs.go_first(number, now),
            (Saying::Go, Stage::CutOff) => {
                // Its prompt, if it has one, opens where they said so.
                job.program = self.desks.get(&conn).map_or(0, Desk::program);
                self.does.push(Does::Load { job: number });
            }
            (Saying::Seen, Stage::CutOff) => {
                self.leaves.insert(number);
                self.does.push(Does::Load { job: number });
            }
            (Saying::Seen, Stage::Ended(_)) => {
                self.take_off(number);
            }
            _ => return Err(Refusal::NoJob),
        }
        self.does.extend(word.map(|word| Does::Tell { job: number, word }));
        self.changed.insert(number);
        self.answer(conn, id, Answer::Ok);
        Ok(())
    }

    /// Does what the job `number` left out, in a job of its own.
    fn again(
        &mut self,
        conn: Conn,
        id: u32,
        number: u64,
        administrator: bool,
    ) -> Result<(), Refusal> {
        if self.jobs.iter().any(|job| job.instead_of == Some(number)) {
            // It is on its way already, and the row goes as it begins.
            return Err(Refusal::NoJob);
        }
        let job = self.jobs.get(number).ok_or(Refusal::NoJob)?;
        let administrator = administrator || job.administrator;
        let password = job.password.clone();
        let (order, is_for) = match &job.is_for {
            For::Undo(done) => (self.steps(job.rest.clone(), true), For::Undo(done.clone())),
            For::Redo(done) => (self.steps(job.rest.clone(), true), For::Redo(done.clone())),
            _ => {
                // What is in the Trash is deleted like anything else.
                let act = Some(job.doing.act.clone()).filter(|act| *act != Act::Empty);
                let act = act.unwrap_or(Act::Delete);
                let is_archive = matches!(act, Act::Pack(_) | Act::Unpack(_));
                if is_archive && administrator {
                    return Err(Refusal::NoJob);
                }
                // What did not go into an archive or come out of one has no
                // place to go by itself.
                let left = job.left.iter().filter(|left| !is_archive || left.to.is_some());
                let items = left.map(|left| again(&act, left, job.free)).collect();
                let mut order = self.items(act, items);
                order.plan.check = job.check;
                // As root it would write to a file of the person's.
                order.plan.ledger = job.ledger.clone().filter(|_| !administrator);
                order.plan.through_none = job.through_none;
                (order, For::New)
            }
        };
        if order.items.is_empty() && order.steps.is_empty() {
            return Err(Refusal::NoJob);
        }
        let new = self.work((conn, id), order, is_for)?;
        if let Some(job) = self.jobs.get_mut(new) {
            job.administrator = administrator;
            job.instead_of = Some(number);
            job.password = password;
        }
        Ok(())
    }

    // Looking into folders.

    /// Answers with what is in `folder`, once an administrator let the
    /// person look.
    pub(super) fn look(&mut self, conn: Conn, id: u32, folder: String) {
        let is_open = self
            .desks
            .get_mut(&conn)
            .is_some_and(|desk| desk.opened(id).is_some_and(|open| *open == Open::Looks));
        if !is_open {
            return;
        }
        if let Some(job) = self.jobs.look_at(conn, &folder)
            && let For::Look { waits, .. } = &mut job.is_for
        {
            waits.push_back((Some(id), folder.clone()));
            if job.stage == Stage::Alive {
                self.does.push(Does::Tell { job: job.doing.id, word: Word::Look(folder) });
            }
            return;
        }
        let order = self.items(Act::Look, vec![Item::new(folder.clone())]);
        let waits = VecDeque::from([(Some(id), folder.clone())]);
        let number = self.add(order, For::Look { conn, top: folder, waits }, None);
        if let Some(job) = self.jobs.get_mut(number) {
            job.program = self.desks.get(&conn).map_or(0, Desk::program);
        }
    }

    /// Takes whether an administrator allowed the job `number`.
    pub(super) fn allowed(&mut self, number: u64, allowed: Result<(), Refused>) {
        let now = self.now;
        // One that was given up as they said yes hears nobody, and ends.
        let Some(job) = self.jobs.get_mut(number) else { return };
        if let Err(why) = allowed {
            let why = match why {
                Refused::Kept { path, .. } => Refusal::Kept(path),
                why => Refusal::NotAllowed(why),
            };
            let Some(job) = self.drop_job(number) else { return };
            let waits = if let For::Look { conn, waits, .. } = &job.is_for {
                waits.iter().filter_map(|(id, _)| Some((*conn, (*id)?))).collect()
            } else {
                Vec::from_iter(job.asker)
            };
            for asker in waits {
                self.answer_last(Some(asker), Answer::Refused(why.clone()));
            }
            return;
        }
        job.stage = Stage::Alive;
        // It was not at work while the prompt was open.
        job.began = (now.wall, now.tick);
        if let For::Look { waits, .. } = &job.is_for {
            for (_, folder) in waits.iter().skip(1) {
                self.does.push(Does::Tell { job: number, word: Word::Look(folder.clone()) });
            }
        }
        self.changed.insert(number);
        self.replaces(number);
    }
}

/// The end of a job that did not begin.
pub(super) fn nothing_done(job: &Job) -> End {
    let ended = Ended {
        how: How::Stopped,
        done: 0,
        of: job.doing.count,
        bytes: 0,
        stayed: 0,
        left: 0,
        not_kept: Vec::new(),
        checked: Checked::No,
    };
    End { act: None, ended, left: Vec::new(), made: Vec::new(), went: Vec::new() }
}

/// The item that does what was left out.
fn again(act: &Act, left: &Left, free: bool) -> Item {
    let Left { path, to, entry, .. } = left.clone();
    match act {
        // What is made of nothing goes by where it was to be.
        Act::MakeFolder => Item { free, ..Item::going("", to.unwrap_or(path)) },
        Act::MakeFile if to.as_ref().is_none_or(|to| *to == path) => {
            Item { free, ..Item::going("", path) }
        }
        _ => Item { to, free, entry, ..Item::new(path) },
    }
}
