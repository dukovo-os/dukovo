// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards: what each says, and what the person's answer does.
//!
//! What a card says of a call is what its app gave for it, and the yes goes
//! to the app with the digest of that. Who the client is, whether the
//! answer may be kept, and what the person should know before they say yes
//! is the service's own knowledge, whatever the app says. A card that does
//! not fit the window server's bounds is not shown cut: the person would
//! say yes to less than what happens.

use std::collections::BTreeSet;

use consent::{
    Act, Asks, Card, Change, Client, Line, NAME_MOST, Note, Offer, PARTS_MOST, Piece, Read,
};
use dukui_actions_protocol::Shown;
use manifest::bundle::actions::Risk;
use window_protocols::consent::{Answer, TEXT_MOST};

use super::decide::{Judges, keeps_answer};
use super::note::named;
use super::{About, Behind, CARD_WITHIN, Calls, Kind, Number, Open, ROUNDS_MOST, Stage, Yes, fit};
use crate::catalog::{App, Catalog};
use crate::grants::{Asked, Before, CHANGES, Needs, Then};
use crate::log::{self, Log};
use crate::now::Now;
use crate::state::{Came, Does, State};
use crate::told::Told;
use crate::who::{AppKey, Identity, Named, Owner};

/// How many items of a card are looked up in the log. One that names more
/// has more than a person reads, and is not shown.
const ITEMS_MOST: usize = 128;

/// How many bytes a client's name has at the least where a manager is asked
/// about it: enough to tell one from another.
const NAMED_LEAST: usize = 40;

/// What a manager reads in place of an app's ID for the clients of other
/// sign-ins, for which no app answers. No app's ID is one word.
const REMOTE: &str = "remote";

/// The same for the clients in a box of the person's.
const BOXED: &str = "box";

/// What stands for a name that is empty.
const NO_NAME: &str = "(no name)";

/// Why a card is not shown.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DoesNotFit(String);

impl DoesNotFit {
    /// What the client hears, whose arguments made it so.
    pub(crate) fn told(self) -> Told {
        Told::Arguments(format!("The person cannot be asked about this: {}.", self.0))
    }
}

/// A name as a card takes one: some text, and no longer than it may be.
pub(crate) fn name(text: &str) -> String {
    if text.trim().is_empty() { NO_NAME.to_owned() } else { fit(text, NAME_MOST) }
}

/// What a manager is asked about when the person asks them to let `who` in,
/// and what their yes is looked up by, such as `Mail (org.example.mail)`:
/// its name, and the ID of the app that a no to it is kept against. An app
/// chooses its name, but not its ID, so one that takes another's name gets
/// no yes that was given to that one. The ID always stands whole; nothing
/// if it is too long to.
pub(super) fn managers_name(who: &Named) -> Option<String> {
    let id = match (&who.identity, &who.owner) {
        (Identity::App(app) | Identity::Plugin { app, .. } | Identity::Page { app, .. }, _)
        | (_, Owner::App(app)) => &app.id,
        (_, Owner::Remote) => REMOTE,
        (_, Owner::Terminal) => match &who.shown {
            Client::Typed { terminal, .. } | Client::Program { owner: terminal, .. } => {
                &terminal.id
            }
            Client::Boxed { .. } => BOXED,
            _ => return None,
        },
    };
    let room = TEXT_MOST.checked_sub(id.len() + " ()".len()).filter(|room| *room >= NAMED_LEAST)?;
    // On the way to a manager a control character becomes a space, and what
    // is looked up here has to be the same text.
    Some(format!("{} ({id})", fit(&consent::plain(&name(&who.name)), room)))
}

/// `app` as a card names it.
pub(super) fn shown(app: &App) -> consent::App {
    consent::App { id: app.key.id.clone(), name: name(&app.name) }
}

/// The title of the action `id` of `app`, in the person's language.
pub(super) fn title(catalog: &Catalog, app: &AppKey, id: &str) -> String {
    name(catalog.texts(app).title(id).unwrap_or(id))
}

/// `client` with every name as a card takes one: a program may be in a
/// folder of any depth.
fn client(client: &Client) -> Client {
    let mut client = client.clone();
    match &mut client {
        Client::App { app } | Client::Typed { terminal: app, .. } => app.name = name(&app.name),
        Client::Program { owner, path, command, .. } => {
            owner.name = name(&owner.name);
            *path = name(path);
            *command = fit(command, consent::VALUE_MOST);
        }
        Client::Plugin { app, name: plugin } => {
            app.name = name(&app.name);
            *plugin = name(plugin);
        }
        Client::Page { app, site } => {
            app.name = name(&app.name);
            *site = fit(site, NAME_MOST);
        }
        Client::Boxed { program, name: called, path } => {
            *program = name(program);
            *called = name(called);
            *path = name(path);
        }
        Client::Remote { user, from, path, command, .. } => {
            *user = name(user);
            *from = fit(from, NAME_MOST);
            *path = name(path);
            *command = fit(command, consent::VALUE_MOST);
        }
    }
    client
}

/// What a first card asks.
fn first(catalog: &Catalog, needs: &Needs, words: &str) -> Option<Asks> {
    let query = fit(words, NAME_MOST);
    Some(match needs {
        Needs::Use { rule } => Asks::Use { rule: *rule },
        Needs::NoMatch { kept } => {
            Asks::NoMatch { query, kept: kept.iter().map(|kept| name(kept)).collect() }
        }
        Needs::Grant { apps } => {
            let offer = |offered: &crate::grants::Offered| {
                let app = catalog.app(&offered.app)?;
                let says = app.actions.description.as_ref().map_or("", |says| &says.0);
                Some(Offer {
                    app: shown(app),
                    says: fit(says, consent::VALUE_MOST),
                    // No app declares events yet.
                    events: String::new(),
                    skills: !app.actions.skills.is_empty(),
                    added: added(catalog, &offered.app, &offered.added),
                })
            };
            Asks::Grant { query, apps: apps.iter().map(offer).collect::<Option<_>>()? }
        }
        Needs::Call(_) => return None,
    })
}

/// The titles of the actions an update added, and of too many the first
/// and how many more there are.
fn added(catalog: &Catalog, app: &AppKey, ids: &[String]) -> Vec<String> {
    let most = if ids.len() > PARTS_MOST { PARTS_MOST - 1 } else { PARTS_MOST };
    let titles = ids.iter().take(most).map(|id| title(catalog, app, id));
    let more = (ids.len() > most).then(|| format!("{} more", ids.len() - most));
    titles.chain(more).collect()
}

/// The notes of a card that names the items of `shown`: those that
/// `asked` has, and each item to which a client gave its name.
pub(super) fn notes(
    log: &Log,
    app: &AppKey,
    notes: &[Note],
    shown: &Shown,
    now: Now,
) -> Result<Vec<Note>, DoesNotFit> {
    let mut met = BTreeSet::new();
    let mut items = Vec::new();
    for item in &shown.items {
        let item = (item.kind.as_str(), item.id.as_str(), item.name.as_str());
        if met.insert(item) {
            items.push(item);
        }
        if items.len() > ITEMS_MOST {
            return Err(DoesNotFit("it names too many items".to_owned()));
        }
    }
    let renamed = log.renamed(app, &items, now);
    Ok(notes.iter().cloned().chain(renamed).collect())
}

/// The card of `asks` for `who`, if the window server takes it.
pub(crate) fn made(who: &Named, asks: Asks) -> Result<Box<Card>, DoesNotFit> {
    let asked = managers_name(who).unwrap_or_else(|| name(&who.name));
    let card = Card { client: client(&who.shown), name: asked, asks };
    match card.write() {
        Ok(_) => Ok(Box::new(card)),
        Err(fault) => Err(DoesNotFit(fault.to_string())),
    }
}

/// What an app would do, on a card for a command.
pub(super) fn change(app: &App, id: &str, shown_words: Shown, notes: Vec<Note>) -> Change {
    let risk = app.action(id).map_or(Risk::Destructive, |action| app.risk(action));
    Change {
        app: shown(app),
        acts: shown_words.acts,
        does: shown_words.says,
        lines: shown_words.lines,
        notes,
        through: String::new(),
        question: shown_words.question,
        lasting: risk == Risk::Destructive,
        relaxes: false,
        briefly: false,
        managed: String::new(),
    }
}

impl Calls {
    /// Sends `shows` to the person as the card of the open one `number`.
    pub(super) fn show(
        &mut self,
        state: &mut State,
        number: Number,
        shows: Box<Card>,
        about: About,
        follows: bool,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        let (card, client) = (state.new_card(), open.client);
        state.does.push(Does::Card { card, client, follows, shows });
        let stage = Stage::Card { card, about: Box::new(about) };
        self.enter(number, stage, Some(now.tick + CARD_WITHIN));
    }

    /// Asks the person whether the client may use apps, or an app.
    pub(super) fn show_first(&mut self, state: &mut State, number: Number, needs: Needs, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let words = if let Kind::Access { words } = &open.kind { words } else { "" };
        let Some(asks) = first(&state.catalog, &needs, words) else {
            return self.tell(state, number, Told::NotNow, now);
        };
        match made(&open.who, asks) {
            Ok(shows) => {
                state.grants.asked(&open.who, &needs, now);
                self.show(state, number, shows, About::First(needs), false, now);
            }
            Err(why) => self.tell(state, number, why.told(), now),
        }
    }

    /// The app gave the words `shown` for the card of the call `number`,
    /// which it calls `call`.
    pub(super) fn words_came(
        &mut self,
        state: &mut State,
        number: Number,
        call: u64,
        shown: &Shown,
        now: Now,
    ) {
        // The person may have decided something since the app was asked.
        match self.before(state, number, Judges::Call, now) {
            Before::Card(Needs::Call(asked))
                if self.asks_by_prompt(state, number, shown, &asked) =>
            {
                self.ask_by_prompt(state, number, call, shown, 0, now);
            }
            Before::Card(Needs::Call(asked)) => {
                self.show_call(state, number, Some(call), shown, asked, 0, now);
            }
            before => self.meet_anew(state, number, before, now),
        }
    }

    /// The person said yes, and the words are others since: the card with
    /// these takes the place of that one.
    pub(super) fn words_changed(
        &mut self,
        state: &mut State,
        number: Number,
        call: u64,
        shown: &Shown,
        yes: Yes,
        now: Now,
    ) {
        let round = yes.round + 1;
        // An app that asks again did not run it.
        self.did_not_run(number, call);
        if round > ROUNDS_MOST {
            return self.tell(state, number, Told::Changed, now);
        }
        // Between that yes and this, the person may have seen another card
        // of the client's, and said something to it.
        let asked = match self.before(state, number, Judges::Call, now) {
            Before::Card(Needs::Call(asked)) => asked,
            // They relaxed it with that yes, but to other words. And a yes
            // holds for as long as its call goes on, however old the
            // account's rule is by then.
            Before::Go | Before::Rule => yes.asked,
            before => return self.meet_anew(state, number, before, now),
        };
        let Some(open) = self.open.get(&number) else { return };
        if !self.has_turn(open) || self.is_held(open) {
            return self.look_again(state, number);
        }
        self.show_call(state, number, Some(call), shown, asked, round, now);
    }

    /// Takes the call `number` back from its app, and does what `before`
    /// says is needed.
    fn meet_anew(&mut self, state: &mut State, number: Number, before: Before, now: Now) {
        self.look_again(state, number);
        self.wake.remove(&number);
        self.meet(state, number, before, now);
    }

    #[allow(clippy::too_many_arguments, reason = "each is a part of what the card asks")]
    pub(super) fn show_call(
        &mut self,
        state: &mut State,
        number: Number,
        call: Option<u64>,
        shown: &Shown,
        asked: Asked,
        round: u32,
        now: Now,
    ) {
        let through = self.through(&state.catalog, number);
        let Some(open) = self.open.get_mut(&number) else { return };
        // The yes to an earlier card is worth nothing to this one.
        open.may_act = None;
        open.touched = open.app.as_ref().map_or_default(|app| named(&state.catalog, app, shown));
        let made = call_card(state, open, shown, &asked, now).and_then(|asks| {
            let asks = match asks {
                Asks::Change(change) => Asks::Change(Change { through, ..change }),
                asks => asks,
            };
            made(&open.who, asks)
        });
        let about = About::Call { call, asked, digest: shown.digest(), round };
        match made {
            Ok(shows) => self.show(state, number, shows, about, round > 0, now),
            Err(why) => self.tell(state, number, why.told(), now),
        }
    }

    /// Asks the person whether a prompt may be read. No app makes words for
    /// a prompt, whose card says its title and its arguments.
    pub(super) fn show_prompt(
        &mut self,
        state: &mut State,
        number: Number,
        asked: Asked,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        let (Kind::Prompt { prompt, arguments }, Some(app)) = (&open.kind, &open.app) else {
            return;
        };
        let line = |(label, value): (&String, &serde_json::Value)| Line {
            label: label.clone(),
            value: value.as_str().map_or_else(|| value.to_string(), str::to_owned),
        };
        let shown = Shown {
            says: vec![Piece::Words(title(&state.catalog, app, &prompt.0))],
            lines: arguments.iter().map(line).collect(),
            question: String::new(),
            items: Vec::new(),
            acts_on: None,
            stricter: None,
            acts: Vec::new(),
            by_prompt: false,
        };
        self.show_call(state, number, None, &shown, asked, 0, now);
    }

    /// Shows the card for a command that someone else set, which offers
    /// Close alone.
    pub(super) fn show_locked(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        if let Some(told) = state.grants.paused(&open.who, now) {
            return self.tell(state, number, told, now);
        }
        if !self.has_turn(open) {
            return self.wait_behind(state, number, Behind::Card, now);
        }
        let Some(change) = open.locked.clone() else { return };
        match made(&open.who, Asks::Change(*change)) {
            Ok(shows) => self.show(state, number, shows, About::Locked, false, now),
            Err(why) => self.tell(state, number, why.told(), now),
        }
    }

    /// The person answered the card of the open one `number`, or nobody
    /// did. The card is out no more.
    pub(super) fn card_answered(
        &mut self,
        state: &mut State,
        number: Number,
        answer: Answer,
        choice: u32,
        now: Now,
    ) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let Stage::Card { about, .. } = &open.stage else { return };
        let about = About::clone(about);
        open.answer = Some(answer);
        self.note_work(state, number, answer, now);
        match about {
            About::First(needs) => {
                match self.keep_answer(state, number, &needs, answer, choice, now) {
                    Ok(Then::Has(app)) => self.has(state, number, app, now),
                    Ok(Then::Run | Then::Again) => {
                        self.note_first(state, number, &needs, answer, now);
                        self.look_again(state, number);
                    }
                    Err(told) => self.tell(state, number, told, now),
                }
            }
            About::Call { asked, digest, round, .. } => {
                let needs = Needs::Call(asked.clone());
                match self.keep_answer(state, number, &needs, answer, choice, now) {
                    Ok(Then::Run) => {
                        self.said_yes(state, number, digest, Yes { asked, round }, now);
                    }
                    Ok(Then::Again | Then::Has(_)) => self.look_again(state, number),
                    // What was asked is not what the person first saw.
                    Err(Told::NotAnswered) if round > 0 => {
                        self.tell(state, number, Told::Changed, now);
                    }
                    Err(told) => self.tell(state, number, told, now),
                }
            }
            About::Locked => {
                // The card offers no yes, and one it did not offer is none.
                let Some(open) = self.open.get(&number) else { return };
                let told = state.grants.counted(&open.who, answer, now).unwrap_or(Told::Declined);
                self.tell(state, number, told, now);
            }
            About::Own(own) => self.own_answered(state, number, answer, &own, now),
        }
    }

    /// Has the grants keep the answer to a card that asked `needs`.
    fn keep_answer(
        &self,
        state: &mut State,
        number: Number,
        needs: &Needs,
        answer: Answer,
        choice: u32,
        now: Now,
    ) -> Result<Then, Told> {
        let open = self.open.get(&number).ok_or(Told::NoSuchAction)?;
        let then = keeps_answer(state, (number, open), now, |grants, request| {
            grants.answered(request, needs, answer, choice, now)
        });
        then.unwrap_or(Err(Told::NoSuchAction))
    }

    /// The client has `app`, which it asked for.
    pub(super) fn has(&mut self, state: &mut State, number: Number, app: AppKey, now: Now) {
        if let Some(open) = self.open.get_mut(&number) {
            open.chose = Some(app.clone());
        }
        let end = log::End::Done { undo: None };
        self.end(state, number, Some(Came::Has(app)), end, now);
    }
}

/// What the card for what `open` is about asks, in the app's words
/// `shown`.
fn call_card(
    state: &State,
    open: &Open,
    shown_words: &Shown,
    asked: &Asked,
    now: Now,
) -> Result<Asks, DoesNotFit> {
    let gone = || DoesNotFit("the app does not offer it any more".to_owned());
    let (app, action) = open.action(&state.catalog).ok_or_else(gone)?;
    let mut notes = notes(&state.log, &app.key, &asked.notes, shown_words, now)?;
    if asked.often {
        // Why the card comes at all, before what else there is to know.
        notes.insert(0, Note::Often { changes: CHANGES });
    }
    if !asked.added.is_empty() {
        let added = added(&state.catalog, &app.key, &asked.added);
        notes.push(Note::Offers { app: name(&app.name), added });
    }
    let words = shown_words.clone();
    // Only the card of a change has acts, also when what comes of them is read.
    let reads = asked.reads && words.acts.is_empty();
    Ok(if reads || matches!(open.kind, Kind::Prompt { .. }) {
        Asks::Read(Read {
            app: shown(app),
            reads: words.says,
            lines: words.lines,
            notes,
            stays: matches!(open.kind, Kind::Watch { .. }),
            relaxes: asked.relaxes,
            briefly: asked.briefly,
        })
    } else {
        let change = change(app, &action.id.0, words, notes);
        // One that comes too often is let go on already.
        let relaxes = asked.relaxes && !asked.often && change.acts.iter().all(Act::may_be_loosened);
        Asks::Change(Change { relaxes, briefly: asked.briefly, ..change })
    })
}
