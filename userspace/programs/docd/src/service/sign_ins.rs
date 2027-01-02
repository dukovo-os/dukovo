// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sign-ins with another party's account, for apps (ADR 1406).
//!
//! As with a chooser there are two requests: one of the app, and one of the
//! window that the desktop starts for it. The window alone says that the
//! person came back to the app, and at which address, which is looked at here
//! once more: whatever goes wrong there, an app hears of nothing but its own
//! callback.

use std::collections::BTreeMap;
use std::time::Duration;

use file_work::apps::{self, Refused};
use file_work::ask::{Answer, Refusal};
use file_work::sign_in::{SignIn, Signing};

use super::Service;
use super::apps::{Asker, Not, STARTS_WITHIN, WINDOW_MAX};
use crate::desk::Open;
use crate::tasks::Task;
use crate::who::Who;

/// One sign-in.
#[derive(Debug)]
struct Begun {
    /// The request of the app, which waits for it.
    asker: Asker,
    sign_in: SignIn,
    /// The request of the window that shows it, once it is there.
    window: Option<Asker>,
    /// Until when the window has to be there.
    until: Duration,
}

impl Begun {
    fn is_late(&self, tick: Duration) -> bool {
        self.window.is_none() && self.until <= tick
    }
}

/// The sign-ins that are begun, by number.
#[derive(Debug, Default)]
pub(super) struct SignIns(BTreeMap<u64, Begun>);

impl SignIns {
    /// When time matters next.
    pub(super) fn next_tick(&self) -> Option<Duration> {
        self.0.values().filter(|begun| begun.window.is_none()).map(|begun| begun.until).min()
    }

    fn numbers(&self, is: impl Fn(&Begun) -> bool) -> Vec<u64> {
        self.0.iter().filter(|(_, begun)| is(begun)).map(|(number, _)| *number).collect()
    }
}

impl Service {
    /// Has it looked up whether the scheme that a sign-in comes back by is
    /// the app's.
    pub(super) fn sign_in(&mut self, asker: Asker, who: &Who, sign_in: SignIn) -> Result<(), Not> {
        let scheme = sign_in.scheme().filter(|_| sign_in.window.len() <= WINDOW_MAX);
        let scheme = scheme.ok_or(Refusal::Words)?;
        self.may_begin(asker, who)?;
        self.task(asker, Task::SignIn { sign_in, scheme })
    }

    /// Whether an app signs in with nobody else: a person has one window
    /// before them that asks for a password, and knows whose it is.
    fn may_begin(&self, asker: Asker, who: &Who) -> Result<(), Not> {
        let key = |who: &Who| who.app().map(|app| app.key.clone());
        let its = key(who);
        let is_its = |begun: &Begun| {
            let conn = begun.asker.0;
            let theirs = || self.desks.get(&conn).and_then(|desk| key(&desk.who));
            conn == asker.0 || its.is_some() && theirs() == its
        };
        if self.apps.sign_ins.0.values().any(is_its) {
            return Err(Refused::Busy.into());
        }
        Ok(())
    }

    /// Has the desktop start the window of a sign-in that can begin.
    pub(super) fn begin_sign_in(&mut self, asker: Asker, sign_in: SignIn) {
        // The request that waited for a thread now waits for the person.
        if self.close(asker.0, asker.1).is_none() {
            return;
        }
        if let Err(why) = self.start_sign_in(asker, sign_in) {
            let refused = match why {
                Not::Refused(why) => why,
                Not::Sense(_) => Refused::TooMany,
            };
            self.tell_app(asker, apps::Answer::Refused(refused));
        }
    }

    fn start_sign_in(&mut self, asker: Asker, sign_in: SignIn) -> Result<(), Not> {
        let who = self.desks.get(&asker.0).map(|desk| desk.who.clone());
        // It may have asked twice while the first was looked up.
        self.may_begin(asker, &who.ok_or(Refused::Unknown)?)?;
        let Some(&desktop) = self.apps.desktops.last() else {
            return Err(Refused::NoDesktop.into());
        };
        self.apps.last += 1;
        let number = self.apps.last;
        self.open(asker.0, asker.1, Open::SignIn(number))?;
        let until = self.now.tick + STARTS_WITHIN;
        self.apps.sign_ins.0.insert(number, Begun { asker, sign_in, window: None, until });
        self.tell_app(desktop, apps::Answer::SignIn(number));
        Ok(())
    }

    /// Takes that the window of a sign-in is there.
    pub(super) fn signing(&mut self, asker: Asker, number: u64) -> Result<(), Not> {
        let begun = self.apps.sign_ins.0.get(&number);
        let Some(begun) = begun.filter(|begun| begun.window.is_none()) else {
            // The app waits no more, so there is nothing to show.
            self.tell_app(asker, apps::Answer::Ok);
            return Ok(());
        };
        let app = self.desks.get(&begun.asker.0).and_then(|desk| desk.who.app());
        let app = app.map(|app| app.key.id.clone());
        let signing = Signing { sign_in: begun.sign_in.clone(), app };
        self.open(asker.0, asker.1, Open::Signing(number))?;
        if let Some(begun) = self.apps.sign_ins.0.get_mut(&number) {
            begun.window = Some(asker);
        }
        self.tell_app(asker, apps::Answer::Signing(Box::new(signing)));
        Ok(())
    }

    /// Tells the app that the person came back to it at `address`.
    pub(super) fn signed_in(
        &mut self,
        asker: Asker,
        number: u64,
        address: String,
    ) -> Result<(), Not> {
        let is_its = |begun: &&Begun| begun.window.is_some_and(|window| window.0 == asker.0);
        let begun = self.apps.sign_ins.0.get(&number).filter(is_its).ok_or(Refused::NotYours)?;
        if !begun.sign_in.is_back_at(&address) {
            return Err(Refusal::Words.into());
        }
        self.end_sign_in(number, apps::Answer::SignedIn(Some(address)));
        self.tell_app(asker, apps::Answer::Ok);
        Ok(())
    }

    /// Ends a sign-in: its window closes, and the app is told `answer`.
    fn end_sign_in(&mut self, number: u64, answer: apps::Answer) {
        if let Some(begun) = self.apps.sign_ins.0.remove(&number) {
            self.answer_last(begun.window, Answer::App(apps::Answer::Ok));
            self.answer_last(Some(begun.asker), Answer::App(answer));
        }
    }

    /// Ends those whose window the desktop did not start.
    pub(super) fn settle_sign_ins(&mut self, tick: Duration) {
        for number in self.apps.sign_ins.numbers(|begun| begun.is_late(tick)) {
            self.end_sign_in(number, apps::Answer::Refused(Refused::NoDesktop));
        }
    }

    /// Ends those of which one of the two sides is among the requests that
    /// `is` says, which are closed; the other side hears of it.
    pub(super) fn sign_ins_closed(&mut self, is: impl Fn(Asker) -> bool) {
        let over = |begun: &Begun| is(begun.asker) || begun.window.is_some_and(&is);
        for number in self.apps.sign_ins.numbers(over) {
            let Some(begun) = self.apps.sign_ins.0.remove(&number) else { continue };
            let window = begun.window.filter(|window| !is(*window));
            self.answer_last(window, Answer::App(apps::Answer::Ok));
            let app = Some(begun.asker).filter(|asker| !is(*asker));
            self.answer_last(app, Answer::App(apps::Answer::SignedIn(None)));
        }
    }
}
