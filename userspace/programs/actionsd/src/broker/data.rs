// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runs that reach an app's own data from outside the app, and wait
//! for the person's yes (ADR 1099): a command that `bundle data` runs, and
//! an app run with arguments when its manifest says that these reach its
//! data.
//!
//! bundle(1) asks through `actions data`, with a number and nothing more.
//! What the card says comes from bundled(8), where the run itself waits,
//! and the yes goes there too: neither the program that asks nor bundle,
//! which that program controls as it does every process it makes, has a
//! say in either. The number counts only from the process that asked for
//! the run, so no program has the person asked about another's.
//!
//! The client is whoever ran bundle, named as any client is. A yes to a
//! command is for that one run. A yes to an app's arguments holds for that
//! app and that client until the client's process ends, and only while
//! bundle is a child that the client made to run it: a program that the
//! client ran before, and that became bundle, has none of it. What the
//! person typed at a prompt of their own needs no card for an app's
//! arguments, as the line says what the card would.

use std::collections::BTreeSet;

use actions::NO_CARD;
use actions::manage::Reply;
use consent::{Asks, Data, Reach};
use window_protocols::consent::Answer;

use super::{Broker, CONNS_OF_ONE, Connected, Stage, TOO_MANY, note, note_quiet};
use crate::call::made;
use crate::links::bundled::Waits;
use crate::log::{Answered, Canceler, End, InApp, What};
use crate::now::Now;
use crate::state::{CardNumber, Conn, Does};
use crate::told::Told;
use crate::who::{AppKey, Identity, Named};

/// How many of these cards are out at once. The window server takes 64, of
/// which those for calls have most.
const CARDS_MOST: usize = 8;

/// How many yeses to an app's arguments are kept at once. Each took the
/// person a press and ends with a program; past these one is asked again.
const KEPT_MOST: usize = 256;

/// What a program hears that asks about a run it did not start.
const NOT_YOURS: &str = "only the program that asked for a run has you asked about it";

/// What is said to whoever runs `actions data` by hand.
const NOT_BUNDLE: &str = "bundle(1) asks for this, when a program runs it";

/// What is said while the log cannot be written.
const NOT_LOGGED: &str = "it cannot be written down now who reaches the data of apps: is the disk \
     full?";

/// A connection of `actions data`.
#[derive(Debug)]
pub(super) struct Asking {
    named: Named,
    /// The client's process, whatever its name is kept by.
    client: u64,
    /// bundle's process.
    bundle: u64,
    /// Whether the client made that one to run bundle, which is then all it
    /// ever ran.
    fresh: bool,
    /// The number of the run.
    run: u64,
    at: At,
}

/// How far it is.
#[derive(Debug)]
enum At {
    /// bundled is asked what the run asks.
    Asked,
    /// Its card waits until another is answered.
    Behind(Box<Waits>),
    /// The person is asked.
    Card(CardNumber, Box<Waits>),
    /// bundled is told that the run may go on.
    Allowed,
}

impl Asking {
    /// The process with whose end the client ends.
    pub(super) fn client(&self) -> u64 {
        self.client
    }
}

/// The yeses to apps' arguments, each for a client's process and an app.
#[derive(Debug, Default)]
pub(super) struct Kept(BTreeSet<(u64, AppKey)>);

impl Kept {
    /// Forgets those for apps that are not installed any more.
    pub(super) fn only(&mut self, is_installed: impl Fn(&AppKey) -> bool) {
        self.0.retain(|(_, app)| is_installed(app));
    }
}

impl Broker {
    /// Reads who asks on `conn` from `bundle` on, which ran `actions` for
    /// it: the client is whoever ran bundle, and a shell that vouches for a
    /// line has made bundle's process for it.
    ///
    /// # Errors
    ///
    /// Why the connection is refused.
    pub(super) fn is_from_bundle(&mut self, conn: Conn, now: Now) -> Result<(), &'static str> {
        let Some(connected) = self.conns.get_mut(&conn) else { return Ok(()) };
        let processes = &mut connected.lineage.processes;
        let [actions, bundle, ..] = &processes[..] else { return Err(NOT_BUNDLE) };
        let same = (actions.user, actions.login) == (bundle.user, bundle.login);
        let files = (actions.file, bundle.file);
        if files != (Some(self.here.actions), Some(self.here.bundle)) || !same {
            return Err(NOT_BUNDLE);
        }
        processes.remove(0);
        connected.typed = self.typed.take(&connected.lineage, now.tick);
        // Each comes from a bundle of its own, so they count for who ran it.
        let from = |one: &Connected| one.lineage.processes.get(1).map(|process| process.number);
        let client = self.conns.get(&conn).and_then(from);
        let of_one = self.conns.values().filter(|one| !one.over && from(one) == client);
        if of_one.count() > CONNS_OF_ONE { Err(TOO_MANY) } else { Ok(()) }
    }

    /// The client of `conn` is `named`: asks bundled what `run` asks.
    pub(super) fn asks_for_data(&mut self, conn: Conn, named: Named, run: u64) {
        let Some(connected) = self.conns.get(&conn) else { return };
        if !named.local {
            return self.fails(conn, NO_CARD);
        }
        if self.state.stopped {
            return self.fails(conn, &Told::StoppedByThePerson.to_string());
        }
        let [bundle, client, ..] = &connected.lineage.processes[..] else { return };
        let (client, bundle, fresh) = (client.number, bundle.number, bundle.programs == 1);
        self.state.does.extend([Does::Watch { process: client }, Does::Asked { run }]);
        let asking = Asking { named, client, bundle, fresh, run, at: At::Asked };
        self.stage(conn, Stage::Data(Box::new(asking)));
    }

    /// The connections of `actions data`.
    fn asking(&self) -> impl Iterator<Item = (Conn, &Asking)> {
        self.conns.iter().filter_map(|(conn, one)| match &one.stage {
            Stage::Data(asking) => Some((*conn, &**asking)),
            _ => None,
        })
    }

    /// The connections of those that `is` holds for.
    fn asking_that(&self, is: impl Fn(&Asking) -> bool) -> Vec<Conn> {
        self.asking().filter(|(_, asking)| is(asking)).map(|(conn, _)| conn).collect()
    }

    /// Takes what `conn` asks out of it, to put back or to answer.
    fn takes_asking(&mut self, conn: Conn) -> Option<Box<Asking>> {
        let stage = self.conns.get_mut(&conn).map(|one| &mut one.stage)?;
        match std::mem::replace(stage, Stage::Over) {
            Stage::Data(asking) => Some(asking),
            other => {
                *stage = other;
                None
            }
        }
    }

    /// bundled said what `run` asks, or that it waits no more.
    pub(super) fn data_asked(&mut self, run: u64, waits: &Result<Box<Waits>, String>, now: Now) {
        let asks = |one: &Asking| one.run == run && matches!(one.at, At::Asked);
        for conn in self.asking_that(asks) {
            let waits = match waits {
                Ok(waits) => waits,
                Err(why) => {
                    self.fails(conn, why);
                    continue;
                }
            };
            let twice = |one: &Asking| one.run == run && !matches!(one.at, At::Asked);
            let twice = self.asking().any(|(_, one)| twice(one));
            let Some(asking) = self.takes_asking(conn) else { continue };
            if twice || asking.bundle != waits.process {
                self.fails(conn, NOT_YOURS);
                continue;
            }
            let paced = self.state.pace.get_mut();
            if let Err(told) = paced.call(&asking.named.identity, Some(&waits.app), now.tick) {
                self.fails(conn, &told.to_string());
                continue;
            }
            self.decides_data(conn, asking, waits.clone(), now);
        }
    }

    /// Has the run of `asking` go on, be asked about or wait for that, or
    /// refuses it.
    fn decides_data(&mut self, conn: Conn, mut asking: Box<Asking>, waits: Box<Waits>, now: Now) {
        if self.needs_no_card(&asking, &waits) {
            return self.lets_data(conn, asking, &waits, None, now);
        }
        if let Some(told) = self.state.grants.withholds_data(&asking.named, now) {
            return self.refuses_data(conn, &asking, &waits, (None, &told.to_string()), now);
        }
        // One of a client's is out at a time, and each is decided on what
        // the person said to the one before.
        let cards = || self.asking().filter(|(_, one)| matches!(one.at, At::Card(..)));
        let same = |one: &Asking| one.named.identity == asking.named.identity;
        if cards().count() >= CARDS_MOST || cards().any(|(_, one)| same(one)) {
            asking.at = At::Behind(waits);
            return self.stage(conn, Stage::Data(asking));
        }
        let shows = match made(&asking.named, self.card_of(&asking, &waits)) {
            Ok(shows) => shows,
            Err(why) => {
                let told = why.told().to_string();
                return self.refuses_data(conn, &asking, &waits, (None, &told), now);
            }
        };
        let state = &mut self.state;
        state.grants.asked_for_data(&asking.named, now);
        let card = state.new_card();
        let prefixes = state.prefixes(&asking.named);
        let client = state.clients.number(asking.named.clone(), prefixes);
        state.does.push(Does::Card { card, client, follows: false, shows });
        asking.at = At::Card(card, waits);
        self.stage(conn, Stage::Data(asking));
    }

    /// Whether the person said already, by a line they typed or by a yes
    /// that is kept, that the app may run with arguments. What it changes by
    /// them nobody knows, so the yes counts for nothing while each change is
    /// asked about.
    fn needs_no_card(&self, asking: &Asking, waits: &Waits) -> bool {
        let Reach::Arguments { .. } = waits.reach else { return false };
        matches!(asking.named.identity, Identity::Typed { .. })
            || asking.fresh
                && !self.state.grants.asks_each()
                && self.kept.0.contains(&(asking.client, waits.app.clone()))
    }

    fn card_of(&self, asking: &Asking, waits: &Waits) -> Asks {
        let Waits { app, reach, folder, program, args, .. } = waits.clone();
        let name = self.name_of(&app);
        let reach = match reach {
            Reach::Arguments { .. } => Reach::Arguments { once: asking.fresh },
            reach => reach,
        };
        Asks::Data(Data { app: consent::App { id: app.id, name }, reach, program, args, folder })
    }

    /// What a card calls `app`.
    fn name_of(&self, app: &AppKey) -> String {
        crate::call::name(self.state.catalog.name(app).unwrap_or(&app.id))
    }

    /// Whether `card` was one of these, and if so what its answer does.
    pub(super) fn data_answered(&mut self, card: CardNumber, answer: Answer, now: Now) -> bool {
        let is = |one: &Asking| matches!(one.at, At::Card(out, _) if out == card);
        let Some(&conn) = self.asking_that(is).first() else { return false };
        let Some(asking) = self.takes_asking(conn) else { return false };
        let At::Card(_, waits) = &asking.at else { return false };
        let waits = waits.clone();
        // This card has one yes, and one it did not offer is none.
        let other = matches!(answer, Answer::Relaxed | Answer::Always);
        let answer = if other { Answer::Refused } else { answer };
        if let Some(told) = self.state.grants.counted(&asking.named, answer, now) {
            let answer = (Some(answer.into()), told.to_string());
            self.refuses_data(conn, &asking, &waits, (answer.0, &answer.1), now);
        } else {
            let arguments = matches!(waits.reach, Reach::Arguments { .. });
            if arguments && asking.fresh && self.kept.0.len() < KEPT_MOST {
                self.kept.0.insert((asking.client, waits.app.clone()));
            }
            self.lets_data(conn, asking, &waits, Some(answer.into()), now);
        }
        self.next_data(now);
        true
    }

    /// Decides anew on those that waited for a card to be answered.
    fn next_data(&mut self, now: Now) {
        for conn in self.asking_that(|one| matches!(one.at, At::Behind(_))) {
            let Some(mut asking) = self.takes_asking(conn) else { continue };
            if let At::Behind(waits) = std::mem::replace(&mut asking.at, At::Asked) {
                self.decides_data(conn, asking, waits, now);
            }
        }
    }

    /// Tells bundled that the run of `asking` may go on, once that is
    /// written down.
    fn lets_data(
        &mut self,
        conn: Conn,
        mut asking: Box<Asking>,
        waits: &Waits,
        answer: Option<Answered>,
        now: Now,
    ) {
        if !self.state.log.takes(now) {
            return self.refuses_data(conn, &asking, waits, (answer, NOT_LOGGED), now);
        }
        self.notes_data(&asking, waits, answer, End::Done { undo: None }, now);
        self.state.does.push(Does::Allow { run: asking.run });
        asking.at = At::Allowed;
        self.stage(conn, Stage::Data(asking));
    }

    /// bundled has the run go on that the person allowed, or says why not.
    pub(super) fn data_allowed(&mut self, run: u64, goes: &Result<(), String>) {
        for conn in self.asking_that(|one| one.run == run && matches!(one.at, At::Allowed)) {
            match goes {
                Ok(()) => self.ends_with(conn, crate::manage::line(&Reply::End)),
                Err(why) => self.fails(conn, why),
            }
        }
    }

    fn refuses_data(
        &mut self,
        conn: Conn,
        asking: &Asking,
        waits: &Waits,
        (answer, why): (Option<Answered>, &str),
        now: Now,
    ) {
        self.notes_data(asking, waits, answer, End::Not { why: why.into() }, now);
        self.fails(conn, why);
    }

    /// Whoever asked on `asking`'s connection is gone.
    pub(super) fn data_left(&mut self, asking: &Asking, now: Now) {
        self.withdraws_data(asking, Canceler::Client, now);
        self.next_data(now);
    }

    /// The person stopped every client: each hears `why`, but one that was
    /// allowed, which is bundled's to go on with.
    pub(super) fn stops_data(&mut self, why: &str, now: Now) {
        for conn in self.asking_that(|one| !matches!(one.at, At::Allowed)) {
            if let Some(asking) = self.takes_asking(conn) {
                self.withdraws_data(&asking, Canceler::Stop, now);
                self.fails(conn, why);
            }
        }
    }

    /// Takes the card of `asking` back, which `by` ended.
    fn withdraws_data(&mut self, asking: &Asking, by: Canceler, now: Now) {
        let At::Card(card, waits) = &asking.at else { return };
        self.state.does.push(Does::Withdraw { card: *card });
        let end = End::Canceled { by, why: None };
        self.notes_data(asking, waits, None, end, now);
    }

    /// The process `process` ended, and with it every yes it had.
    pub(super) fn data_ended(&mut self, process: u64, now: Now) {
        self.kept.0.retain(|(client, _)| *client != process);
        // One that was allowed is bundled's to go on with.
        let of = |one: &Asking| one.client == process && !matches!(one.at, At::Allowed);
        for conn in self.asking_that(of) {
            if let Some(asking) = self.takes_asking(conn) {
                self.withdraws_data(&asking, Canceler::Client, now);
                self.fails(conn, "the program that asked has ended");
            }
        }
        self.next_data(now);
    }

    fn notes_data(
        &mut self,
        asking: &Asking,
        waits: &Waits,
        answer: Option<Answered>,
        end: End,
        now: Now,
    ) {
        let by = self.state.by(&asking.named);
        let app = InApp { key: waits.app.clone(), name: self.name_of(&waits.app) };
        let command = match waits.args.as_str() {
            "" => waits.program.clone(),
            args => format!("{} {args}", waits.program),
        };
        let (reach, folder) = (waits.reach.clone(), waits.folder.clone());
        // Nobody answered, and nothing ran or it only read. What the person
        // stopped is their own doing, and had a card.
        let is_quiet = match end {
            End::Done { .. } => matches!(reach, Reach::Read | Reach::Snapshot(_)),
            End::Canceled { by: Canceler::Stop, .. } => false,
            _ => true,
        } && answer.is_none();
        let what = What::Data { reach, command, folder, answer, end };
        if is_quiet {
            return note_quiet(&mut self.state, by, Some(app), what, now);
        }
        note(&mut self.state, by, Some(app), what, now);
    }
}
