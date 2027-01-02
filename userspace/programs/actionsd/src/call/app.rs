// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The connections to apps: one is made for the first call that may go to
//! the app, which is started if it does not run, or because the app itself
//! asks for it, as it holds work that came from a client. It ends with the
//! app, or a while after the last there was to do in one that was started
//! for clients, or asked, and has no window.

use std::collections::BTreeMap;
use std::time::Duration;

use dukui_actions_protocol::frame::FRAME_MAX;
use dukui_actions_protocol::{
    ASKS_MOST, AskNumber, CALLS_MOST, CallNumber, Document, FromApp, Mark, ToApp, VERSION, Window,
};
use manifest::bundle::actions::ActionOwner;
use window_protocols::consent::{How, TEXT_MOST};

use super::acting::Doing;
use super::desktop::is_desktop;
use super::note::Untold;
use super::{About, Behind, Calls, Due, Kind, Nature, Number, REACHED_WITHIN, Stage};
use crate::links::bundled::Unreached;
use crate::now::Now;
use crate::places::ID_MOST;
use crate::state::{ClientNumber, Does, Happened, Link, State};
use crate::told::Told;
use crate::who::{AppKey, Named};

/// How long after an app that was started could not be reached it is tried
/// again: it takes a while to listen.
const TRIES_AGAIN: Duration = Duration::from_millis(100);

/// How long an app that did not start, or broke the protocol, is left
/// alone, so that a client that calls again and again does not have it
/// started as often.
const RESTS_FOR: Duration = Duration::from_secs(5);

/// How long an app that was started for clients, and has no window, is kept
/// after its last call.
const KEPT_FOR: Duration = Duration::from_mins(1);

/// How many windows of an app are known. A person has fewer open, and one
/// that is left out can be named by no client.
const WINDOWS_MOST: usize = 256;

/// The same for its documents.
const DOCUMENTS_MOST: usize = 1000;

/// How many of the commands that one app ran are known by who called them:
/// more than it has open at once. The oldest that are over go, and what a
/// chain of theirs asks for later is refused.
pub(super) const BEGAN_MOST: usize = 4 * CALLS_MOST;

/// How many bytes of calls an app may have been told and not taken: with one
/// more of the longest, less than its connection holds, so that a client
/// with much to say to an app that is busy waits for it, and does not end
/// the connection that every other client's calls are on.
const UNTAKEN_MOST: usize = FRAME_MAX;

/// What is told of a call besides its arguments, in bytes: what is around
/// them, and that it may run or is given up.
const AROUND: usize = 1024;

/// What an app did that the protocol does not allow, in words that follow
/// "it".
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Breach(pub(super) &'static str);

/// An app that something is wanted from.
#[derive(Debug)]
pub(super) struct Peer {
    way: Way,
    /// The connection, once there is one.
    link: Option<Link>,
    /// The process at its other end.
    pub(super) process: Option<u64>,
    /// The version of the protocol that it and this program speak.
    version: u32,
    /// Whether it was started for a client.
    started: bool,
    /// Whether it runs and asked for the connection itself.
    wanted: bool,
    /// When its way is late.
    pub(super) due: Option<Duration>,
    /// Its windows that are not private, the one used last first.
    pub(super) windows: Vec<Window>,
    /// The documents open in them.
    pub(super) documents: Vec<Document>,
    /// The number of the last call or question it was given.
    pub(super) last: CallNumber,
    /// The calls and the questions it has not answered.
    pub(super) calls: BTreeMap<CallNumber, Number>,
    /// How many bytes of calls it was told and has not taken yet.
    untaken: usize,
    /// Who called the commands it ran, the last [`BEGAN_MOST`].
    pub(super) began: BTreeMap<CallNumber, Began>,
    /// The commands whose end was logged before it said what they touched,
    /// the last [`BEGAN_MOST`].
    pub(super) untold: BTreeMap<CallNumber, Untold>,
    /// The cards it asked for that are not answered.
    pub(super) asks: BTreeMap<AskNumber, Number>,
    /// The cards it asked for that the person said yes to, the last few,
    /// each with how many before it were for the same.
    pub(super) allowed: BTreeMap<AskNumber, u32>,
    /// The subscriptions to its queries, by the numbers it knows them by.
    pub(super) watched: BTreeMap<u32, Number>,
    /// The number of the last of them.
    pub(super) last_watched: u32,
    /// Whether it does not know yet which there are.
    pub(super) tells_watched: bool,
    /// How many things it had logged in the minute that began then.
    pub(super) noted: (Duration, u32),
    /// The client whose call was the last, and its name.
    pub(super) last_client: (ClientNumber, String),
    /// The client for whom it is kept, while nothing is open there.
    kept_for: Option<(ClientNumber, String)>,
}

/// How far the way to an app is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// bundled(8) is asked for a connection.
    Asked,
    /// The window server is asked to start it, under this number.
    Starts(u32),
    /// It runs, and is asked for again in a moment.
    Again,
    /// It is to say hello.
    Greets,
    /// It takes calls.
    Up,
    /// It could not be reached.
    Rests,
}

/// Who called a command that an app ran.
#[derive(Clone, Debug)]
pub(super) struct Began {
    pub(super) client: ClientNumber,
    pub(super) who: Named,
    pub(super) action: String,
}

impl Peer {
    fn new() -> Peer {
        Peer {
            way: Way::Asked,
            link: None,
            process: None,
            version: VERSION,
            started: false,
            wanted: false,
            due: None,
            windows: Vec::new(),
            documents: Vec::new(),
            last: 0,
            calls: BTreeMap::new(),
            untaken: 0,
            began: BTreeMap::new(),
            untold: BTreeMap::new(),
            asks: BTreeMap::new(),
            allowed: BTreeMap::new(),
            watched: BTreeMap::new(),
            last_watched: 0,
            tells_watched: false,
            noted: (Duration::ZERO, 0),
            last_client: (0, String::new()),
            kept_for: None,
        }
    }

    /// One whose connection `link` came by itself, and which is to say hello.
    pub(super) fn greets(link: Link) -> Peer {
        Peer { way: Way::Greets, link: Some(link), ..Peer::new() }
    }

    /// Its connection.
    pub(super) fn link(&self) -> Option<Link> {
        self.link
    }

    /// Whether it can be told `bytes` more of arguments now. One that took
    /// all it was told can, however many they are.
    pub(super) fn has_room(&self, bytes: usize) -> bool {
        self.untaken == 0 || self.untaken + bytes + AROUND <= UNTAKEN_MOST
    }

    /// It is told `bytes` of arguments.
    pub(super) fn holds(&mut self, bytes: usize) {
        self.untaken += bytes + AROUND;
    }

    /// The client that left `mark`, if the app knows of one.
    fn left_by(&self, mark: &Mark) -> Option<Named> {
        let dukui_actions_protocol::By::Client { name } = &mark.by else { return None };
        self.caller(name, &mark.action).cloned()
    }

    /// The client called `name` whose call of `action` the app ran, if no
    /// other client is meant as well: programs of one terminal have the same
    /// name.
    pub(super) fn caller(&self, name: &str, action: &str) -> Option<&Named> {
        let is = |began: &&Began| began.who.name == name && began.action == action;
        let mut called = self.began.values().filter(is);
        let first = called.next()?;
        called.all(|other| other.client == first.client).then_some(&first.who)
    }
}

impl Calls {
    /// Whether `app` takes calls.
    pub(super) fn is_up(&self, app: &AppKey) -> bool {
        self.apps.get(app).is_some_and(|peer| peer.way == Way::Up)
    }

    /// Tells `app` something in the version it speaks, if it is connected.
    pub(super) fn say(&self, state: &mut State, app: &AppKey, message: ToApp) {
        if let Some(peer) = self.apps.get(app)
            && let Some(link) = peer.link
        {
            state.does.push(Does::Tell { link, message: message.in_version(peer.version) });
        }
    }

    /// The app at `link` took all it was told: there is room for the calls
    /// that wait for it.
    pub fn app_took(&mut self, state: &mut State, link: Link, now: Now) {
        let Some(app) = self.links.get(&link).cloned() else { return };
        let told = self.apps.get_mut(&app).map(|peer| std::mem::take(&mut peer.untaken));
        if told.is_some_and(|told| told > 0) {
            self.wake_for_room(&app);
            self.settle(state, now);
        }
    }

    /// Looks again at the calls that wait for room in `app`.
    fn wake_for_room(&mut self, app: &AppKey) {
        let waits = |number: &Number| {
            let open = self.open.get(number);
            open.is_some_and(|open| matches!(open.stage, Stage::Behind(Behind::Room)))
        };
        let waiting: Vec<Number> = self.all_of(app).into_iter().filter(waits).collect();
        self.wake.extend(waiting);
    }

    /// Has the open one `number` wait for `app`, and sees to it that it
    /// comes. A subscription that stood waits without that.
    pub(super) fn start(&mut self, state: &mut State, number: Number, app: &AppKey, now: Now) {
        if self.open.get(&number).is_some_and(|open| open.stood) {
            return self.stand_by(state, number, now);
        }
        match self.apps.get(app).map(|peer| peer.way) {
            Some(Way::Rests) => return self.tell(state, number, Told::NotNow, now),
            Some(_) => {}
            // Its connection comes by itself, once the desktop has started.
            None if is_desktop(app) => return self.tell(state, number, Told::NotNow, now),
            None => {
                self.apps.insert(app.clone(), Peer::new());
                state.does.push(Does::Reach { app: app.clone() });
            }
        }
        self.enter(number, Stage::App, Some(now.tick + REACHED_WITHIN));
    }

    /// Connects to `app`, which runs and asks for that. One that is
    /// connected, or will be, has what it asks for, and one that is left
    /// alone asks again if it still needs to.
    pub(super) fn reach_wanting(&mut self, state: &mut State, app: &AppKey, now: Now) {
        if self.apps.contains_key(app) || state.catalog.app(app).is_none() {
            return;
        }
        self.apps.insert(app.clone(), Peer { wanted: true, ..Peer::new() });
        self.app_due(app, Some(now.tick + REACHED_WITHIN));
        state.does.push(Does::Reach { app: app.clone() });
    }

    /// Those that wait for `app` to be there.
    fn waiting_for(&self, app: &AppKey) -> Vec<Number> {
        let waits = |number: &Number| {
            self.open.get(number).is_some_and(|open| matches!(open.stage, Stage::App))
        };
        self.all_of(app).into_iter().filter(waits).collect()
    }

    pub(super) fn app_reached(
        &mut self,
        state: &mut State,
        app: &AppKey,
        link: Result<Link, Unreached>,
        now: Now,
    ) {
        let peer = self.apps.get_mut(app).filter(|peer| peer.way == Way::Asked);
        match (peer, link) {
            (Some(peer), Ok(link)) => {
                peer.way = Way::Greets;
                peer.link = Some(link);
                self.links.insert(link, app.clone());
            }
            // Nobody waits for it any more.
            (None, Ok(link)) => state.does.push(Does::Leave { link }),
            (Some(_), Err(Unreached::Refused(why))) => self.refuse_app(state, app, &why, now),
            (Some(peer), Err(Unreached::Gone(_))) if peer.started => {
                peer.way = Way::Again;
                self.app_due(app, Some(now.tick + TRIES_AGAIN));
            }
            (Some(_), Err(Unreached::Gone(_))) => self.start_app(state, app, now),
            (None, Err(_)) => {}
        }
    }

    /// Has `app` started, which does not run, for those that wait for it.
    fn start_app(&mut self, state: &mut State, app: &AppKey, now: Now) {
        let mut how = None;
        for number in self.waiting_for(app) {
            let Some(open) = self.open.get(&number) else { continue };
            let owner = open.action(&state.catalog).map(|(_, action)| action.owner);
            match (&open.kind, owner) {
                // An app that does not run has no document open.
                (Kind::Complete { .. }, Some(ActionOwner::Document)) => {
                    self.complete_nothing(state, number, now);
                }
                (Kind::Call(_) | Kind::Watch { .. }, Some(ActionOwner::Document)) => {
                    self.tell(state, number, Told::NoWindow, now);
                }
                (Kind::Call(_), Some(ActionOwner::Component)) => how = Some(How::Shown),
                _ => how = how.or(Some(How::Quiet)),
            }
        }
        let Some(how) = how else {
            self.apps.remove(app);
            return;
        };
        // The window server ends the connection for a longer text.
        if app.id.len() > TEXT_MOST {
            return self.stop_app(state, app, "its ID is too long", now);
        }
        let serial = state.new_serial();
        state.does.push(Does::Start { serial, app: app.id.clone(), how });
        if let Some(peer) = self.apps.get_mut(app) {
            peer.way = Way::Starts(serial);
        }
    }

    pub(super) fn app_started(
        &mut self,
        state: &mut State,
        serial: u32,
        started: Result<u64, String>,
        now: Now,
    ) {
        let starts = |peer: &Peer| peer.way == Way::Starts(serial);
        let app = self.apps.iter().find(|(_, peer)| starts(peer)).map(|(app, _)| app.clone());
        let Some(app) = app else { return };
        match started {
            Ok(_) => {
                if let Some(peer) = self.apps.get_mut(&app) {
                    peer.way = Way::Asked;
                    peer.started = true;
                }
                state.does.push(Does::Reach { app });
            }
            Err(why) => self.stop_app(state, &app, &why.escape_debug().to_string(), now),
        }
    }

    /// `app` could not be had, for the reason `why`: nothing waits for it
    /// any more, and it is left alone for a while.
    fn stop_app(&mut self, state: &mut State, app: &AppKey, why: &str, now: Now) {
        let why = format!("{} cannot be used: {why}", app.id.escape_debug());
        state.does.push(Does::Report { why });
        for number in self.waiting_for(app) {
            self.tell(state, number, Told::NotNow, now);
        }
        self.leave_app(state, app, now);
    }

    /// `app` runs, and no client may use it as it was opened, as `why` tells
    /// the person. Nothing waits for it any more. The next call looks again:
    /// the person may have done what it says.
    fn refuse_app(&mut self, state: &mut State, app: &AppKey, why: &str, now: Now) {
        state.does.push(Does::Report { why: why.escape_debug().to_string() });
        for number in self.waiting_for(app) {
            self.tell(state, number, Told::NotSoOpened(why.to_owned()), now);
        }
        self.app_due(app, None);
        self.apps.remove(app);
    }

    fn leave_app(&mut self, state: &mut State, app: &AppKey, now: Now) {
        if let Some(link) = self.apps.get(app).and_then(|peer| peer.link) {
            self.links.remove(&link);
            state.does.push(Does::Leave { link });
        }
        self.rest(app, now);
    }

    /// Leaves `app` alone for a while.
    fn rest(&mut self, app: &AppKey, now: Now) {
        self.app_due(app, None);
        self.apps.insert(app.clone(), Peer { way: Way::Rests, ..Peer::new() });
        self.app_due(app, Some(now.tick + RESTS_FOR));
    }

    /// One that waited for `app` waited too long. If it was the last of
    /// them, the app is given up.
    pub(super) fn stop_waiting_for(&mut self, state: &mut State, app: &AppKey, now: Now) {
        let comes =
            self.apps.get(app).is_some_and(|peer| !matches!(peer.way, Way::Up | Way::Rests));
        if comes && self.waiting_for(app).is_empty() {
            self.stop_app(state, app, "it did not come in time", now);
        }
    }

    /// Has `app` be late at `due`.
    pub(super) fn app_due(&mut self, app: &AppKey, due: Option<Duration>) {
        let Some(peer) = self.apps.get_mut(app) else { return };
        if let Some(before) = std::mem::replace(&mut peer.due, due) {
            self.due.remove(&(before, Due::App(app.clone())));
        }
        if let Some(due) = due {
            self.due.insert((due, Due::App(app.clone())));
        }
    }

    pub(super) fn app_late(&mut self, state: &mut State, app: &AppKey, now: Now) {
        let nobody_waits = self.waiting_for(app).is_empty();
        let Some(peer) = self.apps.get_mut(app) else { return };
        match peer.way {
            Way::Again if nobody_waits => {
                self.stop_app(state, app, "nobody waits for it any more", now);
            }
            Way::Again => {
                peer.way = Way::Asked;
                state.does.push(Does::Reach { app: app.clone() });
            }
            Way::Rests => {
                self.apps.remove(app);
            }
            // It was kept for a client that calls no more.
            Way::Up => {
                if let Some(link) = peer.link {
                    state.does.push(Does::Leave { link });
                }
                self.app_ended(state, app, false, now);
            }
            // Those that wait for it give it up themselves.
            Way::Asked | Way::Greets if nobody_waits => {
                self.stop_app(state, app, "it asked for the service and did not answer it", now);
            }
            Way::Asked | Way::Starts(_) | Way::Greets => {}
        }
    }

    /// Has each app that was started for clients, or asked for the service,
    /// end in a while once nothing is open there, and not end while
    /// something is. One with a window does not end.
    pub(super) fn rest_apps(&mut self, now: Now) {
        let mut found = Vec::new();
        for (app, peer) in &self.apps {
            let all = (app.clone(), 0)..=(app.clone(), Number::MAX);
            let is_kept = peer.way == Way::Up
                && (peer.started || peer.wanted)
                && peer.windows.is_empty()
                && self.of_app.range(all).next().is_none();
            if is_kept != peer.kept_for.is_some() {
                found.push((app.clone(), is_kept));
            }
        }
        for (app, is_kept) in found {
            if is_kept {
                let Some(peer) = self.apps.get_mut(&app) else { continue };
                let (client, name) = peer.last_client.clone();
                // One that asked itself may have had no client's call yet.
                if client != 0 {
                    self.acting.turn(client, &name, None, Some((Doing::Keeps, app.clone())));
                }
                peer.kept_for = Some((client, name));
                self.app_due(&app, Some(now.tick + KEPT_FOR));
            } else {
                self.app_due(&app, None);
                self.keep_no_more(&app);
            }
        }
    }

    /// `app` is not kept for a client any more.
    fn keep_no_more(&mut self, app: &AppKey) {
        let kept_for = self.apps.get_mut(app).and_then(|peer| peer.kept_for.take());
        if let Some((client, name)) = kept_for.filter(|(client, _)| *client != 0) {
            self.acting.turn(client, &name, Some((Doing::Keeps, app.clone())), None);
        }
    }

    /// `app` says `message`.
    pub(super) fn hear(
        &mut self,
        state: &mut State,
        app: &AppKey,
        message: FromApp,
        now: Now,
    ) -> Result<(), Breach> {
        let Some(peer) = self.apps.get_mut(app) else { return Ok(()) };
        let greets = peer.way == Way::Greets;
        match message {
            FromApp::Hello { version, windows, documents, marks } if greets => {
                if version == 0 {
                    return Err(Breach("speaks no version there is"));
                }
                peer.way = Way::Up;
                peer.version = version.min(VERSION);
                let version = peer.version;
                peer.windows = first_windows(windows);
                self.app_due(app, None);
                self.marks.told(app, marks, &|mark| self.apps.get(app)?.left_by(mark));
                self.say(state, app, ToApp::Hello { version });
                self.say_ended(state, app);
                self.opened(state, app, first_documents(documents));
                self.watch_again(state, app, now);
                self.wake.extend(self.waiting_for(app));
            }
            _ if greets => return Err(Breach("spoke before its hello")),
            FromApp::Hello { .. } => return Err(Breach("said hello twice")),
            // Nothing a client is told of by itself says which windows there
            // are, and they come anew each time the person looks at another.
            FromApp::Windows { windows } => peer.windows = first_windows(windows),
            FromApp::Documents { documents } => {
                self.opened(state, app, first_documents(documents));
                self.end_closed(state, app, now);
            }
            FromApp::Marks { left, ended } => {
                self.marks.changed(app, left, &ended, &|mark| self.apps.get(app)?.left_by(mark));
            }
            FromApp::Ask(ask) => return self.ask(state, app, ask),
            FromApp::Withdraw { ask } => self.withdraw_ask(state, app, ask, now),
            FromApp::Changed { queries } => self.changed(state, app, &queries, now),
            FromApp::Noted(noted) => self.note_chain(state, app, noted, now),
            message => return self.hear_call(state, app, message, now),
        }
        Ok(())
    }

    /// `app` has `documents` open now.
    fn opened(&mut self, state: &mut State, app: &AppKey, documents: Vec<Document>) {
        let Some(peer) = self.apps.get_mut(app) else { return };
        if peer.documents != documents {
            peer.documents = documents;
            state.happened.push(Happened::Open(app.clone()));
        }
    }

    /// `app` ended, or was left; one that is to `rest` is not started again
    /// at once.
    pub(super) fn app_ended(&mut self, state: &mut State, app: &AppKey, rest: bool, now: Now) {
        let Some(peer) = self.apps.get(app) else { return };
        // One that ends before it says hello would end again.
        let rest = rest || peer.way != Way::Up;
        self.opened(state, app, Vec::new());
        self.links.retain(|_, of| of != app);
        self.keep_no_more(app);
        self.app_due(app, None);
        self.apps.remove(app);
        if rest {
            self.rest(app, now);
        }
        for number in self.all_of(app) {
            self.lose_app(state, number, now);
        }
    }

    /// The app of the open one `number` ended.
    fn lose_app(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        if let Kind::Work(_) = open.kind {
            // Nobody is there to hear the answer.
            self.remove(state, number);
            return;
        }
        match &open.stage {
            // None of these was with the app.
            Stage::New | Stage::Rule => {}
            Stage::Card { about, .. }
                if matches!(**about, About::First(_) | About::Call { call: None, .. }) => {}
            _ if open.stood => self.stand_by(state, number, now),
            Stage::Behind(_) => {
                self.wake.insert(number);
            }
            Stage::App => self.tell(state, number, Told::NotNow, now),
            Stage::Over { end, .. } => {
                let end = end.clone();
                self.end(state, number, None, end, now);
            }
            Stage::Words { .. }
            | Stage::Card { .. }
            | Stage::Runs { .. }
            | Stage::Prompt { .. }
            | Stage::Stands(_) => {
                self.tell(state, number, Told::AppStopped, now);
            }
        }
    }

    /// The app has the call `call`, a command that it runs from here on.
    pub(super) fn begin(&mut self, number: Number, call: CallNumber, now: Now) {
        let open = self.open.get_mut(&number).filter(|open| open.nature != Nature::Reads);
        let Some(open) = open else { return };
        open.began = Some(now.wall);
        open.untold = Some(call);
        let (Some(app), Some((action, _))) = (&open.app, open.called()) else { return };
        let Some(peer) = self.apps.get_mut(app) else { return };
        let began =
            Began { client: open.client, who: Named::clone(&open.who), action: action.to_owned() };
        peer.began.insert(call, began);
        if peer.began.len() > BEGAN_MOST {
            let is_over = |began: &&CallNumber| !peer.calls.contains_key(began);
            if let Some(oldest) = peer.began.keys().find(is_over).copied() {
                peer.began.remove(&oldest);
            }
        }
    }

    /// The app has the call `call` still, and did not run it.
    pub(super) fn did_not_run(&mut self, number: Number, call: CallNumber) {
        let Some(open) = self.open.get_mut(&number) else { return };
        (open.began, open.untold) = (None, None);
        if let Some(app) = &open.app
            && let Some(peer) = self.apps.get_mut(app)
        {
            peer.began.remove(&call);
        }
    }

    /// `app` has nothing more to say of `call`. Returns whether it had.
    pub(super) fn forget_call(&mut self, app: &AppKey, call: CallNumber) -> bool {
        let Some(peer) = self.apps.get_mut(app) else { return false };
        let had = peer.calls.remove(&call).is_some();
        if had {
            self.wake_for_room(app);
        }
        had
    }

    /// Whether `app` may ask for one more card.
    pub(super) fn takes_ask(&self, app: &AppKey, ask: AskNumber) -> Result<(), Breach> {
        let Some(peer) = self.apps.get(app) else { return Ok(()) };
        if peer.asks.contains_key(&ask) {
            Err(Breach("asked for two cards under one number"))
        } else if peer.asks.len() >= ASKS_MOST {
            Err(Breach("asked for more cards than it may"))
        } else {
            Ok(())
        }
    }
}

fn first_windows(mut windows: Vec<Window>) -> Vec<Window> {
    windows.truncate(WINDOWS_MOST);
    windows
}

fn first_documents(mut documents: Vec<Document>) -> Vec<Document> {
    documents.retain(|document| document.id.len() <= ID_MOST);
    documents.truncate(DOCUMENTS_MOST);
    documents
}
