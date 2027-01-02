// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards an app asks for, for work it holds until the person answers:
//! a command or an address that a client's chain reached, and work of the
//! app's own that would use what clients changed. Also a command that a web
//! page the app shows sent it over the bridge, or an address that a page
//! would open.
//!
//! An app may ask only about a call it was given and ran, and what the card
//! says of the client is what the service knows of that call. An app that
//! names another client gets a no. Which site a page is of only the app
//! knows, so what the service holds it to is its manifest: the sites that
//! may send a command at all. A no is always safe: the app does not go
//! on with what it held.

use std::collections::BTreeMap;

use consent::{Asks, Change, Item, Marked, Wants};
use dukui_actions_protocol::{Answer as ToldApp, Ask, Digest, Held, ToApp};
use manifest::bundle::actions::Action;
use window_protocols::consent::{Answer, TEXT_MOST};

use super::app::Breach;
use super::decide::Judges;
use super::{
    About, Behind, CallNumber, Calls, Kind, Nature, Number, Open, Own, ROUNDS_MOST, Work, card, fit,
};
use crate::catalog::{App, Catalog};
use crate::grants::{Before, Left, Needs};
use crate::marks::{self, Kept};
use crate::now::Now;
use crate::state::{State, WhoLeft};
use crate::told::Told;
use crate::who::{AppKey, Identity, Named, Owner};

/// How many of the cards the person said yes to are known, for an app that
/// says that the words of one changed: as many as it may ask for at once.
const ALLOWED_MOST: usize = dukui_actions_protocol::ASKS_MOST;

/// The identifier of an administrator's rights.
pub(super) const ELEVATES: &str = "system.elevate";

/// An item of a mark's card, with who left it and through what.
struct Met<'a> {
    kept: &'a Kept,
    /// The client that is known to have left it, with the command it
    /// called, if the app has it still.
    client: Option<(&'a Named, &'a Action)>,
}

impl Calls {
    /// `app` asks for a card.
    pub(super) fn ask(&mut self, state: &mut State, app: &AppKey, ask: Ask) -> Result<(), Breach> {
        self.takes_ask(app, ask.ask)?;
        if let Held::Command { shown, .. } = &ask.held
            && !shown.acts.is_empty()
        {
            // Its yes would bring no serial back.
            return Err(Breach("named acts for work that it holds"));
        }
        if state.stopped {
            // What a client left in the app before may still set work going.
            let why = Told::StoppedByThePerson.to_string();
            self.say(state, app, ToApp::Answered { ask: ask.ask, answer: ToldApp::No { why } });
            return Ok(());
        }
        let Some(peer) = self.apps.get_mut(app) else { return Ok(()) };
        // One that follows none the person said yes to is a card like any.
        let after = ask.follows.and_then(|follows| peer.allowed.remove(&follows));
        let round = after.map_or(0, |round| round + 1);
        let whose = match &ask.held {
            Held::Marked { .. } => Some((0, stranger(app, &app.id))),
            Held::PageCommand { site, .. } | Held::PageLink { site, .. } => {
                state.catalog.app(app).map(|app| (0, page(app, site)))
            }
            Held::Command { client, call, .. } | Held::Link { client, call, .. } => {
                let began = peer.began.get(call).filter(|began| began.client == client.number);
                began.map(|began| (began.client, began.who.clone()))
            }
        };
        let known = |client| client == 0 || state.clients.get(client).is_some();
        let Some((client, who)) = whose.filter(|(client, _)| known(*client)) else {
            let answer = ToldApp::No { why: Told::TakenBack.to_string() };
            self.say(state, app, ToApp::Answered { ask: ask.ask, answer });
            return Ok(());
        };
        let work = Work { ask: ask.ask, held: ask.held, round };
        let number = self.add(Open::new(client, who, Some(app.clone()), Kind::Work(work)));
        if let Some(peer) = self.apps.get_mut(app) {
            peer.asks.insert(ask.ask, number);
        }
        Ok(())
    }

    /// `app` gave up the work it asked the card `ask` for.
    pub(super) fn withdraw_ask(&mut self, state: &mut State, app: &AppKey, ask: u64, now: Now) {
        if let Some(peer) = self.apps.get_mut(app)
            && let Some(number) = peer.asks.remove(&ask)
        {
            self.count_taken_back(state, number, now);
            self.remove(state, number);
        }
    }

    /// Whether the person has, or is to get, a card for what the call
    /// `call` of `app` set going.
    pub(super) fn has_chain_card(&self, app: &AppKey, call: CallNumber) -> bool {
        let Some(peer) = self.apps.get(app) else { return false };
        peer.asks.values().any(|number| {
            self.open.get(number).is_some_and(|open| match &open.kind {
                Kind::Work(work) => work.began_with() == Some(call),
                _ => false,
            })
        })
    }

    /// The title of the command whose chain reached the one that the open
    /// one `number` asks about; nothing for a call of a client's own.
    pub(super) fn through(&self, catalog: &Catalog, number: Number) -> String {
        let Some(open) = self.open.get(&number) else { return String::new() };
        let (Kind::Work(work), Some(app)) = (&open.kind, &open.app) else { return String::new() };
        let began = self.apps.get(app).zip(work.began_with());
        let began = began.and_then(|(peer, call)| peer.began.get(&call));
        began.map_or_default(|began| card::title(catalog, app, &began.action))
    }

    /// The app hears what became of the card it asked for as the open one
    /// `number`: a yes with the digest of the words the person read, or a
    /// no.
    pub(super) fn answer_app(
        &mut self,
        state: &mut State,
        number: Number,
        answer: Result<Digest, Told>,
    ) {
        let Some(open) = self.remove(state, number) else { return };
        let (Kind::Work(work), Some(app)) = (open.kind, open.app) else { return };
        let answer = match answer {
            Ok(to) => ToldApp::Yes { to },
            Err(told) => ToldApp::No { why: told.to_string() },
        };
        if let Some(peer) = self.apps.get_mut(&app) {
            peer.asks.remove(&work.ask);
            if matches!(answer, ToldApp::Yes { .. }) {
                peer.allowed.insert(work.ask, work.round);
                if peer.allowed.len() > ALLOWED_MOST {
                    peer.allowed.pop_first();
                }
            }
        }
        self.say(state, &app, ToApp::Answered { ask: work.ask, answer });
    }

    /// Goes on with the card an app asked for as the open one `number`.
    pub(super) fn advance_work(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let Kind::Work(work) = &open.kind else { return };
        if work.round > ROUNDS_MOST {
            return self.answer_app(state, number, Err(Told::Changed));
        }
        // What nobody could look up later does not go.
        if !state.log.takes(now) {
            return self.answer_app(state, number, Err(Told::NotNow));
        }
        match &work.held {
            Held::Command { .. } => self.advance_command(state, number, now),
            Held::PageCommand { .. } => self.advance_page(state, number, now),
            Held::Link { address, .. } | Held::PageLink { address, .. } => {
                let address = address.clone();
                let digest = Digest::of_link(&address);
                self.show_own(state, number, Asks::Link { address }, (digest, Vec::new()), now);
            }
            Held::Marked { .. } => self.advance_marked(state, number, now),
        }
    }

    /// A command that a chain reached is asked about as itself: what the
    /// person said to the command that began the chain says nothing of it.
    fn advance_command(&mut self, state: &mut State, number: Number, now: Now) {
        let before = self.before(state, number, Judges::Call, now);
        let Some(open) = self.open.get(&number) else { return };
        let Kind::Work(Work { held: Held::Command { shown, .. }, round, .. }) = &open.kind else {
            return;
        };
        let (shown, round) = (shown.clone(), *round);
        match before {
            // The person relaxed it for this client.
            Before::Go => self.answer_app(state, number, Ok(shown.digest())),
            Before::Card(Needs::Call(mut asked)) => {
                if !self.has_turn(open) {
                    return self.wait_behind(state, number, Behind::Card, now);
                }
                // A yes here is for what this chain does.
                asked.relaxes = false;
                self.show_call(state, number, None, &shown, asked, round, now);
            }
            Before::Rule | Before::Refuse(_) => self.meet(state, number, before, now),
            // A client that is to be let use the app first lost it since.
            Before::Card(_) | Before::Has(_) => {
                self.answer_app(state, number, Err(Told::TakenBack));
            }
        }
    }

    /// A command of a page's is asked about each time.
    fn advance_page(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let Kind::Work(Work { held: Held::PageCommand { site, began, action, shown }, .. }) =
            &open.kind
        else {
            return;
        };
        let lets_page = |app: &App| {
            let began = app.action(began).filter(|began| began.scriptable);
            let sites = began.and_then(|began| began.bridge.as_deref()).unwrap_or_default();
            sites.iter().any(|listed| listed.0 == *site)
        };
        let offered = open.action(&state.catalog).filter(|(app, _)| lets_page(app));
        let Some((app, _)) = offered else {
            return self.answer_app(state, number, Err(Told::NotAllowed));
        };
        if state.grants.keeps_from(&open.who, &app.key, action) {
            return self.answer_app(state, number, Err(Told::NotAllowed));
        }
        let notes = card::notes(&state.log, &app.key, &[], shown, now);
        let change = notes.map(|notes| Change {
            through: if began == action {
                String::new()
            } else {
                card::title(&state.catalog, &app.key, began)
            },
            ..card::change(app, action, shown.clone(), notes)
        });
        let digest = shown.digest();
        match change {
            Ok(change) => {
                self.show_own(state, number, Asks::Change(change), (digest, Vec::new()), now);
            }
            Err(why) => self.answer_app(state, number, Err(why.told())),
        }
    }

    /// The app's own work met marks: whether what they are on is used.
    fn advance_marked(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let (Some(key), Kind::Work(Work { held: Held::Marked { wants, address, marks }, .. })) =
            (&open.app, &open.kind)
        else {
            return;
        };
        let wants = *wants;
        let kept = self.marks.met(key, marks);
        let kept = kept.filter(|kept| kept.len() <= consent::PARTS_MOST);
        let (Some(kept), Some(app)) = (kept, state.catalog.app(key)) else {
            // A card cannot say what this is about.
            return self.answer_app(state, number, Err(Told::NotNow));
        };
        if self.marks.is_refused(key, wants, marks) {
            return self.answer_app(state, number, Err(Told::NotAllowed));
        }
        let met: Vec<Met<'_>> = kept.into_iter().map(|kept| Met::of(kept, app)).collect();
        let digest = digest(address.as_deref(), &met);
        let sends = sends(wants);
        if let Some(sends) = sends
            && met
                .iter()
                .all(|met| met.left(app, sends).is_some_and(|left| state.grants.always(&left, now)))
        {
            return self.answer_app(state, number, Ok(digest));
        }
        let granted = |left: &Named| state.grants.granted(left).contains(key);
        let card = Marked {
            app: card::shown(app),
            wants,
            address: address.clone(),
            items: met.iter().map(|met| met.item(state, app, now)).collect(),
            // It can be kept only for clients that are known, and may use
            // the app still.
            always: sends.is_some()
                && met.iter().all(|met| met.client.is_some_and(|(left, _)| granted(left))),
        };
        let marks = met.iter().map(|met| met.kept.clone()).collect();
        self.show_own(state, number, Asks::Marked(card), (digest, marks), now);
    }

    /// Shows a card about which the grants keep nothing, made of what has
    /// this digest and of these marks.
    fn show_own(
        &mut self,
        state: &mut State,
        number: Number,
        asks: Asks,
        (digest, marks): (Digest, Vec<Kept>),
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        let about = About::Own(Own { digest, marks, reads: state.grants.reads() });
        let whose = open.whose(&about);
        if let Some(told) = whose.iter().find_map(|who| state.grants.paused(who, now)) {
            return self.answer_app(state, number, Err(told));
        }
        if !self.has_turn(open) {
            return self.wait_behind(state, number, Behind::Card, now);
        }
        let follows = matches!(&open.kind, Kind::Work(work) if work.round > 0);
        let mut who = open.who.clone();
        if let Asks::Marked(marked) = &asks {
            // The app's own work is the app's, whoever changed what it
            // uses, which the items say.
            who.shown = consent::Client::App { app: marked.app.clone() };
            who.name.clone_from(&marked.app.name);
        }
        match card::made(&who, asks) {
            Ok(shows) => {
                self.show(state, number, shows, about, follows, now);
            }
            Err(why) => self.answer_app(state, number, Err(why.told())),
        }
    }

    /// The person answered the card for the address or the marks of the
    /// open one `number`.
    pub(super) fn own_answered(
        &mut self,
        state: &mut State,
        number: Number,
        answer: Answer,
        own: &Own,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        let Kind::Work(work) = &open.kind else { return };
        let told = match (&work.held, &open.app) {
            (Held::Marked { wants, .. }, Some(app)) => {
                let (wants, app) = (*wants, app.clone());
                self.marks_answered(state, &app, wants, own, answer, now)
            }
            (Held::PageCommand { action, .. }, Some(app)) => {
                let app = state.catalog.app(app).filter(|_| answer == Answer::Never);
                if let Some(app) = app {
                    state.grants.keep_from(&open.who, app, action, now);
                }
                state.grants.counted(&open.who, answer, now)
            }
            _ => state.grants.counted(&open.who, answer, now),
        };
        self.answer_app(state, number, told.map_or_else(|| Ok(own.digest.clone()), Err));
    }

    /// Keeps the person's answer to a card about marks, and says why it was
    /// no yes. It is about the marks as the card named them: one that
    /// the app changed or ended while the card showed is something the
    /// person did not read about.
    fn marks_answered(
        &mut self,
        state: &mut State,
        key: &AppKey,
        wants: Wants,
        own: &Own,
        answer: Answer,
        now: Now,
    ) -> Option<Told> {
        let marks = &own.marks;
        let mut told = None;
        for who in whose(marks, key) {
            told = state.grants.counted(&who, answer, now).or(told);
        }
        let stands = |kept: &&Kept| {
            self.marks.met(key, &[kept.mark.number]).is_some_and(|now| now == [*kept])
        };
        let standing: Vec<&Kept> = marks.iter().filter(stands).collect();
        if answer == Answer::Never {
            let numbers: Vec<u64> = standing.iter().map(|kept| kept.mark.number).collect();
            self.marks.refuse(key, wants, &numbers);
        }
        if told.is_some() {
            return told;
        }
        if standing.len() < marks.len() {
            return Some(Told::Changed);
        }
        // The app may be gone too.
        let Some(app) = state.catalog.app(key) else { return Some(Told::NotNow) };
        if let (Answer::Always, Some(sends)) = (answer, sends(wants)) {
            for left in marks.iter().filter_map(|kept| Met::of(kept, app).left(app, sends)) {
                state.grants.allow_always(&left, own.reads, now);
            }
        }
        None
    }

    /// The person themself took `app`, or everything, back from `who`: the
    /// marks that client left there end, also in an app that does not run,
    /// which hears of it once it does.
    pub fn end_marks(&mut self, state: &mut State, who: &Identity, app: Option<&AppKey>) {
        for app in self.marks.take_back(who, app) {
            self.say_ended(state, &app);
        }
    }

    /// Tells `app` which of its marks the person ended that it has still.
    pub(super) fn say_ended(&self, state: &mut State, app: &AppKey) {
        let marks = self.marks.ended(app);
        if !marks.is_empty() && self.is_up(app) {
            self.say(state, app, ToApp::EndMarks { marks });
        }
    }

    /// Who may be behind it when `app` asks for an administrator's rights
    /// and names nobody: who left the marks that stand in it, or has a
    /// command that works on still there. One whose command names those
    /// rights comes first, and then the last one.
    pub fn who_left(&self, state: &State, app: &AppKey, now: Now) -> Option<WhoLeft> {
        let action = |id: &str| state.catalog.app(app).and_then(|app| app.action(id));
        let elevates =
            |id: &str| action(id).is_some_and(|one| one.uses.iter().any(|used| used.0 == ELEVATES));
        let marked = self.marks.who_left(app, &elevates).map(|kept| {
            let action = kept.mark.action.as_str();
            (action, kept.mark.at, kept.left_by.as_ref(), marks::name(&kept.mark))
        });
        let working = self.apps.get(app).into_iter().flat_map(|peer| peer.calls.values());
        // One goes on after its client heard the last of it, and after that
        // client ended.
        let working = working.filter_map(|number| {
            let open = self.open.get(number)?;
            let works = matches!(open.nature, Nature::Replies | Nature::Long);
            let ((action, _), at) = (open.called().filter(|_| works)?, open.began?);
            Some((action, at, Some(&*open.who), open.who.name.as_str()))
        });
        let all = marked.into_iter().chain(working);
        let (command, at, who, name) =
            all.max_by_key(|(action, at, ..)| (elevates(action), *at))?;
        Some(WhoLeft {
            who: who.cloned(),
            name: fit(&card::name(name), TEXT_MOST),
            command: fit(&card::title(&state.catalog, app, command), TEXT_MOST),
            ago: now.wall.saturating_sub(at),
        })
    }
}

impl Work {
    /// The call whose chain it is of.
    fn began_with(&self) -> Option<CallNumber> {
        match &self.held {
            Held::Command { call, .. } | Held::Link { call, .. } => Some(*call),
            Held::PageCommand { .. } | Held::PageLink { .. } | Held::Marked { .. } => None,
        }
    }
}

impl<'a> Met<'a> {
    fn of(kept: &'a Kept, app: &'a App) -> Met<'a> {
        let client = kept.left_by.as_ref();
        Met { kept, client: client.and_then(|left| Some((left, app.action(&kept.mark.action)?))) }
    }

    /// What an answer for good is kept against.
    fn left(&self, app: &'a App, sends: &'a str) -> Option<Left<'a>> {
        let (left, action) = self.client?;
        Some(Left { who: &left.identity, app, action, sends })
    }

    fn item(&self, state: &State, app: &App, now: Now) -> Item {
        let mark = &self.kept.mark;
        Item {
            name: mark.item.clone(),
            client: card::name(marks::name(mark)),
            through: card::title(&state.catalog, &app.key, &mark.action),
            ago: now.wall.saturating_sub(mark.at),
        }
    }
}

impl Open {
    /// Against whom the answer to a card of its that is `about` this
    /// counts: for an app's own work, whoever left the marks it met.
    pub(super) fn whose(&self, about: &About) -> Vec<Named> {
        match (about, &self.app) {
            (About::Own(own), Some(app)) if !own.marks.is_empty() => whose(&own.marks, app),
            _ => vec![Named::clone(&self.who)],
        }
    }
}

/// Who left `marks`, each once.
fn whose(marks: &[Kept], app: &AppKey) -> Vec<Named> {
    let whose = marks.iter().map(|kept| match &kept.left_by {
        Some(left) => left.clone(),
        None => stranger(app, marks::name(&kept.mark)),
    });
    let each: BTreeMap<Identity, Named> = whose.map(|who| (who.identity.clone(), who)).collect();
    each.into_values().collect()
}

/// The pages of `site` that `app` shows.
fn page(app: &App, site: &str) -> Named {
    // Any other origin is one that no server has.
    let has_site = site.starts_with("https://") || site.starts_with("http://");
    let site = if has_site { site } else { "" };
    let shown = card::shown(app);
    Named {
        identity: Identity::Page { app: app.key.clone(), site: site.to_owned() },
        owner: Owner::App(app.key.clone()),
        inside: None,
        local: true,
        name: if site.is_empty() { shown.name.clone() } else { site.to_owned() },
        shown: consent::Client::Page { app: shown, site: site.to_owned() },
    }
}

/// Who stands for a page or a program that `app` names, and for a client
/// that is not known: somebody the app answers for, so that what the person
/// refuses counts against the app and nobody else.
fn stranger(app: &AppKey, name: &str) -> Named {
    Named {
        // No process has the number 0.
        identity: Identity::Plugin { app: app.clone(), name: name.to_owned(), process: 0 },
        owner: Owner::App(app.clone()),
        inside: None,
        local: true,
        shown: consent::Client::App {
            app: consent::App { id: app.id.clone(), name: app.id.clone() },
        },
        name: name.to_owned(),
    }
}

/// The identifier that an answer for good to what an app `wants` is kept
/// with, for what sends data out. An address is itself what goes out, so
/// the person sees each before it opens.
fn sends(wants: Wants) -> Option<&'static str> {
    match wants {
        Wants::Send => Some("network.outbound"),
        Wants::Share => Some("share"),
        Wants::Print => Some("print"),
        Wants::Open
        | Wants::Copy
        | Wants::Notify
        | Wants::Camera
        | Wants::Microphone
        | Wants::Location
        | Wants::Screen
        | Wants::Elevate => None,
    }
}

/// The digest of a card about `met`, in the order of the marks' numbers, and
/// about the `address` it would open.
fn digest(address: Option<&str>, met: &[Met<'_>]) -> Digest {
    let marks = met.iter().map(|met| (met.kept.mark.number, met.kept.mark.item.as_str()));
    Digest::of_marks(address, marks)
}
