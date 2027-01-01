// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Calls in an app: what it is told of them, and what it says to that.

use std::time::Duration;

use dukui_actions_protocol::{
    Call, CallNumber, Client, ClientApp, Digest, End, FromApp, Go, Message, NAMES_MOST, Shown,
    Target, ToApp, Touched,
};
use serde_json::Value;

use super::app::Breach;
use super::decide::{Judges, changes};
use super::desktop::is_desktop;
use super::note::{end_of, touched};
use super::{About, Calls, Kind, Nature, Number, Stage, TELLS_WITHIN, Yes, card, fit};
use crate::catalog::From;
use crate::grants::Before;
use crate::log;
use crate::now::Now;
use crate::places::{Place, Places};
use crate::state::{Came, State};
use crate::told::Told;
use crate::who::AppKey;

/// How many bytes a client hears of an app's own words of why something
/// did not go, or of how far it is: more than a reason has.
const WORDS_MOST: usize = 4000;

/// How many parts of windows a client chooses among. An app has fewer
/// windows than a person can use.
const TARGETS_MOST: usize = 100;

/// What a client is told whose picture the person sent and that did not come
/// here, as when it could not be read.
const NO_PICTURE: &str = "The picture that the person sent was lost. Ask them again.";

/// How long after one word of a call's progress the client gets the next. A
/// bar moves smoothly with that, and an app that never stops to say how far
/// it is does not fill the client's connection.
const PROGRESS_APART: Duration = Duration::from_millis(100);

/// The longest value an argument is completed to, in bytes.
const COMPLETED_MOST: usize = 1000;

/// What the card says of a command that someone else set, when the app gives
/// no reason: without one the card would offer a yes.
const SET_BY_OTHERS: &str = "Someone else set this.";

impl Calls {
    /// The open one `number` goes: nothing more is asked about it.
    pub(super) fn go(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        let limit = open.limit();
        match open.kind {
            Kind::Watch { .. } => return self.stand(state, number, now),
            // The one is had and not run, and the other's app runs it.
            Kind::Access { .. } | Kind::Work(_) => return,
            Kind::Call(_) | Kind::Complete { .. } | Kind::Prompt { .. } => {}
        }
        let Some(call) = self.say_call(state, number, Go::Run, now) else {
            return self.tell(state, number, Told::NotNow, now);
        };
        let stage = Stage::Runs { call, yes: None, progress: None };
        self.enter(number, stage, limit.map(|limit| now.tick + limit));
    }

    /// Asks the app for the words of the card of the call `number`.
    pub(super) fn ask_words(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(call) = self.say_call(state, number, Go::Ask, now) else {
            return self.tell(state, number, Told::NotNow, now);
        };
        let until = now.tick + Nature::Reads.limit();
        self.enter(number, Stage::Words { call }, Some(until));
    }

    /// The person said yes to the words with `digest`, so the open one
    /// `number` goes.
    pub(super) fn said_yes(
        &mut self,
        state: &mut State,
        number: Number,
        digest: Digest,
        yes: Yes,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        match open.kind {
            Kind::Work(_) => return self.answer_app(state, number, Ok(digest)),
            Kind::Watch { .. } => {
                self.drop_out(state, number);
                return self.stand(state, number, now);
            }
            _ => {}
        }
        // The disk may have filled up while the card showed.
        let logs = |(app, action)| !changes(app, action) || state.log.takes(now);
        if !open.action(&state.catalog).is_some_and(logs) {
            return self.tell(state, number, Told::NotNow, now);
        }
        let (Stage::Card { about, .. }, Some(app)) = (&open.stage, open.app.clone()) else {
            return self.tell(state, number, Told::NotNow, now);
        };
        let About::Call { call: Some(call), .. } = **about else {
            // The app made no words for this card, so it may have ended
            // while it showed. The yes waits for it to be there again.
            if self.is_up(&app) {
                return self.go(state, number, now);
            }
            if let Some(open) = self.open.get_mut(&number) {
                open.allowed = true;
            }
            return self.start(state, number, &app, now);
        };
        let limit = open.limit();
        let may_act = open.may_act;
        self.say(state, &app, ToApp::Run { call, said_yes_to: digest, may_act });
        self.begin(number, call, now);
        let stage = Stage::Runs { call, yes: Some(yes), progress: None };
        self.enter(number, stage, limit.map(|limit| now.tick + limit));
    }

    /// Tells the app of the open one `number`, and returns the number it
    /// has there. Nothing if the app takes no calls.
    fn say_call(
        &mut self,
        state: &mut State,
        number: Number,
        go: Go,
        now: Now,
    ) -> Option<CallNumber> {
        let open = self.open.get(&number)?;
        let app = open.app.clone().filter(|app| self.is_up(app))?;
        let peer = self.apps.get_mut(&app)?;
        peer.last += 1;
        let call = peer.last;
        peer.holds(open.bytes);
        // Another app does nothing for a client that no sandbox holds it to,
        // and may be of an earlier DukUI, which has no word for this.
        let is_system = state.catalog.app(&app).is_some_and(|app| app.from == From::Sealed);
        let of = open.who.app().filter(|_| is_system);
        let of = of.map(|app| ClientApp { id: app.id.clone(), key: app.key.clone() });
        let message = match &open.kind {
            Kind::Call(order) | Kind::Watch { order, .. } => ToApp::Call(Call {
                call,
                client: Client {
                    number: open.client,
                    name: open.who.name.clone(),
                    app: of,
                    key: state.clients.key(&open.who.identity),
                },
                action: order.action.0.clone(),
                arguments: order.arguments.clone(),
                window: order.window,
                target: order.target,
                go,
            }),
            Kind::Complete { action, argument, typed } => ToApp::Complete {
                ask: call,
                action: action.clone(),
                argument: argument.clone(),
                typed: typed.clone(),
            },
            Kind::Prompt { prompt, arguments } => {
                ToApp::Prompt { ask: call, prompt: prompt.0.clone(), arguments: arguments.clone() }
            }
            Kind::Access { .. } | Kind::Work(_) => return None,
        };
        peer.calls.insert(call, number);
        self.say(state, &app, message);
        if go == Go::Run {
            self.begin(number, call, now);
        }
        Some(call)
    }

    /// The app says something of a call or a question it was given. What it
    /// says of any other is passed over: its end may have crossed the word
    /// that the client gave it up.
    pub(super) fn hear_call(
        &mut self,
        state: &mut State,
        app: &AppKey,
        message: FromApp,
        now: Now,
    ) -> Result<(), Breach> {
        let of = |call| self.apps.get(app).and_then(|peer| peer.calls.get(&call)).copied();
        match message {
            FromApp::Target { call, surface } => {
                if let Some(number) = of(call) {
                    self.target_found(app, number, surface);
                }
            }
            FromApp::Ready { call, shown } => {
                if !shown.acts.is_empty() && !is_desktop(app) {
                    return Err(Breach("named acts, which only the desktop has"));
                }
                if let Some(number) = of(call) {
                    self.ready(state, number, call, &shown, now);
                }
            }
            FromApp::Progress { call, part, text } => {
                if let Some(number) = of(call) {
                    self.progress(state, number, part, &text, now);
                }
            }
            FromApp::Ended { call, end, touched } => {
                if let Some(number) = of(call) {
                    return self.ended(state, number, call, end, touched, now);
                }
                self.note_late(state, app, call, (end, touched), now);
            }
            FromApp::Completed { ask, values, more } => {
                if let Some(number) = of(ask) {
                    self.completed(state, number, values, more, now);
                }
            }
            FromApp::Prompted { ask, messages } => {
                if let Some(number) = of(ask) {
                    self.prompted(state, number, messages, now);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The call `number` is for the window of `surface`, which shows whose
    /// it is while it lasts. A call is for one window, and one the app has
    /// not told of is none.
    fn target_found(&mut self, app: &AppKey, number: Number, surface: u32) {
        let Some(peer) = self.apps.get(app) else { return };
        let Some(open) = self.open.get_mut(&number) else { return };
        let told_of = peer.windows.iter().any(|window| window.surface == surface);
        if let (Some(process), None, true) = (peer.process, open.window, told_of) {
            open.window = Some((process, surface));
            self.acting.act(open.client, (process, surface));
        }
    }

    /// The app says what the card of the call `number` is to say.
    fn ready(
        &mut self,
        state: &mut State,
        number: Number,
        call: CallNumber,
        shown: &Shown,
        now: Now,
    ) {
        let Some(open) = self.open.get_mut(&number) else { return };
        // What a card says never changes while it shows.
        if !matches!(open.stage, Stage::Words { .. } | Stage::Runs { .. } | Stage::Prompt { .. }) {
            return;
        }
        open.stricter = open.stricter.max(shown.stricter);
        if let Stage::Prompt { round, .. } = open.stage {
            return self.prompt_changed(state, number, call, shown, round + 1, now);
        }
        let Stage::Runs { yes, .. } = &mut open.stage else {
            return self.words_came(state, number, call, shown, now);
        };
        match yes.take() {
            Some(yes) => self.words_changed(state, number, call, shown, yes, now),
            None if !shown.acts.is_empty() => self.acts_came(state, number, call, shown, now),
            None if shown.stricter.is_some() => self.is_stricter(state, number, call, shown, now),
            // One that was to run at once has no card to change.
            None => {}
        }
    }

    /// The app was told to run the call `number`, and did not: its
    /// arguments ask for more than the person was thought to have allowed.
    /// It runs if they relaxed calls that are as strict as this one, and
    /// else is asked about.
    fn is_stricter(
        &mut self,
        state: &mut State,
        number: Number,
        call: CallNumber,
        shown: &Shown,
        now: Now,
    ) {
        self.did_not_run(number, call);
        if self.before(state, number, Judges::Call, now) != Before::Go {
            return self.look_again(state, number);
        }
        let Some(app) = self.open.get(&number).and_then(|open| open.app.clone()) else { return };
        self.say(state, &app, ToApp::Run { call, said_yes_to: shown.digest(), may_act: None });
        self.begin(number, call, now);
    }

    fn progress(
        &mut self,
        state: &mut State,
        number: Number,
        part: Option<f64>,
        text: &str,
        now: Now,
    ) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let Some(asker) = open.asker else { return };
        let Stage::Runs { progress, .. } = &mut open.stage else { return };
        let (last, done) = progress.map_or((None, 0.0), |(at, done)| (Some(at), done));
        if last.is_some_and(|last| now.tick < last + PROGRESS_APART) {
            return;
        }
        // It never goes back, as MCP asks.
        let part = part.map(|part| part.clamp(0.0, 1.0)).filter(|part| *part >= done);
        *progress = Some((now.tick, part.unwrap_or(done)));
        if !text.is_empty() {
            self.read(state, number, now);
        }
        let text = fit(text, WORDS_MOST);
        self.came.push_back((asker, Came::Progress { part, text }));
    }

    /// The call `number` is over in its app.
    fn ended(
        &mut self,
        state: &mut State,
        number: Number,
        call: CallNumber,
        end: End,
        items: Vec<Touched>,
        now: Now,
    ) -> Result<(), Breach> {
        let Some(open) = self.open.get_mut(&number) else { return Ok(()) };
        if matches!(open.kind, Kind::Complete { .. } | Kind::Prompt { .. }) {
            return Ok(());
        }
        let ran = matches!(end, End::Done { .. } | End::Value { .. } | End::Failed { .. });
        if ran && matches!(open.stage, Stage::Words { .. } | Stage::Card { .. }) {
            return Err(Breach("ran a call before the person said yes"));
        }
        // The card for a command that someone else set follows at once, and
        // what the person says to that one counts.
        if !matches!(end, End::Managed { .. }) {
            self.count_taken_back(state, number, now);
        }
        self.prompt_ended(state, number, &end, now);
        let Some(open) = self.open.get_mut(&number) else { return Ok(()) };
        open.untold = None;
        if let Some(app) = &open.app
            && !items.is_empty()
        {
            open.touched = touched(&state.catalog, app, items);
        }
        if let Some(app) = open.app.clone() {
            self.forget_call(&app, call);
        }
        let Some(open) = self.open.get(&number) else { return Ok(()) };
        if let Stage::Over { end: given_up, .. } = &open.stage {
            let end = end_of(end, given_up);
            self.end(state, number, None, end, now);
            return Ok(());
        }
        self.answer(state, number, end, now);
        Ok(())
    }

    /// Hands on how the call `number` ended.
    fn answer(&mut self, state: &mut State, number: Number, end: End, now: Now) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let picture = open.picture.take();
        let (came, end) = match end {
            // The window server sends it before the desktop answers.
            End::Value { .. } if picture.is_none() && Calls::asks_for_picture(open) => {
                return self.tell(state, number, Told::App(NO_PICTURE.to_owned()), now);
            }
            End::Value { value } if matches!(open.nature, Nature::Reads | Nature::Replies) => {
                self.answered_with(state, number, &value);
                let came = match picture {
                    Some(png) => Came::Pictured(value, png),
                    None => Came::Value(value),
                };
                (came, log::End::Gave)
            }
            End::Done { undo } if matches!(open.nature, Nature::Runs | Nature::Long) => {
                let undo = undo.map(|undo| fit(&undo, WORDS_MOST));
                (Came::Done { undo: undo.clone() }, log::End::Done { undo })
            }
            // The command ran, whatever the app adds to that.
            End::Value { .. } => (Came::Done { undo: None }, log::End::Done { undo: None }),
            // So did this one, but nothing came of it for its client.
            End::Done { undo } => (Came::Told(Told::NoReply), log::End::Done { undo }),
            End::Ambiguous { targets } if !targets.is_empty() => {
                let why = "Several parts could take it.".to_owned();
                (Came::Choose(chosen(targets)), log::End::Not { why })
            }
            End::Declined => return self.tell(state, number, Told::Declined, now),
            End::Refused { why } | End::Failed { why } => {
                self.read(state, number, now);
                return self.tell(state, number, Told::App(fit(&why, WORDS_MOST)), now);
            }
            End::Stopped { why } => {
                if why.is_some() {
                    self.read(state, number, now);
                }
                let why = why.map(|why| fit(&why, WORDS_MOST));
                return self.tell(state, number, Told::Stopped(why), now);
            }
            End::Managed { why, managed, shown } => {
                return self.set_by_others(state, number, &why, &managed, shown, now);
            }
            End::Ambiguous { .. } | End::NoTarget => {
                return self.tell(state, number, Told::NoWindow, now);
            }
            End::Loading => return self.tell(state, number, Told::Loading, now),
            End::TookTooLong => return self.tell(state, number, Told::TookTooLong, now),
            End::NotNow => return self.tell(state, number, Told::NotNow, now),
        };
        if !matches!(came, Came::Done { undo: None } | Came::Told(_)) {
            self.read(state, number, now);
        }
        self.end(state, number, Some(came), end, now);
    }

    /// The app gave the client of the open one `number` something.
    pub(super) fn read(&self, state: &mut State, number: Number, now: Now) {
        let State { catalog, grants, .. } = state;
        let Some(open) = self.open.get(&number) else { return };
        if let Some(app) = open.app.as_ref().and_then(|app| catalog.app(app)) {
            grants.read(&open.who.identity, app, now);
        }
    }

    /// The call `number` was answered with `value`, whose IDs its client may
    /// name from then on.
    fn answered_with(&self, state: &mut State, number: Number, value: &Value) {
        let State { catalog, carried, .. } = state;
        let Some(open) = self.open.get(&number) else { return };
        if let Some((app, action)) = open.action(catalog) {
            carried.answered(&open.who.identity, app, action, value);
        }
    }

    /// The command of the call `number` is one that someone else set. The
    /// client hears that at once only of a command an administrator can set
    /// on any account; the card for any other answers as a person does.
    fn set_by_others(
        &mut self,
        state: &mut State,
        number: Number,
        why: &str,
        managed: &str,
        shown: Shown,
        now: Now,
    ) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let Some((app, action)) = open.action(&state.catalog) else {
            return self.tell(state, number, Told::NoSuchAction, now);
        };
        if open.nature == Nature::Reads {
            // Only commands are set.
            self.read(state, number, now);
            return self.tell(state, number, Told::App(fit(why, WORDS_MOST)), now);
        }
        let asks = !matches!(open.stage, Stage::Runs { yes: None, .. });
        let known = (app.key.id.clone(), action.id.0.clone());
        if !asks && app.from == From::Sealed && self.managed.contains(&known) {
            return self.tell(state, number, Told::SomeoneElseSetThis, now);
        }
        let mut change = card::change(app, &action.id.0, shown, Vec::new());
        let managed = if managed.trim().is_empty() { SET_BY_OTHERS } else { managed };
        change.managed = fit(managed, consent::NAME_MOST);
        open.locked = Some(Box::new(change));
        self.look_again(state, number);
    }

    /// The app took longer over the call `number` than it may.
    pub(super) fn run_late(
        &mut self,
        state: &mut State,
        number: Number,
        call: CallNumber,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        let Some(app) = open.app.clone() else { return };
        let nature = open.nature;
        // While the person has a card of its chain, the app has nothing to
        // answer with.
        if self.has_chain_card(&app, call) {
            return self.wait_until(number, Some(now.tick + nature.limit()));
        }
        let told = match nature {
            Nature::Reads => return self.tell(state, number, Told::TookTooLong, now),
            Nature::Runs | Nature::Replies => Told::NoReply,
            Nature::Long => Told::StillWorking,
        };
        let end = log::End::Not { why: told.to_string() };
        // What a long command does goes on, and its end is still to be
        // logged, whenever it comes.
        let mut until = None;
        if nature != Nature::Long {
            self.say(state, &app, ToApp::Cancel { call });
            until = Some(now.tick + TELLS_WITHIN);
        }
        self.linger(state, number, end, Some(told), until, now);
    }

    /// Answers the completion `number` with nothing.
    pub(super) fn complete_nothing(&mut self, state: &mut State, number: Number, now: Now) {
        let came = Came::Completed { values: Vec::new(), more: false };
        let end = log::End::Not { why: "Nothing completes it.".to_owned() };
        self.end(state, number, Some(came), end, now);
    }

    fn completed(
        &mut self,
        state: &mut State,
        number: Number,
        mut values: Vec<String>,
        more: bool,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        let Kind::Complete { argument, .. } = &open.kind else { return };
        let most = values.len().min(NAMES_MOST);
        let more = more || values.len() > most;
        values.truncate(most);
        values.retain(|value| value.len() <= COMPLETED_MOST);
        if values.is_empty() {
            return self.complete_nothing(state, number, now);
        }
        let State { catalog, carried, .. } = state;
        if let Some((app, action)) = open.action(catalog) {
            let places = Places::of_arguments(action, &app.actions.ids);
            let choices = places.argument(argument).and_then(|schema| places.choices(schema));
            for place in choices.iter().flatten() {
                let Place::Id(kind) = place else { continue };
                for value in &values {
                    carried.handed(&open.who.identity, &app.key, kind, value);
                }
            }
        }
        self.read(state, number, now);
        self.end(state, number, Some(Came::Completed { values, more }), log::End::Gave, now);
    }

    fn prompted(
        &mut self,
        state: &mut State,
        number: Number,
        messages: Result<Vec<Message>, String>,
        now: Now,
    ) {
        let Some(open) = self.open.get(&number) else { return };
        if !matches!(open.kind, Kind::Prompt { .. }) {
            return;
        }
        self.read(state, number, now);
        match messages {
            Ok(messages) => {
                self.end(state, number, Some(Came::Prompted(messages)), log::End::Gave, now);
            }
            Err(why) => self.tell(state, number, Told::App(fit(&why, WORDS_MOST)), now),
        }
    }
}

/// The `targets` a client chooses among.
fn chosen(mut targets: Vec<Target>) -> Vec<Target> {
    targets.truncate(TARGETS_MOST);
    for target in &mut targets {
        target.role = fit(&target.role, consent::NAME_MOST);
    }
    targets
}
