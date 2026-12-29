// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person asks for with `actions` themself: what they decided, to
//! take some of it back, the log, and whether clients of other login
//! sessions may ask.
//!
//! All of it needs the person typing: a client that could read the log
//! would read what other clients did, and one that could clear a kept no
//! would ask again. Only a grant is taken back for any program, which makes
//! less, and the program hears nothing by it: neither whether there was
//! one, nor which clients and apps there are.
//!
//! A terminal that was started with `actions` as its command shows the log,
//! which is what the desktop starts one for. It takes nothing else as the
//! person's: a launcher and a startup app start such a terminal too, and any
//! program of the person's can write both.
//!
//! What Settings asks for its page about clients is [`page`](super::page)'s.

use actions::manage::{Reply, Request, TYPE_IT};
use consent::Card;
use window_protocols::consent::Answer;

use super::{Broker, Connected, Stage, note};
use crate::catalog::Catalog;
use crate::grants::Listed;
use crate::log::{By, Canceler, Filter, Record, What};
use crate::manage;
use crate::now::Now;
use crate::state::{CardNumber, Client, ClientNumber, Conn, Does};
use crate::who::{Identity, Named};

/// What a program hears that takes something back, whatever there was.
const TAKEN_BACK: &str = "What this client may do there, if anything, is taken back. A refusal \
                          stays: to take that back too, type this at the prompt of a terminal \
                          window yourself.";

/// What is told of a record of the log, if anything.
pub(super) type Tells = fn(&Record, &Catalog) -> Option<Reply>;

/// The whole record, as `actions log` prints it.
pub(super) fn whole(record: &Record, _: &Catalog) -> Option<Reply> {
    Some(manage::record(record))
}

/// What the person hears who types what Settings alone asks.
const OF_SETTINGS: &str = "Settings asks this for its page about AI assistants. `actions` says \
                           what clients may do, and `actions remove` takes it back.";

impl Broker {
    /// Carries out the one request of a connection.
    pub(super) fn managed(&mut self, conn: Conn, named: &Named, line: &[u8], now: Now) {
        let request = match serde_json::from_slice(line) {
            Ok(request) => request,
            Err(error) => return self.fails(conn, &format!("the request does not read: {error}")),
        };
        let shell = match named.identity {
            Identity::Typed { shell } => Some(shell),
            _ => None,
        };
        let types = shell.is_some_and(|shell| !self.terminals.contains(&shell));
        match request {
            Request::Remove { client, app } if !types => {
                let found = manage::grants_of(&self.state.grants, &client, app.as_deref());
                let by = self.state.by(named);
                self.takes_back(&found, (&by, Canceler::Program), now);
                self.replies(conn, &[Reply::Done { said: TAKEN_BACK.into() }]);
            }
            Request::Remove { client, app } => {
                match manage::matching(&self.state.grants, &client, app.as_deref()) {
                    Ok(found) => {
                        let said = self.takes_back(&found, (&By::Person, Canceler::Person), now);
                        self.took_back(conn, said);
                    }
                    Err(why) => self.fails(conn, &why),
                }
            }
            // Stopping only makes less possible, so any program may.
            Request::Stop { on } if types || on == Some(true) => {
                let by = if types { By::Person } else { self.state.by(named) };
                self.stop_managed(conn, on, &by, now);
            }
            Request::Log { since, app, client } if shell.is_some() => {
                self.logs(conn, Filter { since, app, client, key: None }, whole);
            }
            _ if !types => self.fails(conn, TYPE_IT),
            Request::Stop { .. } | Request::Log { .. } => self.fails(conn, TYPE_IT),
            Request::Page | Request::Did { .. } | Request::Act { .. } => {
                self.fails(conn, OF_SETTINGS);
            }
            Request::List => self.lists(conn),
            Request::Remote { on: None } => {
                self.replies(conn, &[Reply::Remote { on: self.state.grants.remotes_allowed() }]);
            }
            Request::Remote { on: Some(false) } => self.ends_remotes(conn, now),
            Request::Remote { on: Some(true) } if self.state.grants.remotes_allowed() => {
                self.replies(conn, &[Reply::Remote { on: true }]);
            }
            Request::Remote { on: Some(true) } => {
                let card = self.state.new_card();
                let prefixes = self.state.prefixes(named);
                let client = self.state.clients.number(named.clone(), prefixes);
                // The shell is a client from here on, until it ends.
                if let Some(process) = named.identity.ends_with() {
                    self.state.does.push(Does::Watch { process });
                }
                let shows = Card {
                    client: named.shown.clone(),
                    name: named.name.clone(),
                    asks: consent::Asks::Remotes,
                };
                self.stage(conn, Stage::Remotes(card));
                self.state.does.push(Does::Card {
                    card,
                    client,
                    follows: false,
                    shows: Box::new(shows),
                });
            }
        }
    }

    /// Answers with what each client may do.
    pub(super) fn lists(&mut self, conn: Conn) {
        let mut list = manage::list(&self.state.grants, &self.state.catalog);
        list.extend(self.not_kept.iter().map(|what| Reply::NotKept { what: what.clone() }));
        self.replies(conn, &list);
    }

    /// Answers with what `tells` makes of the records that `filter` lets
    /// through.
    pub(super) fn logs(&mut self, conn: Conn, filter: Filter, tells: Tells) {
        self.settles_log();
        match self.state.log.read(filter) {
            Ok(reading) => self.stage(conn, Stage::Reads(reading, true, tells)),
            Err(error) => self.fails(conn, &format!("the log cannot be read: {error}")),
        }
    }

    pub(super) fn stage(&mut self, conn: Conn, stage: Stage) {
        if let Some(connected) = self.conns.get_mut(&conn) {
            connected.stage = stage;
        }
    }

    /// Writes the last of the replies, and ends the connection.
    pub(super) fn replies(&mut self, conn: Conn, replies: &[Reply]) {
        for reply in replies {
            self.state.does.push(Does::Write { conn, line: manage::line(reply) });
        }
        self.ends_with(conn, manage::line(&Reply::End));
    }

    pub(super) fn fails(&mut self, conn: Conn, why: &str) {
        self.ends_with(conn, manage::line(&Reply::Error { why: why.into() }));
    }

    /// Everything written to `conn` is out. One that reads the log gets the
    /// next part of it at the next tick, so that a log of any length waits
    /// in its files and not in memory.
    pub(super) fn written(&mut self, conn: Conn) {
        match self.conns.get_mut(&conn).map(|one| &mut one.stage) {
            Some(Stage::Reads(_, is_due, _)) => *is_due = true,
            Some(Stage::Follows(follows)) => follows.written(),
            _ => {}
        }
    }

    /// Reads one part of the log for each that is to get the next. A part
    /// may hold no record of those asked for, and the next is then due at
    /// once: the others are served in between, however long the log is.
    pub(super) fn read_on(&mut self) {
        let due = |(conn, one): (&Conn, &Connected)| {
            matches!(one.stage, Stage::Reads(_, true, _)).then_some(*conn)
        };
        for conn in self.conns.iter().filter_map(due).collect::<Vec<_>>() {
            let stage = self.conns.get_mut(&conn).map(|one| &mut one.stage);
            let Some(Stage::Reads(reading, is_due, tells)) = stage else { continue };
            match reading.more() {
                Ok(Some(records)) => {
                    *is_due = records.is_empty();
                    let tells =
                        records.iter().filter_map(|record| tells(record, &self.state.catalog));
                    let lines = tells.map(|reply| manage::line(&reply));
                    self.state.does.extend(lines.map(|line| Does::Write { conn, line }));
                }
                Ok(None) => self.replies(conn, &[]),
                Err(error) => self.fails(conn, &format!("the log cannot be read: {error}")),
            }
        }
    }

    /// Takes back what was `found`, for whom the log names, and returns what
    /// that did.
    pub(super) fn takes_back(
        &mut self,
        found: &[Listed],
        (by, cancels): (&By, Canceler),
        now: Now,
    ) -> Vec<String> {
        let mut said = Vec::new();
        for listed in found {
            if !self.state.grants.take_back(&listed.which) {
                continue;
            }
            if let Some((client, app)) = manage::lost(&listed.which)
                && let Some(client) = self.state.clients.of(client)
            {
                self.calls.taken_back(&mut self.state, client, app, cancels, now);
            }
            // A program that could end its marks would have an app send with
            // no card what it changed there.
            if *by == By::Person
                && let Some((client, app)) = manage::lost(&listed.which)
            {
                self.calls.end_marks(&mut self.state, client, app);
            }
            let what = manage::said(listed);
            note(&mut self.state, by.clone(), None, What::TakenBack { what: what.clone() }, now);
            said.push(what);
        }
        said
    }

    /// Answers the person who typed that something goes with what was taken
    /// back, `said`, and with an error where it is not on the disk.
    fn took_back(&mut self, conn: Conn, said: Vec<String>) {
        let kept = self.keeps_taken(said.iter().cloned());
        let done = said.into_iter().map(|said| manage::line(&Reply::Done { said }));
        self.state.does.extend(done.map(|line| Does::Write { conn, line }));
        match kept {
            Ok(()) => self.replies(conn, &[]),
            Err(why) => self.fails(conn, &why),
        }
    }

    /// Clients of other login sessions may ask no more, and those there are
    /// end.
    fn ends_remotes(&mut self, conn: Conn, now: Now) {
        self.state.grants.allow_remotes(false);
        let far =
            |(number, client): (ClientNumber, &Client)| (!client.named.local).then_some(number);
        let far: Vec<ClientNumber> = self.state.clients.iter().filter_map(far).collect();
        for client in far {
            self.drop_client(client, Canceler::Person, now);
        }
        let what = "programs outside the desktop session".to_owned();
        let kept = self.keeps_taken([what.clone()]);
        note(&mut self.state, By::Person, None, What::TakenBack { what }, now);
        match kept {
            Ok(()) => self.replies(conn, &[Reply::Remote { on: false }]),
            Err(why) => self.fails(conn, &why),
        }
    }

    /// Whether `card` was the one about clients of other login sessions, and
    /// if so what its answer does.
    pub(super) fn remotes_answered(&mut self, card: CardNumber, answer: Answer, now: Now) -> bool {
        let waits = |stage: &Stage| matches!(stage, Stage::Remotes(waits) if *waits == card);
        let asked = self.conns.iter().find(|(_, connected)| waits(&connected.stage));
        let Some(conn) = asked.map(|(conn, _)| *conn) else { return false };
        // This card has one yes.
        if answer == Answer::Allowed {
            self.state.grants.allow_remotes(true);
            self.replies(conn, &[Reply::Remote { on: true }]);
        } else {
            self.fails(conn, "You did not allow it on the card.");
        }
        let asked = "whether programs outside the desktop session may ask".into();
        let what = What::Card { asked, answer: answer.into() };
        note(&mut self.state, By::Person, None, what, now);
        true
    }
}
