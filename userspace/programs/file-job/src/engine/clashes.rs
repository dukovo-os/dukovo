// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Names that were taken. The job goes on with everything else, and asks
//! about all of them at once when nothing else is left to do.

use std::collections::HashMap;

use file_work::lines::grouped;
use file_work::names::{self, Names};
use file_work::places;
use file_work::plan::{Act, Item, Seen, Word};
use file_work::said::{Answer, Choice, Clash, Report, Side, Why};
use file_work::{is_in, join, split};

use super::copy::{To, is_like};
use super::moves::LOOKS;
use super::{At, Done, Halt, Job, Next};
use crate::files::{Facts, Files, Kind};
use crate::talk::Talk;

/// What happens to what has a name that something else is to have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Over {
    /// It stays, whatever comes.
    Nothing,
    /// It goes to the Trash.
    Trash,
    /// It is deleted for good, if it still is what the person was shown: they
    /// said so of a place without a Trash.
    ForGood(Shown),
}

/// What the person was shown of something that is to be replaced for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    seen: Seen,
    /// The sum of all that is in it, for a folder.
    inside: Option<u64>,
}

/// Why something still has a name that something else was to have.
pub(super) enum InTheWay {
    /// It could not go.
    Stays(Why),
    /// It is not what the person was shown.
    Another(Facts),
}

/// A file that met another with its name.
#[derive(Clone, Debug)]
pub(super) struct Met {
    from: String,
    to: String,
    facts: Facts,
    there: Facts,
    /// The sum of all that was in it when the person was asked, for a folder
    /// that would be deleted.
    inside: Option<u64>,
    covered: bool,
    /// Whether the person was told that what is there goes to the Trash.
    trash: bool,
    /// What the person said to do.
    pub(super) choice: Option<Chosen>,
    /// Whether the item it is of is finished but for this.
    pub(super) kept: bool,
}

/// What the person said to do with one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Chosen {
    choice: Choice,
    /// Whether it is left out all the same if both hold the same.
    unless_same: bool,
}

impl Met {
    /// Whether it is of what is at `path`, or in there.
    pub(super) fn is_from(&self, path: &str) -> bool {
        is_in(&self.from, path)
    }

    fn side(path: &str, facts: &Facts) -> Side {
        Side {
            path: path.to_owned(),
            folder: facts.kind == Kind::Folder,
            size: if facts.kind == Kind::Folder { 0 } else { facts.seen.size },
            modified: facts.seen.modified,
        }
    }
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// Notes that the file at `from` found `there` where it goes.
    pub(super) fn clash(
        &mut self,
        (from, name, facts): (&At<F>, &str, &Facts),
        (into, to, there): (&At<F>, &To, &Facts),
    ) {
        let (from, goal) = (from.path_of(name), into.path_of(&to.name));
        // Nothing is asked where the person can only choose another name.
        if self.undoing() || matches!(self.plan.act, Act::Link | Act::MakeFolder | Act::MakeFile) {
            self.leave(&from, Some(&goal), Why::Taken);
            return;
        }
        self.clashed += 1;
        // Met before a drive went, and what to do is known.
        let known = |met: &Met| met.from == from && met.to == goal;
        if self.again && !self.resolving && self.clashes.iter().any(known) {
            return;
        }
        let (facts, there, covered) = (*facts, *there, to.covered);
        let (inside, trash, choice, kept) = (None, false, None, false);
        let met = Met { from, to: goal, facts, there, inside, covered, trash, choice, kept };
        self.clashes.push(met);
    }

    /// Asks about the names that were taken, and does what the person says,
    /// until none is left.
    pub(super) fn resolve(&mut self) -> Done<()> {
        while !self.clashes.is_empty() {
            if self.clashes.iter().any(|met| met.choice.is_none()) {
                self.ask()?;
            }
            self.resolving = true;
            let known = self.clashes.len();
            for at in 0..known {
                let met = self.clashes[at].clone();
                self.settle_one(&met)?;
            }
            self.settle()?;
            // They are off the list once no drive can take that back. What
            // was in the way again is behind them.
            self.save()?;
            self.clashes.drain(..known);
            self.resolving = false;
        }
        self.take_later()?;
        self.empty_hollow()
    }

    /// Says the rows nothing was said about yet, and waits for the answer.
    fn ask(&mut self) -> Done<()> {
        let open = |met: &&Met| met.choice.is_none();
        let mut met: Vec<Met> = self.clashes.iter().filter(open).cloned().collect();
        let mut rows = Vec::with_capacity(met.len());
        for (id, met) in met.iter_mut().enumerate() {
            let (mut trash, mut there) = (false, met.to.clone());
            if let Some((folder, name)) = split(&met.to)
                && let Ok(into) = self.place(folder)
            {
                trash = self.bin_for(&into)?.is_some();
                there = into.path_of(&self.known_name(&into, name));
                if !trash {
                    met.inside = self.sum_inside(&into, name, &met.there)?;
                }
            }
            met.trash = trash;
            let (from, to) = (Met::side(&met.from, &met.facts), Met::side(&there, &met.there));
            rows.push(Clash { id: id as u32, from, to, trash });
        }
        let mut groups = grouped(rows, Clash::size).into_iter().peekable();
        while let Some(rows) = groups.next() {
            let more = groups.peek().is_some();
            self.talk.say(Report::Clashes { rows, more });
        }
        let answer = self.wait_for_answer()?;
        self.pace.rested();
        self.talk.say(Report::Going);
        let by_hand: HashMap<u32, Choice> = answer.rows.iter().copied().collect();
        let unchosen: HashMap<u32, Choice> = answer.unchosen.iter().copied().collect();
        let open = self.clashes.iter_mut().filter(|met| met.choice.is_none());
        for ((id, met), told) in open.enumerate().zip(met) {
            (met.trash, met.inside) = (told.trash, told.inside);
            let id = id as u32;
            let chosen = by_hand.get(&id).copied();
            let unless_same = answer.leave_same && chosen.is_none();
            let choice = chosen.or_else(|| unchosen.get(&id).copied()).unwrap_or(answer.others);
            met.choice = Some(Chosen { choice, unless_same });
        }
        Ok(())
    }

    fn wait_for_answer(&mut self) -> Done<Answer> {
        loop {
            match self.talk.hear(None) {
                Some(Word::Answer(answer)) => return Ok(answer),
                Some(Word::Stop) => return Err(Halt::Stopped),
                Some(Word::Check(check)) => self.check = check,
                _ => {}
            }
        }
    }

    fn settle_one(&mut self, met: &Met) -> Done<()> {
        self.listen()?;
        let Some((from, name, facts)) = self.source(&Item::going(&*met.from, &*met.to))? else {
            return Ok(());
        };
        let Some((goal, new)) = split(&met.to) else { return Ok(()) };
        let Some(into) = self.opened(goal, &met.from, Some(&met.to))? else { return Ok(()) };
        let mut to = To { covered: met.covered && !self.is_said(goal), ..To::new(new) };
        let there = loop {
            match self.last_look(&into, new) {
                Ok(there) => break there,
                Err(e) => {
                    if self.failed(&met.from, Some(&met.to), &e)? == Next::LeftOut {
                        return Ok(());
                    }
                }
            }
        };
        // What it made there itself before a drive went is found when it
        // gets there, unless the drive took it back.
        let is_own = |job: &mut Self, there: &Facts| {
            let own = job.is_own(&met.to, &met.from);
            let same = there.kind == facts.kind && is_like(&facts.seen, &there.seen);
            if own && !same {
                job.given.remove(&job.hash(&met.to));
            }
            own && same
        };
        if let Some(there) = there.filter(|there| !is_own(self, there)) {
            // The person saw one certain file: another that came since is
            // not what they meant.
            if self.is_ours(&into, new) {
                to.free = true;
            } else if !self.is_the_one(&met.there.seen, &there) {
                self.clash((&from, &name, &facts), (&into, &to, &there));
                return Ok(());
            }
            let Some(Chosen { mut choice, unless_same }) = met.choice else { return Ok(()) };
            if unless_same && self.holds_same((&from, &name, &facts), (&into, new, &there))? {
                choice = Choice::LeaveOut;
            }
            let is_older = there.seen.modified < facts.seen.modified;
            match choice {
                _ if to.free => {}
                Choice::KeepBoth => to.free = true,
                Choice::LeaveOut => return self.stays_out(&met.from),
                Choice::ReplaceOlder if !is_older => return self.stays_out(&met.from),
                Choice::Replace | Choice::ReplaceOlder => {
                    // For good only if that is what the person was told.
                    let bin = met.trash || self.bin_for(&into)?.is_some();
                    let moves = self.plan.act == Act::Move;
                    if moves
                        && !bin
                        && self.holds_same((&from, &name, &facts), (&into, new, &there))?
                        && self.may_be_one(&from, &into)
                    {
                        self.leave(&met.from, Some(&met.to), Why::Taken);
                        return Ok(());
                    }
                    to.over = if bin {
                        Over::Trash
                    } else {
                        Over::ForGood(Shown { seen: met.there.seen, inside: met.inside })
                    };
                }
            }
        }
        match self.plan.act {
            Act::Copy => self.copy(&from, &name, facts, &into, to),
            _ => self.move_to(&from, &name, facts, &into, to),
        }
    }

    /// Whether the two folders may be one. Two ways can lead to one folder of
    /// another computer, or to one that this computer shares, each with its
    /// own numbers. The file that a move puts there would then be the very
    /// one that it takes away. What is made in one folder shows whether it is
    /// in the other too.
    pub(super) fn may_be_one(&mut self, from: &At<F>, into: &At<F>) -> bool {
        if !self.known_drive(from).remote && !self.known_drive(into).remote {
            return false;
        }
        let ways = [from.id, into.id];
        if let Some((known, is_one)) = self.one_folder
            && known == ways
        {
            return is_one;
        }
        let new = names::part("one", self.plan.mark, self.files.random());
        self.will_change(into);
        self.parts.push((into.path.clone(), new.clone()));
        let made = self.files.create(&into.folder, &new, 0o600).map(drop);
        let found = made.and_then(|()| self.files.facts(&from.folder, &new));
        let mut goes = (0..LOOKS).map(|_| self.files.remove(&into.folder, &new));
        _ = goes.find(Result::is_ok);
        // What cannot be found out now may be found out later.
        let Ok(found) = found else { return true };
        self.one_folder = Some((ways, found.is_some()));
        found.is_some()
    }

    /// The sum of all that is in the folder `name`, as `there` says; none for
    /// a file, or a folder that cannot be looked at whole.
    fn sum_inside(&mut self, into: &At<F>, name: &str, there: &Facts) -> Done<Option<u64>> {
        if there.kind != Kind::Folder {
            return Ok(None);
        }
        self.sum_of(into, name, None)
    }

    fn stays_out(&mut self, path: &str) -> Done<()> {
        self.stay_out.insert(self.hash(path));
        self.open.stayed += 1;
        self.count();
        Ok(())
    }

    /// Takes away what has the name `name` in `into`, for something else to
    /// have it. Gives what is needed to put it back, if it can be.
    pub(super) fn put_away(
        &mut self,
        into: &At<F>,
        name: &str,
        over: Over,
    ) -> Done<Result<Option<PutAway>, InTheWay>> {
        let path = join(&into.path, name);
        if let Some(keeper) = places::keeper(&path, &self.plan.person.home) {
            return Ok(Err(InTheWay::Stays(Why::Kept(keeper))));
        }
        let there = loop {
            match self.last_look(into, name) {
                Ok(there) => break there,
                Err(e) => {
                    if self.failed(&path, None, &e)? == Next::LeftOut {
                        return Ok(Ok(None));
                    }
                }
            }
        };
        let Some(there) = there else { return Ok(Ok(None)) };
        if let Over::ForGood(shown) = over {
            let inside = self.sum_inside(into, name, &there)?;
            // Of a folder that cannot be looked at whole nobody knows whether
            // it is what the person was shown.
            if there.kind == Kind::Folder && inside.is_none() {
                return Ok(Err(InTheWay::Stays(Why::Unreadable)));
            }
            let is_it =
                self.as_numbered(&shown.seen, &there.seen) == shown.seen && inside == shown.inside;
            if !is_it {
                return Ok(Err(InTheWay::Another(there)));
            }
            let (left, done) = (self.open.left.len(), self.pace.done);
            self.delete(into, name, &there, 0)?;
            self.pace.done = done;
            // What could not be deleted has its own row, and still stands
            // in the way.
            return Ok(match self.open.left.get(left) {
                Some(row) => Err(InTheWay::Stays(row.why.clone())),
                None => Ok(None),
            });
        }
        let steps = self.steps.steps.len();
        let known = self.known_name(into, name);
        match self.throw_away(into, &known, &there)? {
            // Some of it is there still, and has rows of its own.
            Ok(_) if matches!(self.files.facts(&into.folder, &known), Ok(Some(_))) => {
                Ok(Err(InTheWay::Stays(Why::Taken)))
            }
            Ok(at) => {
                let given = self.given.remove(&self.hash(&path));
                Ok(Ok(Some(PutAway { at, name: known, steps, given })))
            }
            Err(why) => Ok(Err(InTheWay::Stays(why))),
        }
    }

    /// The name that what is found as `name` in `into` really has: to FAT
    /// and its like `A` and `a` are one.
    pub(super) fn known_name(&mut self, into: &At<F>, name: &str) -> String {
        if self.drive(into).names == Names::Windows {
            // Undone, it is to have its own name again, and not one like it.
            let mut looks = (0..LOOKS).map(|_| self.files.names(&into.folder));
            let names = looks.find_map(Result::ok).unwrap_or_default();
            let like = name.to_lowercase();
            if !names.iter().any(|known| known == name)
                && let Some(known) = names.into_iter().find(|known| known.to_lowercase() == like)
            {
                return known;
            }
        }
        name.to_owned()
    }

    /// Puts back what [`Job::put_away`] took, since nothing came of what was
    /// to have the name.
    pub(super) fn put_back_again(&mut self, into: &At<F>, name: &str, put_away: PutAway) {
        let (steps, given) = (put_away.steps, put_away.given);
        if self.fetch_back(into, put_away) {
            self.steps.split_off(steps);
            if let Some(from) = given {
                self.given.insert(self.hash(&into.path_of(name)), from);
            }
        }
    }

    /// Has what was thrown away have its name in `into` again, and says
    /// whether it does.
    pub(super) fn fetch_back(&mut self, into: &At<F>, put_away: PutAway) -> bool {
        let Some((files, thrown)) = split(&put_away.at) else { return false };
        let Ok(bin) = self.place(files) else { return false };
        let back = self.files.rename(&bin.folder, thrown, &into.folder, &put_away.name);
        if back.is_ok() {
            self.forget_thrown(&put_away.at);
        }
        self.put_back.push((into.path.clone(), put_away));
        back.is_ok()
    }
}

/// What was put in the Trash to make way.
pub(super) struct PutAway {
    /// Its path there.
    at: String,
    /// The name it had.
    name: String,
    /// How many steps there were before.
    steps: usize,
    /// Where this job had it from, if it made it.
    given: Option<u64>,
}
