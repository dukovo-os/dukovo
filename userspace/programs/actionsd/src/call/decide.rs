// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an open one needs next. Nothing else decides that a call goes on.

use dukui_actions_protocol::{CALLS_MOST, Document};
use manifest::bundle::actions::{Action, ActionKind, ActionOwner, Risk};

use super::{
    Behind, Calls, Kind, Nature, Number, Open, RULED_WITHIN, Stage, WAITS_FOR, YES_LOOKED_EVERY,
    YESES_MOST, card,
};
use crate::carried::{Carries, Changes};
use crate::catalog::{App, Catalog, folded};
use crate::grants::{Asks, Before, Grants, Keeps, Needs, Request};
use crate::now::Now;
use crate::state::{Does, Happened, Order, State};
use crate::told::Told;
use crate::who::Identity;

/// How many cards are out at once. The window server takes 64, and some of
/// those are the service's own, which no client or app asked for.
const ASKING_MOST: usize = 48;

/// How many calls of one client's one app has at once, so that others have
/// room there too.
const CALLS_OF_ONE: usize = 64;

/// The argument that names a document.
const DOCUMENT: &str = "document";

/// How much of what is asked the grants are to judge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Judges {
    /// Whether the client may use the app at all. That counts no call, and
    /// asks for no card but a first one.
    App,
    /// All of it.
    Call,
}

/// Asks the grants `asks` about what `open` wants, of whose app a command
/// may have changed any item if it is `in_doubt`. Nothing if the app does
/// not offer that to clients now.
fn with_request<R>(
    state: &mut State,
    (number, open): (Number, &Open),
    (judges, in_doubt): (Judges, bool),
    now: Now,
    asks: impl FnOnce(&mut Grants, &Request<'_>) -> R,
) -> Option<R> {
    let State { catalog, grants, carried, log, in_conversation, .. } = state;
    let who = &*open.who;
    let own = match &who.identity {
        Identity::App(key) => catalog.app(key),
        _ => None,
    };
    if let Kind::Access { words } = &open.kind {
        let (folded, matches) = (folded(words), catalog.matching(words));
        let access = Asks::Access { words, folded: &folded, matches: &matches };
        return Some(asks(grants, &Request { who, own, asks: access, number }));
    }
    let (app, action) = open.action(catalog)?;
    let named = (app.key.id.clone(), action.id.0.clone());
    let holds_briefly = in_conversation.contains(&named);
    let mut keeps = if holds_briefly {
        Keeps::InConversation { conversation: open.asker.map(|asker| asker.conn) }
    } else {
        Keeps::Once
    };
    let plain;
    let strict = open.as_strict(action);
    let action = strict.as_ref().unwrap_or(action);
    let (action, carries) = match &open.kind {
        _ if judges == Judges::App => {
            plain = only_reads(action);
            (&plain, Carries::default())
        }
        Kind::Complete { argument, typed, .. } => {
            let carries = Carries { data: !typed.is_empty(), notes: Vec::new() };
            // What the argument may be is what this query answers, so
            // naming it needs what a call of the query does.
            let choices = action.choices.get(argument).and_then(|id| app.action(&id.0));
            plain = choices.cloned().unwrap_or_else(|| only_reads(action));
            (&plain, carries)
        }
        // What a chain hands on is not said, and may be anything.
        Kind::Work(_) => (action, Carries { data: true, notes: Vec::new() }),
        kind => {
            if let Kind::Watch { address, .. } = kind
                && !holds_briefly
            {
                keeps = Keeps::AsItChanges { resource: address };
            }
            let arguments = open.arguments()?;
            let changes = Changes { items: log.items(), in_doubt };
            (action, carried.of(&who.identity, app, action, arguments, changes, now))
        }
    };
    let call = Asks::Call { app, action, carries: &carries, keeps };
    Some(asks(grants, &Request { who, own, asks: call, number }))
}

/// `action` as one that does nothing but read, which every client that may
/// use the app may call with no card, unless the person refused that action
/// for good.
fn only_reads(action: &Action) -> Action {
    Action {
        kind: ActionKind::Query,
        owner: ActionOwner::Model,
        risk: Risk::Read,
        always_ask: false,
        local: false,
        uses: Vec::new(),
        ..action.clone()
    }
}

/// Has the grants keep an answer of the person's to a card of `open`'s,
/// which `asks` does.
pub(super) fn keeps_answer<R>(
    state: &mut State,
    (number, open): (Number, &Open),
    now: Now,
    asks: impl FnOnce(&mut Grants, &Request<'_>) -> R,
) -> Option<R> {
    let had = state.grants.granted(&open.who);
    // What the call carries was judged for the card.
    let kept = with_request(state, (number, open), (Judges::Call, false), now, asks);
    if state.grants.granted(&open.who) != had {
        state.happened.push(Happened::Apps(open.client));
    }
    kept
}

/// Whether a call of `action` changes something, or has the app send
/// something out: what may happen only while it can be logged.
pub(super) fn changes(app: &App, action: &Action) -> bool {
    action.kind == ActionKind::Command || changes_items(app, action)
}

/// Whether a call of `action` may change something the app keeps. A command
/// that only shows something does not.
fn changes_items(app: &App, action: &Action) -> bool {
    let risk = app.risk(action);
    risk.at_least(Risk::Change) == risk
}

impl Open {
    /// Whether it is a command that may have changed any item of its app:
    /// it runs, or ended, and the app has not said what it touched.
    pub(super) fn is_untold(&self, catalog: &Catalog) -> bool {
        self.untold.is_some() && self.may_change(catalog)
    }

    /// Whether its action may change something the app keeps. An update may
    /// have taken the action away while it ran, and then it may.
    pub(super) fn may_change(&self, catalog: &Catalog) -> bool {
        self.action(catalog).is_none_or(|(app, action)| {
            changes_items(app, self.as_strict(action).as_ref().unwrap_or(action))
        })
    }
}

impl Calls {
    /// Goes on with the open one `number`, if it waits for nothing that is
    /// still to come.
    pub(super) fn advance(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        match open.stage {
            Stage::New | Stage::Rule | Stage::App => {}
            // Most of those that are woken still wait for the same.
            Stage::Behind(Behind::Card) if !self.has_turn(open) => return,
            Stage::Behind(Behind::App | Behind::Room) if self.is_behind(open).is_some() => return,
            Stage::Behind(_) => {}
            _ => return,
        }
        if let Kind::Work(_) = open.kind {
            return self.advance_work(state, number, now);
        }
        if open.locked.is_some() {
            return self.show_locked(state, number, now);
        }
        let before = self.before(state, number, Judges::App, now);
        if before != Before::Go {
            return self.meet(state, number, before, now);
        }
        // From here on it is known that the client may use the app, so what
        // it is told may say how that is.
        let Some(open) = self.open.get(&number) else { return };
        let Some(app) = open.app.clone() else { return };
        if !self.is_up(&app) {
            return self.start(state, number, &app, now);
        }
        if let Some(why) = self.is_behind(open) {
            return self.wait_behind(state, number, why, now);
        }
        if let Some(told) = self.cannot(state, number, now) {
            return self.tell(state, number, told, now);
        }
        let before = self.before(state, number, Judges::Call, now);
        // The person said yes to its card before its app was there.
        let allowed = self.open.get(&number).is_some_and(|open| open.allowed);
        match before {
            Before::Go => self.go(state, number, now),
            Before::Card(Needs::Call(_)) if allowed => self.go(state, number, now),
            before => self.meet(state, number, before, now),
        }
    }

    /// What the grants say of the open one `number`.
    pub(super) fn before(
        &self,
        state: &mut State,
        number: Number,
        judges: Judges,
        now: Now,
    ) -> Before {
        let Some(open) = self.open.get(&number) else {
            return Before::Refuse(Told::NoSuchAction);
        };
        let judges = (judges, judges == Judges::Call && self.is_in_doubt(state, open, now));
        let had = state.grants.granted(&open.who).len();
        let asks = |grants: &mut Grants, request: &Request<'_>| grants.before(request, now);
        let judged = with_request(state, (number, open), judges, now, asks);
        // An app that is refused for good goes with the call that met it.
        if state.grants.granted(&open.who).len() < had {
            state.happened.push(Happened::Apps(open.client));
        }
        judged.unwrap_or(Before::Refuse(Told::NoSuchAction))
    }

    /// Whether a command may have changed any item of `open`'s app that did
    /// not say so: one that runs there still, or ended without that word.
    ///
    /// Only those of the same owner's clients count, the client's own among
    /// them, as it may have had any of these called. One of another's could
    /// keep a command running so that every call of all others asks the
    /// person.
    fn is_in_doubt(&self, state: &State, open: &Open, now: Now) -> bool {
        let Some(app) = &open.app else { return false };
        let owner = &open.who.owner;
        let calls = self.apps.get(app).into_iter().flat_map(|peer| peer.calls.values());
        let mut others = calls.filter_map(|number| self.open.get(number));
        others.any(|other| other.who.owner == *owner && other.is_untold(&state.catalog))
            || state.log.items().is_in_doubt(app, owner, now)
    }

    /// Does what `before` says is needed before the open one `number` goes.
    pub(super) fn meet(&mut self, state: &mut State, number: Number, before: Before, now: Now) {
        if let Before::Refuse(_) = before {
            self.look_for_yes(state, number, now);
        }
        match before {
            // Only a request for an app has this, and only a call the other.
            Before::Has(app) => self.has(state, number, app, now),
            Before::Go => self.go(state, number, now),
            Before::Rule => self.ask_rule(state, number, now),
            Before::Refuse(told) => self.tell(state, number, told, now),
            Before::Card(needs) => self.need_card(state, number, needs, now),
        }
    }

    fn need_card(&mut self, state: &mut State, number: Number, needs: Needs, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        if let Kind::Complete { .. } = open.kind {
            // Nobody is asked about a word that is half typed.
            return self.complete_nothing(state, number, now);
        }
        if !self.has_turn(open) {
            return self.wait_behind(state, number, Behind::Card, now);
        }
        match (&open.kind, needs) {
            (Kind::Prompt { .. }, Needs::Call(asked)) => {
                self.show_prompt(state, number, asked, now);
            }
            (_, Needs::Call(_)) => self.ask_words(state, number, now),
            (_, needs) => self.show_first(state, number, needs, now),
        }
    }

    /// Whether a card of `open`'s may go out: one of a client's is out at a
    /// time, and each is decided on what the person said to the one before.
    pub(super) fn has_turn(&self, open: &Open) -> bool {
        let turn = open.turn();
        self.asking.len() < ASKING_MOST && self.asking.values().all(|asking| asking.turn != turn)
    }

    pub(super) fn wait_behind(&mut self, state: &mut State, number: Number, why: Behind, now: Now) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let until = *open.patience.get_or_insert(now.tick + WAITS_FOR);
        if until <= now.tick {
            return self.waited_out(state, number, why, now);
        }
        self.enter(number, Stage::Behind(why), Some(until));
    }

    /// The open one `number` waited for others as long as one does.
    pub(super) fn waited_out(&mut self, state: &mut State, number: Number, why: Behind, now: Now) {
        let told = match why {
            Behind::Room => Told::NotNow,
            _ if state.locked => Told::Away,
            Behind::App | Behind::Card => Told::NotAnswered,
        };
        self.tell(state, number, told, now);
    }

    /// Whether a card for another call to the app of `open` is out, and
    /// `open` could change what that card says.
    pub(super) fn is_held(&self, open: &Open) -> bool {
        open.nature != Nature::Reads
            && open.app.is_some()
            && self.asking.values().any(|asking| asking.app == open.app)
    }

    /// Why the call `open` has to wait before its app hears of it, if it
    /// has to.
    fn is_behind(&self, open: &Open) -> Option<Behind> {
        if self.is_held(open) {
            return Some(Behind::App);
        }
        let app = open.app.as_ref()?;
        let calls = &self.apps.get(app)?.calls;
        let of_client = calls
            .values()
            .filter(|of| self.open.get(of).is_some_and(|other| other.client == open.client));
        let full = calls.len() >= CALLS_MOST
            || of_client.count() >= CALLS_OF_ONE
            || !self.apps.get(app)?.has_room(open.bytes);
        full.then_some(Behind::Room)
    }

    /// Why the call `number` cannot go to its app, which is there.
    fn cannot(&self, state: &mut State, number: Number, now: Now) -> Option<Told> {
        let open = self.open.get(&number)?;
        let peer = self.apps.get(open.app.as_ref()?)?;
        let (app, action) = open.action(&state.catalog)?;
        if let Kind::Call(Order { window: Some(window), .. }) = &open.kind
            && !peer.windows.iter().any(|one| one.number == *window)
        {
            return Some(Told::NoWindow);
        }
        if self.is_closed(&state.catalog, open) {
            return Some(Told::NoWindow);
        }
        if let Some(told) = self.cannot_watch(open) {
            return Some(told);
        }
        (changes(app, action) && !state.log.takes(now)).then_some(Told::NotNow)
    }

    /// Whether `open` is about a document that is not open in its app.
    pub(super) fn is_closed(&self, catalog: &Catalog, open: &Open) -> bool {
        let (Some((app, action)), Kind::Call(order) | Kind::Watch { order, .. }) =
            (open.action(catalog), &open.kind)
        else {
            return false;
        };
        let document = order.arguments.get(DOCUMENT);
        let is = |one: &Document| document.is_some_and(|id| *id == one.id);
        action.owner == ActionOwner::Document
            && !self.apps.get(&app.key).is_some_and(|peer| peer.documents.iter().any(is))
    }

    /// Asks whether a manager said yes to the client of the open one
    /// `number` since, if that is what the person asked for on its card. The
    /// call itself is refused still: a client hears nothing of managers.
    fn look_for_yes(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let Some(against) = state.grants.asked_manager(&open.who) else { return };
        let Some(client) = card::managers_name(&open.who) else { return };
        self.yeses.retain(|_, (_, until)| *until > now.tick);
        let is_asked = self.yeses.values().any(|(asked, _)| *asked == against);
        if is_asked || self.yeses.len() >= YESES_MOST {
            return;
        }
        let serial = state.new_serial();
        self.yeses.insert(serial, (against, now.tick + YES_LOOKED_EVERY));
        state.does.push(Does::AskRule { serial, client });
    }

    /// Has the open one `number` wait for the account's rule.
    fn ask_rule(&mut self, state: &mut State, number: Number, now: Now) {
        self.ask_for_rule(state, now);
        self.enter(number, Stage::Rule, Some(now.tick + RULED_WITHIN));
    }

    /// Asks for the account's rule, unless that is asked already.
    pub(super) fn ask_for_rule(&mut self, state: &mut State, now: Now) {
        if self.rule.is_none_or(|(_, until)| until <= now.tick) {
            let serial = state.new_serial();
            self.rule = Some((serial, now.tick + RULED_WITHIN));
            state.does.push(Does::AskRule { serial, client: String::new() });
        }
    }
}
