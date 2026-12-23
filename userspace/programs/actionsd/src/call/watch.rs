// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Subscriptions: a client is told that a query's answer may have changed,
//! never how, and at most once a second, so that it does not learn when the
//! person types.
//!
//! The yes to one that reads the person's content holds until the session
//! locks, and for eight hours. After that the next change asks again, and
//! not the time itself, which would show a card to somebody who does
//! nothing.
//!
//! A subscription outlives its app: the person ends an app and starts it
//! again, and an update does. It waits then, and no app is started for it.
//! The app gets it back after its next hello, and the client hears that
//! something may have changed.

use std::collections::BTreeSet;
use std::time::Duration;

use dukui_actions_protocol::{ToApp, Watched};
use manifest::bundle::actions::{ActionOwner, Risk};

use super::decide::Judges;
use super::{Calls, Kind, Number, Open, Stage};
use crate::catalog::Catalog;
use crate::grants::Before;
use crate::now::Now;
use crate::state::{Came, State};
use crate::told::Told;
use crate::who::AppKey;

/// How far apart a client hears of two changes.
const CHANGES_APART: Duration = Duration::from_secs(1);

/// How long a yes to a subscription holds.
const HOLDS_FOR: Duration = Duration::from_hours(8);

/// How often a change that waits to be asked about looks whether the
/// person came back to the session.
const LOOKS_EVERY: Duration = Duration::from_secs(5);

/// How many subscriptions one app has, and how many bytes the arguments of
/// one: the app is told of all of them in one message, which holds this
/// many with room to spare.
const WATCHED_MOST: usize = 256;
const ARGUMENTS_MOST: usize = 4096;

/// A subscription that stands.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stands {
    /// Until when the yes to it holds; for good if it needs none.
    holds: Option<Duration>,
    /// When its client heard of a change last.
    told: Option<Duration>,
    /// Whether there is one it did not hear of.
    changed: bool,
}

impl Calls {
    /// Why the subscription `open` cannot stand: known before the person is
    /// asked about it.
    pub(super) fn cannot_watch(&self, open: &Open) -> Option<Told> {
        let Kind::Watch { address, .. } = &open.kind else { return None };
        if open.bytes.saturating_sub(address.len()) > ARGUMENTS_MOST {
            let why = "The arguments are too long for a subscription.".to_owned();
            return Some(Told::Arguments(why));
        }
        let peer = self.apps.get(open.app.as_ref()?)?;
        (peer.watched.len() >= WATCHED_MOST).then_some(Told::TooManyCalls)
    }

    /// The subscription `number` stands from here on. One that stood before
    /// goes on, and its client hears of the change that had it asked about.
    pub(super) fn stand(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let holds = open.is_personal(&state.catalog).then(|| now.tick + HOLDS_FOR);
        let stood = open.stood;
        let Some(app) = open.app.clone().filter(|app| self.is_up(app)) else {
            return self.tell(state, number, Told::NotNow, now);
        };
        self.watch(&app, number);
        self.enter(number, Stage::Stands(Stands { holds, told: None, changed: false }), None);
        self.note_stands(state, number, now);
        if stood {
            return self.tell_change(state, number, now);
        }
        let Some(open) = self.open.get_mut(&number) else { return };
        open.stood = true;
        if let Some(asker) = open.asker {
            self.came.push_back((asker, Came::Watching));
        }
    }

    /// Gives `app` the subscription `number`.
    fn watch(&mut self, app: &AppKey, number: Number) {
        let Some(peer) = self.apps.get_mut(app) else { return };
        // It comes again after four billion subscriptions to one app, and
        // none of them stands that long.
        peer.last_watched = peer.last_watched.wrapping_add(1);
        peer.watched.insert(peer.last_watched, number);
        peer.tells_watched = true;
    }

    /// The subscription `number`, which stood, waits for its app to come
    /// again. One that was being asked about is asked about then, and one
    /// to a document the app had open ends with it.
    pub(super) fn stand_by(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        if self.is_closed(&state.catalog, open) {
            return self.tell(state, number, Told::AppStopped, now);
        }
        if !matches!(open.stage, Stage::Stands(_)) {
            self.drop_out(state, number);
            let stands = Stands { holds: Some(Duration::ZERO), told: None, changed: true };
            self.enter(number, Stage::Stands(stands), None);
        }
    }

    /// Gives `app`, which said hello, the subscriptions that outlived it,
    /// before any call that waits for it. What they are to may have changed
    /// meanwhile, which their clients hear.
    pub(super) fn watch_again(&mut self, state: &mut State, app: &AppKey, now: Now) {
        for number in self.all_of(app) {
            let Some(open) = self.open.get(&number) else { continue };
            if !matches!(open.stage, Stage::Stands(_)) {
                continue;
            }
            if let Some(told) = self.cannot_watch(open) {
                self.tell(state, number, told, now);
                continue;
            }
            // An update may have made what it reads the person's own.
            let is_personal = open.is_personal(&state.catalog);
            if let Some(Open { stage: Stage::Stands(stands), .. }) = self.open.get_mut(&number)
                && is_personal
            {
                stands.holds.get_or_insert(Duration::ZERO);
            }
            self.change_came(state, number, now);
            let open = self.open.get(&number);
            if open.is_some_and(|open| matches!(open.stage, Stage::Stands(_))) {
                self.watch(app, number);
            }
        }
        self.tell_watched(state);
    }

    /// The app has no more to say on the subscription `number`.
    pub(super) fn stop_watching(&mut self, app: &AppKey, number: Number) {
        if let Some(peer) = self.apps.get_mut(app) {
            let before = peer.watched.len();
            peer.watched.retain(|_, of| *of != number);
            peer.tells_watched |= peer.watched.len() != before;
        }
    }

    /// Tells each app which queries clients are told the changes of, if
    /// they are others than it was told last. An app with no room for them
    /// is told once it has, however often they change until then.
    pub(super) fn tell_watched(&mut self, state: &mut State) {
        let mut told = Vec::new();
        for (app, peer) in &mut self.apps {
            if !peer.tells_watched {
                continue;
            }
            let bytes = peer.watched.values().filter_map(|of| Some(self.open.get(of)?.bytes)).sum();
            if !peer.has_room(bytes) {
                continue;
            }
            peer.holds(bytes);
            peer.tells_watched = false;
            let queries = peer.watched.iter().filter_map(|(number, of)| {
                let Kind::Watch { order, .. } = &self.open.get(of)?.kind else { return None };
                let (query, arguments) = (order.action.0.clone(), order.arguments.clone());
                Some(Watched { number: *number, query, arguments })
            });
            told.push((app.clone(), queries.collect()));
        }
        for (app, queries) in told {
            self.say(state, &app, ToApp::Watch { queries });
        }
    }

    /// The answers of `queries` may be others.
    pub(super) fn changed(&mut self, state: &mut State, app: &AppKey, queries: &[u32], now: Now) {
        let Some(peer) = self.apps.get(app) else { return };
        let queries: BTreeSet<&u32> = queries.iter().collect();
        let changed: Vec<Number> =
            queries.into_iter().filter_map(|query| peer.watched.get(query)).copied().collect();
        for number in changed {
            self.change_came(state, number, now);
        }
    }

    fn change_came(&mut self, state: &mut State, number: Number, now: Now) {
        let app = self.open.get(&number).and_then(|open| open.app.as_ref());
        let is_up = app.is_some_and(|app| self.is_up(app));
        let Some(open) = self.open.get_mut(&number) else { return };
        let Stage::Stands(stands) = &mut open.stage else { return };
        if stands.holds.is_none_or(|until| now.tick < until) {
            return self.tell_change(state, number, now);
        }
        // Its yes is over, so whether the client hears of this is asked
        // again, once the app is there to say what it is about, and somebody
        // to answer.
        if !is_up {
            stands.changed = true;
            return;
        }
        if state.locked {
            stands.changed = true;
            return self.wait_until(number, Some(now.tick + LOOKS_EVERY));
        }
        self.look_again(state, number);
    }

    fn tell_change(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let Stage::Stands(stands) = &mut open.stage else { return };
        if let Some(next) = stands.told.map(|told| told + CHANGES_APART)
            && now.tick < next
        {
            stands.changed = true;
            return self.wait_until(number, Some(next));
        }
        (stands.told, stands.changed) = (Some(now.tick), false);
        let asker = open.asker;
        // A client that calls nothing would else never have the account's
        // rule looked at.
        if self.before(state, number, Judges::App, now) == Before::Rule {
            self.ask_for_rule(state, now);
        }
        self.wait_until(number, None);
        self.read(state, number, now);
        self.note_change(state, number, now);
        if let Some(asker) = asker {
            self.came.push_back((asker, Came::Changed));
        }
    }

    /// A change of the subscription `number` waited for its moment.
    pub(super) fn watch_late(&mut self, state: &mut State, number: Number, now: Now) {
        let open = self.open.get(&number);
        if open
            .is_some_and(|open| matches!(open.stage, Stage::Stands(Stands { changed: true, .. })))
        {
            self.change_came(state, number, now);
        }
    }

    /// Has every yes to a subscription end, as the session is locked.
    pub(super) fn lapse_all(&mut self) {
        for open in self.open.values_mut() {
            if let Stage::Stands(Stands { holds: Some(until), .. }) = &mut open.stage {
                *until = Duration::ZERO;
            }
        }
    }

    /// Has the subscriptions of the clients that may use apps no more, as
    /// the account's managers rule, be asked about at their next change,
    /// those too that needed no yes.
    pub(super) fn lapse_ruled_out(&mut self, state: &mut State, now: Now) {
        let stands = |open: &Open| matches!(open.stage, Stage::Stands(_));
        let standing = self.open.iter().filter(|(_, open)| stands(open));
        for number in standing.map(|(number, _)| *number).collect::<Vec<_>>() {
            if self.before(state, number, Judges::App, now) != Before::Go
                && let Some(Open { stage: Stage::Stands(stands), .. }) = self.open.get_mut(&number)
            {
                stands.holds = Some(Duration::ZERO);
            }
        }
    }

    /// Ends the subscriptions to documents of `app` that are closed.
    pub(super) fn end_closed(&mut self, state: &mut State, app: &AppKey, now: Now) {
        for number in self.all_of(app) {
            let Some(open) = self.open.get(&number) else { continue };
            if matches!(open.stage, Stage::Stands(_)) && self.is_closed(&state.catalog, open) {
                self.tell(state, number, Told::NoWindow, now);
            }
        }
    }
}

impl Open {
    /// Whether it reads what is the person's own, which each yes is for a
    /// while.
    pub(super) fn is_personal(&self, catalog: &Catalog) -> bool {
        self.action(catalog).is_none_or(|(app, action)| {
            app.risk(action) != Risk::Read || action.owner == ActionOwner::Document
        })
    }
}
